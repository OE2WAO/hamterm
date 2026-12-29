//! Anmelde-Automatik: Anmeldeabfragen der Zielstation erkennen und mit dem
//! gespeicherten Passwort beantworten (Spec Phase 2c, Abschnitt 6).
//!
//! Gewartet wird nur bei ausgehenden Verbindungen: nach dem Aufbau und nach
//! jedem Zielwechsel (`connected to` und `reconnected to`) 120 s (Login),
//! nach einem SysOp-Befehl (`sy`, `sys`, `sysop`, `priv`) 30 s (SysOp). Jede andere
//! Eingabe des Nutzers beendet das Warten. Beantwortet wird höchstens eine
//! Abfrage je Warten. Meldungen nennen nur das Rufzeichen, nie Antwort oder
//! Passwort.

use rand::rngs::OsRng;
use zeroize::Zeroizing;

use super::state::Engine;
use super::{Event, SessionId};
use crate::login::{detect, numbers_answer, LineWatch, LoginMethod, Prompt};
use crate::vault::SecretKind;

/// Wartezeit (ms) auf die Anmeldeabfrage nach Aufbau oder Zielwechsel.
pub(super) const LOGIN_WAIT_MS: u64 = 120_000;
/// Wartezeit (ms) auf die Abfrage nach `sys`/`priv`.
pub(super) const SYSOP_WAIT_MS: u64 = 30_000;
/// Höchstzahl automatischer Antworten je Sitzung und Art (Login, SysOp),
/// erfolgreiche und fehlgeschlagene zusammen. Empfangstext (Weiterverbindungen)
/// und Neuaufbau setzen das nicht zurück: ein Knoten kann so nicht beliebig
/// viele Zahlenantworten einsammeln.
pub(super) const MAX_ANSWERS: u8 = 3;

/// Zustand der Anmelde-Automatik einer Sitzung.
#[derive(Debug, Default)]
pub(super) struct LoginState {
    /// Empfangstext in Zeilen (nur während des Wartens gefüllt).
    pub watch: LineWatch,
    /// Wartende Anmeldung.
    pub armed: Option<Armed>,
    /// Verbindung war schon aufgebaut: ein späteres `Connected` (Neuaufbau
    /// nach Reset) schaltet nicht erneut scharf.
    pub established: bool,
    /// Bisherige Antworten dieser Sitzung (Login, SysOp); nie zurückgesetzt.
    pub answers: [u8; 2],
    /// Hinweis „ausgeschöpft“ schon gegeben (Login, SysOp).
    pub exhausted_noted: [bool; 2],
}

/// Wartet auf eine Anmeldeabfrage der Station `call`.
#[derive(Debug)]
pub(super) struct Armed {
    pub call: String,
    /// Eigenes Grundrufzeichen der Sitzung (Schlüssel der Anmeldedaten).
    pub own: String,
    pub method: LoginMethod,
    pub user: String,
    pub sysop: bool,
    /// Frist (ms), danach verfällt das Warten.
    pub deadline: u64,
    /// Benutzername wurde schon gesendet (höchstens einmal je Warten).
    pub user_sent: bool,
}

impl LoginState {
    pub fn deadline(&self) -> Option<u64> {
        self.armed.as_ref().map(|a| a.deadline)
    }

    fn disarm(&mut self) {
        self.armed = None;
        self.watch.clear();
    }
}

/// Erstes Wort einer Zeile ist ein SysOp-Befehl: `sysop` oder eine Abkürzung
/// davon ab zwei Buchstaben (`sy`, `sys`, `syso`), oder `priv`
/// (Groß-/Kleinschreibung egal).
fn is_sysop_command(text: &str) -> bool {
    text.lines().any(|l| {
        l.split_whitespace().next().is_some_and(|w| {
            let w = w.to_ascii_lowercase();
            (w.len() >= 2 && "sysop".starts_with(&w)) || w == "priv"
        })
    })
}

impl Engine {
    /// Verbindung aufgebaut: bei ausgehenden Verbindungen auf die Abfrage
    /// des Ziels warten (nur beim ersten Aufbau).
    pub(super) fn login_connected(&mut self, id: SessionId) {
        let Some(s) = self.sessions.get_mut(&id) else {
            return;
        };
        if s.incoming || std::mem::replace(&mut s.login.established, true) {
            return;
        }
        self.arm_login(id, false);
    }

    /// Ziel hat gewechselt (`connected to` oder `reconnected to`): Warten
    /// beenden und für das neue Ziel neu scharf schalten. Hinter Knoten
    /// gilt die Digi-Prüfung der ganzen Kette (`untrusted_hop`).
    pub(super) fn login_target_changed(&mut self, id: SessionId) {
        let Some(s) = self.sessions.get_mut(&id) else {
            return;
        };
        s.login.disarm();
        if s.incoming || !s.login.established {
            return;
        }
        self.arm_login(id, false);
    }

    /// Eingabe des Nutzers: beendet jedes Warten (Login und SysOp); eine
    /// Zeile `sys`/`priv` schaltet danach die SysOp-Anmeldung scharf.
    pub(super) fn on_user_input(&mut self, id: SessionId, text: &str) {
        if let Some(s) = self.sessions.get_mut(&id) {
            s.login.disarm();
        }
        self.arm_sysop(id, text);
    }

    /// Verbindung endet oder wurde neu aufgebaut: Warten beenden.
    pub(super) fn end_login(&mut self, id: SessionId) {
        if let Some(s) = self.sessions.get_mut(&id) {
            s.login.disarm();
        }
    }

    /// Abgelaufene Frist: Warten beenden.
    pub(super) fn tick_login(&mut self, id: SessionId, now: u64) {
        let Some(s) = self.sessions.get_mut(&id) else {
            return;
        };
        if s.login.deadline().is_some_and(|d| d <= now) {
            s.login.disarm();
        }
    }

    /// Nach einer Eingabe `sys`/`priv`: auf die SysOp-Abfrage warten, wenn
    /// für das Ziel ein Eintrag mit gespeichertem SysOp-Passwort besteht.
    /// Ein wartender Login ist dann schon beendet (`on_user_input`), und
    /// `arm_login` leert den Zeilenpuffer: nur Abfragen nach der Eingabe
    /// werden mit dem SysOp-Passwort beantwortet.
    fn arm_sysop(&mut self, id: SessionId, text: &str) {
        if !is_sysop_command(text) {
            return;
        }
        let Some(s) = self.sessions.get(&id) else {
            return;
        };
        if s.incoming {
            return;
        }
        self.arm_login(id, true);
    }

    /// Schaltet die Automatik für das aktuelle Ziel scharf (sonst bleibt
    /// sie entschärft).
    fn arm_login(&mut self, id: SessionId, sysop: bool) {
        // Reine Sitzung (Winlink-Gateway): nie automatisch anmelden.
        if self.sessions.get(&id).is_some_and(|s| s.pure) {
            return;
        }
        let (Some(target), Some((port, own))) = (
            self.target(id),
            self.sessions
                .get(&id)
                .map(|s| (s.port, s.link.local().call.clone())),
        ) else {
            return;
        };
        // Anmeldedaten des Rufzeichens der Sitzung; ohne Eintrag für dieses
        // Paar keine Automatik.
        let setup = match self
            .directory
            .as_deref()
            .map(|d| d.login_setup(&target, &own))
        {
            None | Some(Ok(None)) => return,
            Some(Ok(Some(setup))) => setup,
            Some(Err(_)) => {
                self.login_note(port, format!("Anmeldedaten für {target} nicht lesbar"));
                return;
            }
        };
        if setup.method == LoginMethod::None {
            return;
        }
        if let Some(why) = self.untrusted_hop(id) {
            self.login_note(
                port,
                format!("Anmeldung an {target} nicht automatisch: {why}"),
            );
            return;
        }
        let k = usize::from(sysop);
        let Some(s) = self.sessions.get_mut(&id) else {
            return;
        };
        if s.login.answers[k] >= MAX_ANSWERS {
            if !std::mem::replace(&mut s.login.exhausted_noted[k], true) {
                let what = if sysop {
                    "SysOp-Anmeldung"
                } else {
                    "Anmeldung"
                };
                self.login_note(
                    port,
                    format!(
                        "Anmelde-Automatik für diese Verbindung ausgeschöpft: \
                         {what} an {target} wird nicht mehr automatisch beantwortet"
                    ),
                );
            }
            return;
        }
        if sysop {
            // Nur mit gespeichertem SysOp-Passwort; ein Lesefehler schaltet nicht scharf.
            let why = match self.credentials.as_deref() {
                None => Some("Passwortspeicher nicht verfügbar"),
                Some(c) => match c.login_secret(&setup.call, &own, SecretKind::Sysop) {
                    Err(_) => Some("Passwortspeicher nicht lesbar"),
                    Ok(Some(p)) if !p.is_empty() => None,
                    Ok(_) => Some("kein SysOp-Passwort gespeichert"),
                },
            };
            if let Some(why) = why {
                self.login_note(
                    port,
                    format!("SysOp-Anmeldung an {target} nicht automatisch: {why}"),
                );
                return;
            }
        }
        let now = self.now_ms();
        let wait = if sysop { SYSOP_WAIT_MS } else { LOGIN_WAIT_MS };
        let Some(s) = self.sessions.get_mut(&id) else {
            return;
        };
        s.login.watch.clear();
        s.login.armed = Some(Armed {
            call: setup.call,
            own,
            method: setup.method,
            user: setup.user,
            sysop,
            deadline: now + wait,
            user_sent: false,
        });
    }

    /// Ist das Ziel eine Weiterverbindung, muss die ganze Kette davor
    /// (Gegenstelle und alle Weiterverbindungen außer dem Ziel) aus
    /// Digi-Einträgen bestehen: sonst könnte jede Station in der Kette per
    /// `*** connected to` ein beliebiges Ziel vortäuschen (auch „zurück“ über
    /// einen Digi). Liefert den Grund der Weigerung (nur Rufzeichen).
    fn untrusted_hop(&self, id: SessionId) -> Option<String> {
        let s = self.sessions.get(&id)?;
        let hops = s.hops.hops();
        let (_, before) = hops.split_last()?;
        let chain = std::iter::once(s.link.remote().to_string()).chain(before.iter().cloned());
        for call in chain {
            match self.directory.as_deref().map(|d| d.is_digi(&call)) {
                Some(Ok(true)) => {}
                Some(Err(_)) => {
                    return Some(format!(
                        "Kontakte nicht lesbar, {call} nicht als Digi bestätigt"
                    ))
                }
                _ => return Some(format!("{call} ist nicht als Digi eingetragen")),
            }
        }
        None
    }

    /// Empfangstext auf eine Abfrage prüfen: erst die fertigen Zeilen, dann
    /// (nur bei `password`) die angefangene letzte Zeile.
    pub(super) fn on_login_text(&mut self, id: SessionId, text: &str) {
        let now = self.now_ms();
        let Some(s) = self.sessions.get_mut(&id) else {
            return;
        };
        let Some(armed) = &s.login.armed else {
            return;
        };
        if armed.deadline <= now {
            s.login.disarm();
            return;
        }
        let method = armed.method;
        for line in s.login.watch.push(text) {
            if let Some(p) = detect(method, &line) {
                self.on_prompt(id, p);
            }
            if self
                .sessions
                .get(&id)
                .is_none_or(|s| s.login.armed.is_none())
            {
                return;
            }
        }
        if method != LoginMethod::Password {
            return;
        }
        let Some(s) = self.sessions.get_mut(&id) else {
            return;
        };
        if let Some(p) = detect(method, s.login.watch.partial()) {
            // Angefangene Zeile verwerfen: dieselbe Abfrage nicht noch einmal beantworten.
            s.login.watch.clear();
            self.on_prompt(id, p);
        }
    }

    fn on_prompt(&mut self, id: SessionId, prompt: Prompt) {
        let Some(s) = self.sessions.get_mut(&id) else {
            return;
        };
        let port = s.port;
        let Some(armed) = s.login.armed.as_mut() else {
            return;
        };
        if prompt == Prompt::User {
            if armed.user.is_empty() || armed.user_sent {
                return;
            }
            armed.user_sent = true;
            let (user, call) = (armed.user.clone(), armed.call.clone());
            if self.send_auto(id, &user, "Benutzername") {
                self.login_note(port, format!("Benutzername an {call} gesendet"));
            }
            return;
        }
        // Höchstens eine Antwort je Warten; jede Antwort zählt fürs Budget.
        let Some(armed) = s.login.armed.take() else {
            return;
        };
        s.login.watch.clear();
        let k = usize::from(armed.sysop);
        s.login.answers[k] = s.login.answers[k].saturating_add(1);
        let Armed {
            call, own, sysop, ..
        } = armed;
        let what = if sysop {
            "SysOp-Anmeldung"
        } else {
            "Anmeldung"
        };
        match self.login_answer(&call, &own, sysop, &prompt) {
            Ok(answer) => {
                if self.send_auto(id, &answer, what) {
                    self.login_note(port, format!("{what} an {call} automatisch beantwortet"));
                    self.emit(Event::LoginAnswered { id, call, sysop });
                } else {
                    self.emit(Event::LoginFailed {
                        id,
                        call,
                        sysop,
                        reason: "Antwort konnte nicht gesendet werden".into(),
                    });
                }
            }
            Err(reason) => {
                self.login_note(
                    port,
                    format!("{what} an {call} nicht beantwortet: {reason}"),
                );
                self.emit(Event::LoginFailed {
                    id,
                    call,
                    sysop,
                    reason,
                });
            }
        }
    }

    /// Antwort auf die Abfrage aus dem gespeicherten Passwort.
    fn login_answer(
        &self,
        call: &str,
        own: &str,
        sysop: bool,
        prompt: &Prompt,
    ) -> Result<Zeroizing<String>, String> {
        let kind = if sysop {
            SecretKind::Sysop
        } else {
            SecretKind::Login
        };
        let secret = self
            .credentials
            .as_deref()
            .ok_or_else(|| "Passwortspeicher nicht verfügbar".to_string())?
            .login_secret(call, own, kind)?
            .filter(|p| !p.is_empty())
            .ok_or_else(|| "kein Passwort gespeichert".to_string())?;
        match prompt {
            Prompt::Numbers(pos) => numbers_answer(&secret, pos, &mut OsRng),
            Prompt::Password => Ok(secret),
            Prompt::User => Err("keine Passwortabfrage".into()),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::{HashMap, HashSet};
    use std::time::Duration;

    use hamterm_ax25::{Address, Callsign, Control, Frame, LinkParams};
    use hamterm_transport::PortId;
    use tokio::sync::{broadcast, mpsc};
    use zeroize::Zeroizing;

    use super::super::state::Port;
    use super::super::{CommandReply, Credentials, Event};
    use super::*;
    use crate::incoming::{Directory, KnownStation, LoginSetup};
    use crate::settings::{PortKind, PortSettings, Settings};
    use crate::vault::SecretKind;

    const P1: PortId = PortId(1);
    /// 40 Zeichen, alle verschieden.
    const LOGIN: &str = "abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMN";
    const SYSOP: &str = "0123456789!#$%&()*+,-./;<=>?@[]^_{|}~OPQ";
    const PROMPT: &[u8] = b"\rOE2XZR>  35 19 27 39 29\r";
    const POS: [usize; 5] = [35, 19, 27, 39, 29];

    /// Verzeichnis mit Anmeldedaten je (Gegenstelle, eigenes Rufzeichen) und
    /// Digi-Einträgen.
    struct Dir(HashMap<(String, String), LoginSetup>, HashSet<String>);

    impl Directory for Dir {
        fn find(&self, _call: &str) -> Result<Option<KnownStation>, String> {
            Ok(None)
        }

        fn last_connection_ms(&self, _call: &str) -> Result<Option<i64>, String> {
            Ok(None)
        }

        fn login_setup(&self, call: &str, own_call: &str) -> Result<Option<LoginSetup>, String> {
            Ok(self
                .0
                .get(&(call.to_string(), own_call.to_string()))
                .cloned())
        }

        fn is_digi(&self, call: &str) -> Result<bool, String> {
            Ok(self.1.contains(call))
        }
    }

    /// Passwortspeicher-Ersatz: dieselben Passwörter für alle Stationen
    /// (mit `own` nur für dieses eigene Rufzeichen).
    struct Creds {
        login: Option<&'static str>,
        sysop: Option<&'static str>,
        fail: Option<&'static str>,
        own: Option<&'static str>,
    }

    impl Credentials for Creds {
        fn secret(
            &self,
            _call: &str,
            _kind: SecretKind,
        ) -> Result<Option<Zeroizing<String>>, String> {
            panic!("Anmeldung fragt je eigenem Rufzeichen (login_secret)");
        }

        fn login_secret(
            &self,
            _call: &str,
            own: &str,
            kind: SecretKind,
        ) -> Result<Option<Zeroizing<String>>, String> {
            if let Some(f) = self.fail {
                return Err(f.into());
            }
            if self.own.is_some_and(|o| o != own) {
                return Ok(None);
            }
            let v = match kind {
                SecretKind::Login => self.login,
                SecretKind::Sysop => self.sysop,
                SecretKind::Mail
                | SecretKind::Winlink
                | SecretKind::Aprs
                | SecretKind::StationKey
                | SecretKind::StationKeyOld => None,
            };
            Ok(v.map(|v| Zeroizing::new(v.to_string())))
        }
    }

    fn creds() -> Creds {
        Creds {
            login: Some(LOGIN),
            sysop: Some(SYSOP),
            fail: None,
            own: None,
        }
    }

    type Entry = ((String, String), LoginSetup);

    /// Anmeldedaten der Gegenstelle `call` für das eigene Rufzeichen OE2WAO.
    fn setup(call: &str, method: LoginMethod, user: &str) -> Entry {
        setup_for(call, "OE2WAO", method, user)
    }

    fn setup_for(call: &str, own: &str, method: LoginMethod, user: &str) -> Entry {
        (
            (call.to_string(), own.to_string()),
            LoginSetup {
                call: call.into(),
                method,
                user: user.into(),
            },
        )
    }

    fn numbers_box() -> Vec<Entry> {
        vec![setup("OE2XZR-8", LoginMethod::Numbers, "")]
    }

    struct T {
        e: Engine,
        rx: broadcast::Receiver<Event>,
        wire: mpsc::Receiver<Vec<u8>>,
        remote: String,
        /// Eigenes Rufzeichen der Sitzung (Ziel der Frames der Gegenstelle).
        local: String,
        ns: u8,
    }

    /// Engine für OE2WAO mit Verzeichnis und Passwortspeicher, Port ohne
    /// Socket; OE2XZR ist als Digi eingetragen.
    fn engine(entries: Vec<Entry>, creds: Creds) -> T {
        engine_with_digis(entries, &["OE2XZR"], creds)
    }

    fn engine_with_digis(entries: Vec<Entry>, digis: &[&str], creds: Creds) -> T {
        let mut s = Settings::default();
        s.set_single_call_on("OE2WAO", 0, P1);
        let (tx, rx) = broadcast::channel(1024);
        let mut e = Engine::new(
            s,
            tx,
            None,
            Some(Box::new(Dir(
                entries.into_iter().collect(),
                digis.iter().map(|d| d.to_string()).collect(),
            ))),
        );
        e.credentials = Some(Box::new(creds));
        let (wtx, wire) = mpsc::channel(1024);
        e.ports.insert(
            P1,
            Port {
                cfg: PortSettings {
                    id: P1,
                    name: "HAMNET".into(),
                    enabled: true,
                    kind: PortKind::Axudp {
                        remote_host: "127.0.0.1".into(),
                        remote_port: 1,
                        local_port: 1,
                        keepalive: true,
                    },
                    link: LinkParams::default(),
                    tx_charset: Default::default(),
                },
                tx: crate::engine::state::PortTx::Frames(wtx),
                live: None,
                generation: 1,
                forwarder: tokio::spawn(async {}),
                up: true,
                failed: false,
                last_error: None,
                reconnecting: None,
            },
        );
        T {
            e,
            rx,
            wire,
            remote: String::new(),
            local: "OE2WAO".into(),
            ns: 0,
        }
    }

    fn frame(src: &str, control: Control, command: bool, info: &[u8]) -> Vec<u8> {
        frame_to("OE2WAO", src, control, command, info)
    }

    fn frame_to(dest: &str, src: &str, control: Control, command: bool, info: &[u8]) -> Vec<u8> {
        let i = matches!(control, Control::I { .. });
        Frame {
            addr: Address {
                dest: Callsign::parse(dest).unwrap(),
                src: Callsign::parse(src).unwrap(),
                digis: vec![],
                command,
            },
            control,
            pid: i.then_some(0xF0),
            info: info.to_vec(),
        }
        .encode()
    }

    impl T {
        /// Ausgehende Verbindung zu `remote` aufbauen (UA der Gegenstelle).
        fn connect(&mut self, remote: &str) -> SessionId {
            self.connect_as(1, "OE2WAO", remote)
        }

        /// Ausgehende Verbindung mit der Unterkonfiguration `profile` des
        /// eigenen Rufzeichens `local`.
        fn connect_as(&mut self, profile: u32, local: &str, remote: &str) -> SessionId {
            let CommandReply::Session(id) = self.e.connect(P1, profile, remote, &[]).unwrap()
            else {
                panic!("keine Sitzung");
            };
            self.local = local.into();
            self.e.on_frame(
                P1,
                frame_to(local, remote, Control::UA { f: true }, false, &[]),
            );
            self.remote = remote.into();
            self.drain();
            id
        }

        /// Anruf von `remote` annehmen.
        fn incoming(&mut self, remote: &str) -> SessionId {
            self.e
                .on_frame(P1, frame(remote, Control::SABM { p: true }, true, &[]));
            self.remote = remote.into();
            self.drain();
            *self.e.sessions.keys().next().expect("Sitzung")
        }

        /// I-Frame der Gegenstelle.
        fn recv(&mut self, info: &[u8]) {
            let c = Control::I {
                ns: self.ns,
                nr: 0,
                p: false,
            };
            self.ns = (self.ns + 1) % 8;
            let (remote, local) = (self.remote.clone(), self.local.clone());
            self.e
                .on_frame(P1, frame_to(&local, &remote, c, true, info));
        }

        /// Texte der gesendeten I-Frames (ohne `\r`); leert `wire`.
        fn sent(&mut self) -> Vec<String> {
            let mut v = Vec::new();
            while let Ok(raw) = self.wire.try_recv() {
                let f = Frame::decode(&raw).expect("Frame");
                if matches!(f.control, Control::I { .. }) {
                    v.push(String::from_utf8_lossy(&f.info).replace('\r', ""));
                }
            }
            v
        }

        /// Anmelde-Ereignisse seit dem letzten Aufruf.
        fn events(&mut self) -> Vec<Event> {
            let mut v = Vec::new();
            while let Ok(e) = self.rx.try_recv() {
                if matches!(e, Event::LoginAnswered { .. } | Event::LoginFailed { .. }) {
                    v.push(e);
                }
            }
            v
        }

        fn drain(&mut self) {
            self.sent();
            self.events();
        }
    }

    fn solution(secret: &str) -> String {
        let c: Vec<char> = secret.chars().collect();
        POS.iter().map(|p| c[p - 1]).collect()
    }

    fn assert_answer(sent: &[String], secret: &str) {
        assert_eq!(sent.len(), 1, "genau eine Sendung");
        let a = &sent[0];
        assert!(a.contains(&solution(secret)), "Lösung fehlt");
        assert!((20..=40).contains(&a.chars().count()), "Länge");
    }

    fn answered(call: &str, sysop: bool) -> Event {
        Event::LoginAnswered {
            id: SessionId(1),
            call: call.into(),
            sysop,
        }
    }

    #[tokio::test(start_paused = true)]
    async fn answers_numbers_challenge_once() {
        let mut t = engine(numbers_box(), creds());
        t.connect("OE2XZR-8");
        t.recv(PROMPT);
        assert_answer(&t.sent(), LOGIN);
        assert_eq!(t.events(), vec![answered("OE2XZR-8", false)]);
        t.recv(PROMPT);
        assert!(t.sent().is_empty(), "nur eine Antwort");
        assert!(t.events().is_empty());
    }

    /// Zweites eigenes Rufzeichen OE2XKL (Unterkonfiguration 7) auf Port 1.
    fn add_xkl(t: &mut T) {
        t.e.settings.calls.push(crate::settings::CallSettings {
            call: "OE2XKL".into(),
            profiles: vec![crate::settings::SsidProfile {
                id: 7,
                ssids: vec![0],
                ports: vec![P1.0],
                ..Default::default()
            }],
            ..Default::default()
        });
    }

    #[tokio::test(start_paused = true)]
    async fn auto_login_uses_session_call() {
        let entries = vec![
            setup_for("OE2XZR-8", "OE2WAO", LoginMethod::Password, "wao"),
            setup_for("OE2XZR-8", "OE2XKL", LoginMethod::Numbers, ""),
        ];
        let creds = Creds {
            own: Some("OE2XKL"),
            ..creds()
        };
        let mut t = engine(entries, creds);
        add_xkl(&mut t);
        t.connect_as(7, "OE2XKL", "OE2XZR-8");
        t.recv(PROMPT);
        assert_answer(&t.sent(), LOGIN);
        assert_eq!(t.events(), vec![answered("OE2XZR-8", false)]);
    }

    #[tokio::test(start_paused = true)]
    async fn no_entry_for_own_call_means_no_auto_login() {
        let mut t = engine(numbers_box(), creds());
        add_xkl(&mut t);
        let id = t.connect_as(7, "OE2XKL", "OE2XZR-8");
        assert!(t.e.sessions[&id].login.armed.is_none(), "keine Automatik");
        t.recv(PROMPT);
        assert!(t.sent().is_empty());
        assert!(t.events().is_empty());
        // Auch keine SysOp-Anmeldung mit den Daten von OE2WAO.
        t.e.on_user_input(id, "sys");
        assert!(t.e.sessions[&id].login.armed.is_none());
    }

    #[tokio::test(start_paused = true)]
    async fn answers_after_hop_to_entry() {
        let mut t = engine(numbers_box(), creds());
        t.connect("OE2XZR");
        t.recv(b"*** connected to OE2XZR-8\r");
        t.recv(PROMPT);
        assert_answer(&t.sent(), LOGIN);
        assert_eq!(t.events(), vec![answered("OE2XZR-8", false)]);
    }

    #[tokio::test(start_paused = true)]
    async fn answers_prompt_in_same_packet_as_hop() {
        let mut t = engine(numbers_box(), creds());
        t.connect("OE2XZR");
        t.recv(b"*** connected to OE2XZR-8\rOE2XZR>  35 19 27 39 29\r");
        assert_answer(&t.sent(), LOGIN);
    }

    #[tokio::test(start_paused = true)]
    async fn no_answer_after_hop_reported_by_non_digi() {
        // Gegenstelle ist ein Nutzer (nicht als Digi eingetragen) und täuscht
        // eine Weiterverbindung zur Box vor.
        let mut t = engine_with_digis(numbers_box(), &[], creds());
        t.connect("OE5XYZ");
        t.recv(b"*** connected to OE2XZR-8\r");
        t.recv(PROMPT);
        assert!(t.sent().is_empty());
        assert!(t.events().is_empty());
    }

    #[tokio::test(start_paused = true)]
    async fn hop_refusal_names_only_calls() {
        let mut t = engine_with_digis(
            vec![setup("DB0ABC", LoginMethod::Password, "")],
            &[],
            creds(),
        );
        t.connect("OE5XYZ");
        t.recv(b"*** connected to DB0ABC\r");
        let mut hit = false;
        while let Ok(e) = t.rx.try_recv() {
            if let Event::Monitor(m) = &e {
                if m.summary.is_none() && m.text.contains("DB0ABC") {
                    hit |= m.text.contains("OE5XYZ") && m.text.contains("Digi");
                    assert!(!m.text.contains(LOGIN));
                }
            }
        }
        assert!(hit, "Debug-Meldung zur Weigerung");
        t.recv(b"Password:\r");
        assert!(t.sent().is_empty());
    }

    #[tokio::test(start_paused = true)]
    async fn no_answer_after_two_hops_with_non_digi_in_between() {
        let mut t = engine(numbers_box(), creds());
        t.connect("OE2XZR");
        t.recv(b"*** connected to OE5XYZ\r");
        t.recv(b"*** connected to OE2XZR-8\r");
        t.recv(PROMPT);
        assert!(t.sent().is_empty());
        assert!(t.events().is_empty());
    }

    #[tokio::test(start_paused = true)]
    async fn non_digi_in_chain_cannot_fake_hop_through_digi() {
        // Nutzer OE5XYZ hinter dem Digi täuscht eine Weiterverbindung zurück
        // über einen Digi-Eintrag und weiter zur Box vor.
        let mut t = engine(numbers_box(), creds());
        t.connect("OE2XZR");
        t.recv(b"*** connected to OE5XYZ\r");
        t.recv(b"*** connected to OE2XZR\r");
        t.recv(b"*** connected to OE2XZR-8\r");
        let mut refused = false;
        while let Ok(e) = t.rx.try_recv() {
            if let Event::Monitor(m) = &e {
                refused |= m.summary.is_none()
                    && m.text.contains("OE2XZR-8")
                    && m.text.contains("OE5XYZ ist nicht als Digi eingetragen");
            }
        }
        assert!(refused, "Weigerung im Monitor");
        t.recv(PROMPT);
        assert!(t.sent().is_empty());
        assert!(t.events().is_empty());
    }

    #[tokio::test(start_paused = true)]
    async fn automation_answers_box_once_and_ignores_later_hops() {
        // Mail über Funk: Anmeldung an der Box hinter dem Knoten wie
        // gewohnt; nach `TargetReached` wechseln Knotenmeldungen (z. B. im
        // Mail-Text) das Ziel nicht mehr und schalten nichts scharf.
        let mut t = engine(numbers_box(), creds());
        let id = t.connect("OE2XZR");
        t.e.set_raw_tap(id, true).unwrap();
        t.recv(b"*** connected to OE2XZR-8\r");
        t.recv(PROMPT);
        assert_answer(&t.sent(), LOGIN);
        t.e.set_target_reached(id).unwrap();
        t.drain();
        t.recv(b"*** reconnected to OE2XZR\r*** connected to OE2XZR-8\r");
        t.recv(PROMPT);
        assert!(t.sent().is_empty());
        assert!(t.events().is_empty());
        assert_eq!(t.e.sessions[&id].hops.hops(), ["OE2XZR-8".to_string()]);
    }

    #[tokio::test(start_paused = true)]
    async fn automation_send_ends_login_wait() {
        let mut t = engine(numbers_box(), creds());
        let id = t.connect("OE2XZR-8");
        t.e.set_raw_tap(id, true).unwrap();
        t.e.send_raw(id, b"D\r").unwrap();
        t.drain();
        t.recv(PROMPT);
        assert!(t.sent().is_empty());
        assert!(t.events().is_empty());
    }

    /// Reine Sitzung (Winlink-Gateway): keine Anmelde-Automatik, auch nicht
    /// nach einer Weiterverbindung über einen Knoten.
    #[tokio::test(start_paused = true)]
    async fn pure_session_never_answers_login() {
        let mut t = engine(numbers_box(), creds());
        let id = t.connect("OE2XZR-8");
        t.e.set_raw_tap(id, true).unwrap();
        t.e.set_pure(id).unwrap();
        t.recv(PROMPT);
        assert!(t.sent().is_empty());
        assert!(t.events().is_empty());
        let mut t = engine(numbers_box(), creds());
        let id = t.connect("OE2XZR");
        t.e.set_raw_tap(id, true).unwrap();
        t.e.set_pure(id).unwrap();
        t.recv(b"*** connected to OE2XZR-8\r");
        t.recv(PROMPT);
        assert!(t.sent().is_empty());
        assert!(t.events().is_empty());
        // Nur in einer Automatik-Sitzung.
        let mut t = engine(vec![], creds());
        let id = t.connect("OE2XZR-8");
        assert!(t.e.set_pure(id).is_err());
    }

    /// Review W2a F4: In der reinen Sitzung weist die Engine Eingaben
    /// (`Command::Send`) ab; nur `SendRaw` des Aufrufers geht hinaus.
    #[tokio::test(start_paused = true)]
    async fn pure_session_refuses_user_input() {
        let mut t = engine(vec![], creds());
        let id = t.connect("OE2XZR-11");
        t.e.set_raw_tap(id, true).unwrap();
        t.e.set_pure(id).unwrap();
        t.drain();
        assert_eq!(
            t.e.send_user(id, "Hallo\r"),
            Err(crate::engine::MSG_PURE_INPUT.to_string())
        );
        assert!(t.sent().is_empty());
        assert!(matches!(
            t.e.send_raw(id, b"FF\r"),
            Ok(crate::CommandReply::Sent(_))
        ));
        assert!(!t.sent().is_empty());
        // Ohne reine Sitzung bleibt die Eingabe erlaubt.
        let mut t = engine(vec![], creds());
        let id = t.connect("OE2XZR-8");
        t.e.set_raw_tap(id, true).unwrap();
        t.drain();
        assert!(t.e.send_user(id, "Hallo\r").is_ok());
    }

    #[tokio::test(start_paused = true)]
    async fn automation_ignores_comp_and_remote_lines() {
        let mut t = engine(vec![], creds());
        let id = t.connect("OE2XZR-8");
        t.e.set_raw_tap(id, true).unwrap();
        t.recv(b"//COMP 1\r//RT x\r//INFO\r");
        assert!(t.sent().is_empty());
        assert!(!t.e.sessions[&id].comp);
        // Der Text kommt trotzdem an.
        let mut text = String::new();
        while let Ok(e) = t.rx.try_recv() {
            if let Event::SessionData { text: x, .. } = e {
                text.push_str(&x);
            }
        }
        assert!(
            text.contains("//COMP 1") && text.contains("//RT x"),
            "{text:?}"
        );
    }

    #[tokio::test(start_paused = true)]
    async fn answers_again_after_leaving_and_reentering_box() {
        // `b` aus der Box (Rückverbindung zum Digi), `m` wieder hinein.
        let mut t = engine(numbers_box(), creds());
        let id = t.connect("OE2XZR");
        t.recv(b"*** connected to OE2XZR-8\r");
        t.recv(PROMPT);
        assert_answer(&t.sent(), LOGIN);
        t.drain();
        t.recv(b"*** reconnected to OE2XZR\r");
        assert!(t.e.sessions[&id].hops.hops().is_empty());
        t.recv(b"*** connected to OE2XZR-8\r");
        t.recv(PROMPT);
        assert_answer(&t.sent(), LOGIN);
        assert_eq!(t.events(), vec![answered("OE2XZR-8", false)]);
    }

    #[tokio::test(start_paused = true)]
    async fn answers_after_reconnect_to_entry() {
        let mut t = engine(numbers_box(), creds());
        let id = t.connect("OE2XZR");
        t.recv(b"*** connected to OE5XYZ\r");
        t.recv(b"*** reconnected to OE2XZR-8\r");
        assert_eq!(t.e.sessions[&id].hops.hops(), ["OE2XZR-8".to_string()]);
        t.recv(PROMPT);
        assert_answer(&t.sent(), LOGIN);
        assert_eq!(t.events(), vec![answered("OE2XZR-8", false)]);
    }

    #[tokio::test(start_paused = true)]
    async fn answers_after_reconnect_to_link_remote() {
        let mut t = engine(vec![setup("OE2XZR", LoginMethod::Numbers, "")], creds());
        let id = t.connect("OE2XZR");
        t.recv(PROMPT);
        t.drain();
        t.recv(b"*** connected to OE5XYZ\r");
        t.recv(b"*** reconnected to OE2XZR\r");
        assert!(t.e.sessions[&id].hops.hops().is_empty());
        t.recv(PROMPT);
        assert_answer(&t.sent(), LOGIN);
        assert_eq!(t.events(), vec![answered("OE2XZR", false)]);
    }

    #[tokio::test(start_paused = true)]
    async fn reconnect_behind_non_digi_does_not_arm() {
        // Die Digi-Prüfung der Kette gilt auch nach einer Rückverbindung.
        let mut t = engine_with_digis(numbers_box(), &[], creds());
        let id = t.connect("OE5XYZ");
        t.recv(b"*** connected to DB0ABC\r");
        t.recv(b"*** reconnected to OE2XZR-8\r");
        assert_eq!(t.e.sessions[&id].hops.hops(), ["OE2XZR-8".to_string()]);
        assert!(t.e.sessions[&id].login.armed.is_none());
        t.recv(PROMPT);
        assert!(t.sent().is_empty());
        assert!(t.events().is_empty());
    }

    #[tokio::test(start_paused = true)]
    async fn sysop_on_hop_after_reconnect_answers() {
        let mut t = engine(numbers_box(), creds());
        let id = t.connect("OE2XZR");
        t.recv(b"*** connected to OE2XZR-8\r");
        t.recv(PROMPT);
        t.recv(b"*** reconnected to OE2XZR\r*** connected to OE2XZR-8\r");
        t.recv(PROMPT);
        t.drain();
        t.e.send_user(id, "sysop\n").unwrap();
        t.sent();
        t.recv(PROMPT);
        assert_answer(&t.sent(), SYSOP);
        assert_eq!(t.events(), vec![answered("OE2XZR-8", true)]);
    }

    #[test]
    fn sysop_command_variants() {
        for w in [
            "sy", "SY", "sys", "Syso", "SYSOP", "sysop  ", "priv", "PRIV",
        ] {
            assert!(is_sysop_command(w), "{w}");
        }
        for w in ["s", "sysops", "system", "pr", "privat", "l", "", "x sys"] {
            assert!(!is_sysop_command(w), "{w}");
        }
    }

    #[tokio::test(start_paused = true)]
    async fn sy_arms_sysop() {
        let mut t = engine(numbers_box(), creds());
        let id = t.connect("OE2XZR-8");
        t.recv(PROMPT);
        t.drain();
        t.e.send_user(id, "SY\n").unwrap();
        t.sent();
        t.recv(PROMPT);
        assert_answer(&t.sent(), SYSOP);
        assert_eq!(t.events(), vec![answered("OE2XZR-8", true)]);
    }

    #[tokio::test(start_paused = true)]
    async fn sysop_on_link_target_still_allowed_after_reconnect() {
        // Direkt verbundene Box: SysOp bleibt nach einer Rückverbindung erlaubt.
        let mut t = engine(numbers_box(), creds());
        let id = t.connect("OE2XZR-8");
        t.recv(PROMPT);
        t.recv(b"*** connected to OE5XYZ\r");
        t.recv(b"*** reconnected to OE2XZR-8\r");
        t.drain();
        t.e.send_user(id, "priv\n").unwrap();
        t.sent();
        t.recv(PROMPT);
        assert_eq!(t.events(), vec![answered("OE2XZR-8", true)]);
    }

    #[tokio::test(start_paused = true)]
    async fn user_input_disarms_login_wait() {
        let mut t = engine(numbers_box(), creds());
        let id = t.connect("OE2XZR-8");
        t.e.send_user(id, "hallo\n").unwrap();
        t.sent();
        assert!(t.e.sessions[&id].login.armed.is_none());
        t.recv(PROMPT);
        assert!(t.sent().is_empty());
        assert!(t.events().is_empty());
    }

    #[tokio::test(start_paused = true)]
    async fn priv_during_login_wait_answers_with_sysop_secret() {
        // Wartende Anmeldung: `priv` beendet sie, die folgende Abfrage gilt
        // dem SysOp-Zugang.
        let mut t = engine(numbers_box(), creds());
        let id = t.connect("OE2XZR-8");
        t.e.send_user(id, "priv\n").unwrap();
        t.sent();
        t.recv(PROMPT);
        assert_answer(&t.sent(), SYSOP);
        assert_eq!(t.events(), vec![answered("OE2XZR-8", true)]);
    }

    #[tokio::test(start_paused = true)]
    async fn user_input_after_priv_disarms_sysop_wait() {
        let mut t = engine(numbers_box(), creds());
        let id = t.connect("OE2XZR-8");
        t.recv(PROMPT);
        t.drain();
        t.e.send_user(id, "priv\n").unwrap();
        t.e.send_user(id, "x\n").unwrap();
        t.sent();
        assert!(t.e.sessions[&id].login.armed.is_none());
        t.recv(PROMPT);
        assert!(t.sent().is_empty());
        assert!(t.events().is_empty());
    }

    #[tokio::test(start_paused = true)]
    async fn answers_after_two_hops_through_digis() {
        let mut t = engine_with_digis(numbers_box(), &["OE2XZR", "OE5DGI"], creds());
        t.connect("OE2XZR");
        t.recv(b"*** connected to OE5DGI\r");
        t.recv(b"*** connected to OE2XZR-8\r");
        t.recv(PROMPT);
        assert_answer(&t.sent(), LOGIN);
    }

    #[tokio::test(start_paused = true)]
    async fn sysop_not_armed_after_hop_through_non_digi() {
        // Der Login wäre ohnehin verweigert; `priv` darf das nicht umgehen.
        let mut t = engine_with_digis(numbers_box(), &[], creds());
        let id = t.connect("OE5XYZ");
        t.recv(b"*** connected to OE2XZR-8\r");
        t.e.send_user(id, "priv\n").unwrap();
        t.sent();
        assert!(t.e.sessions[&id].login.armed.is_none());
        t.recv(PROMPT);
        assert!(t.sent().is_empty());
        assert!(t.events().is_empty());
    }

    #[tokio::test(start_paused = true)]
    async fn old_target_text_before_hop_line_is_not_answered() {
        // Abfrage des alten (nicht eingerichteten) Ziels steht im selben
        // Paket vor der Weiterverbindung: nicht mit dem neuen Eintrag beantworten.
        let mut t = engine(numbers_box(), creds());
        t.connect("OE2XZR");
        t.recv(b"OE2XZR>  35 19 27 39 29\r*** connected to OE2XZR-8\r");
        assert!(t.sent().is_empty());
        assert!(t.events().is_empty());
        // Die nächste Abfrage gilt dem neuen Ziel.
        t.recv(PROMPT);
        assert_answer(&t.sent(), LOGIN);
    }

    #[tokio::test(start_paused = true)]
    async fn sysop_refusal_is_reported_in_monitor() {
        let mut t = engine(
            numbers_box(),
            Creds {
                login: Some(LOGIN),
                sysop: None,
                fail: None,
                own: None,
            },
        );
        let id = t.connect("OE2XZR-8");
        t.recv(PROMPT);
        t.drain();
        t.e.send_user(id, "sys\n").unwrap();
        let mut hit = false;
        while let Ok(e) = t.rx.try_recv() {
            if let Event::Monitor(m) = &e {
                hit |=
                    m.summary.is_none() && m.text.contains("SysOp") && m.text.contains("OE2XZR-8");
            }
        }
        assert!(hit, "Debug-Meldung");
    }

    /// Kette von Digis mit je eigenem Eintrag (Zahlenabfrage): jede
    /// Weiterverbindung schaltet neu scharf.
    const DIGI_HOPS: [&str; 4] = ["OE5AA", "OE5AB", "OE5AC", "OE5AD"];

    fn digi_chain(creds: Creds) -> T {
        let entries = DIGI_HOPS
            .iter()
            .map(|c| setup(c, LoginMethod::Numbers, ""))
            .collect();
        let mut digis = vec!["OE2XZR"];
        digis.extend(DIGI_HOPS);
        engine_with_digis(entries, &digis, creds)
    }

    fn hop_line(call: &str) -> Vec<u8> {
        format!("*** connected to {call}\r").into_bytes()
    }

    #[tokio::test(start_paused = true)]
    async fn at_most_three_login_answers_per_session() {
        let mut t = digi_chain(creds());
        t.connect("OE2XZR");
        let mut answers = 0;
        let mut exhausted = 0;
        for hop in DIGI_HOPS {
            t.recv(&hop_line(hop));
            t.recv(PROMPT);
            answers += t.sent().len();
            while let Ok(e) = t.rx.try_recv() {
                if matches!(&e, Event::Monitor(m) if m.summary.is_none() && m.text.contains("ausgeschöpft"))
                {
                    exhausted += 1;
                }
            }
        }
        assert_eq!(answers, 3);
        assert_eq!(exhausted, 1, "Hinweis nur einmal");
    }

    #[tokio::test(start_paused = true)]
    async fn failed_answers_count_and_reset_does_not_refill() {
        let mut t = digi_chain(Creds {
            login: Some("kurz"),
            sysop: None,
            fail: None,
            own: None,
        });
        t.connect("OE2XZR");
        let mut failed = 0;
        for (i, hop) in DIGI_HOPS.into_iter().enumerate() {
            t.recv(&hop_line(hop));
            t.recv(PROMPT);
            failed += t.events().len();
            if i == 1 {
                // Neuaufbau durch die Gegenstelle setzt das Budget nicht zurück.
                let remote = t.remote.clone();
                t.e.on_frame(P1, frame(&remote, Control::SABM { p: true }, true, &[]));
                t.ns = 0;
                t.drain();
            }
        }
        assert_eq!(failed, 3);
    }

    #[tokio::test(start_paused = true)]
    async fn at_most_three_sysop_answers_per_session() {
        let mut t = engine(numbers_box(), creds());
        let id = t.connect("OE2XZR-8");
        t.recv(PROMPT);
        t.drain();
        // Gezählt über die Ereignisse: ohne Bestätigungen der Gegenstelle
        // wäre das Sendefenster nach wenigen I-Frames voll.
        let mut answers = 0;
        for _ in 0..4 {
            t.e.send_user(id, "priv\n").unwrap();
            t.recv(PROMPT);
            answers += t
                .events()
                .iter()
                .filter(|e| matches!(e, Event::LoginAnswered { sysop: true, .. }))
                .count();
        }
        assert_eq!(answers, 3);
    }

    #[tokio::test(start_paused = true)]
    async fn no_answer_for_other_station() {
        let mut t = engine(numbers_box(), creds());
        t.connect("OE2XZR");
        t.recv(PROMPT);
        assert!(t.sent().is_empty());
        assert!(t.events().is_empty());
    }

    #[tokio::test(start_paused = true)]
    async fn hop_to_station_without_entry_disarms() {
        let mut t = engine(numbers_box(), creds());
        t.connect("OE2XZR-8");
        t.recv(b"*** connected to OE5XYZ\r");
        t.recv(PROMPT);
        assert!(t.sent().is_empty());
        assert!(t.events().is_empty());
    }

    #[tokio::test(start_paused = true)]
    async fn no_answer_after_deadline() {
        let mut t = engine(numbers_box(), creds());
        let id = t.connect("OE2XZR-8");
        assert!(t.e.sessions[&id].login.armed.is_some(), "wartet");
        tokio::time::advance(Duration::from_millis(121_000)).await;
        t.e.tick();
        assert!(t.e.sessions[&id].login.armed.is_none(), "Frist abgelaufen");
        t.drain();
        t.recv(PROMPT);
        assert!(t.sent().is_empty());
        assert!(t.events().is_empty());
    }

    #[tokio::test(start_paused = true)]
    async fn no_answer_on_incoming_connection() {
        let mut t = engine(numbers_box(), creds());
        let id = t.incoming("OE2XZR-8");
        t.recv(PROMPT);
        assert!(t.sent().is_empty());
        assert!(t.events().is_empty());
        // Auch `priv` schaltet bei Anrufern nichts scharf.
        t.e.send_user(id, "priv\n").unwrap();
        t.sent();
        t.recv(PROMPT);
        assert!(t.sent().is_empty());
        assert!(t.events().is_empty());
    }

    #[tokio::test(start_paused = true)]
    async fn short_secret_fails_without_sending() {
        let mut t = engine(
            numbers_box(),
            Creds {
                login: Some("0123456789"),
                sysop: None,
                fail: None,
                own: None,
            },
        );
        t.connect("OE2XZR-8");
        t.recv(PROMPT);
        assert!(t.sent().is_empty());
        let ev = t.events();
        assert!(
            matches!(&ev[..], [Event::LoginFailed { call, sysop: false, .. }] if call == "OE2XZR-8"),
            "{ev:?}"
        );
        // Danach wird nicht mehr gewartet.
        t.recv(PROMPT);
        assert!(t.sent().is_empty());
        assert!(t.events().is_empty());
    }

    #[tokio::test(start_paused = true)]
    async fn missing_secret_fails_without_sending() {
        let mut t = engine(
            numbers_box(),
            Creds {
                login: None,
                sysop: None,
                fail: None,
                own: None,
            },
        );
        t.connect("OE2XZR-8");
        t.recv(PROMPT);
        assert!(t.sent().is_empty());
        let ev = t.events();
        assert!(matches!(&ev[..], [Event::LoginFailed { .. }]), "{ev:?}");
    }

    #[tokio::test(start_paused = true)]
    async fn password_prompt_split_across_frames() {
        let mut t = engine(
            vec![setup("DB0ABC", LoginMethod::Password, "")],
            Creds {
                login: Some("geheim 123"),
                sysop: None,
                fail: None,
                own: None,
            },
        );
        t.connect("DB0ABC");
        t.recv(b"Pass");
        assert!(t.sent().is_empty());
        t.recv(b"word:");
        assert_eq!(t.sent(), vec!["geheim 123".to_string()]);
        assert_eq!(t.events(), vec![answered("DB0ABC", false)]);
        // Zeilenende danach: keine zweite Antwort.
        t.recv(b"\r");
        assert!(t.sent().is_empty());
    }

    #[tokio::test(start_paused = true)]
    async fn sends_user_once_then_password() {
        let mut t = engine(
            vec![setup("DB0ABC", LoginMethod::Password, "oe2wao")],
            creds(),
        );
        t.connect("DB0ABC");
        t.recv(b"login:");
        assert_eq!(t.sent(), vec!["oe2wao".to_string()]);
        assert!(
            t.events().is_empty(),
            "Benutzername zählt nicht als Antwort"
        );
        t.recv(b"\rlogin:\r");
        assert!(t.sent().is_empty(), "Benutzername nur einmal");
        t.recv(b"Password:\r");
        assert_eq!(t.sent(), vec![LOGIN.to_string()]);
        assert_eq!(t.events(), vec![answered("DB0ABC", false)]);
    }

    #[tokio::test(start_paused = true)]
    async fn numbers_prompt_only_on_complete_line() {
        let mut t = engine(numbers_box(), creds());
        t.connect("OE2XZR-8");
        t.recv(b"OE2XZR> 35 19 27");
        assert!(t.sent().is_empty(), "angefangene Zeile");
        t.recv(b" 39 29\r");
        assert_answer(&t.sent(), LOGIN);
    }

    #[tokio::test(start_paused = true)]
    async fn sysop_armed_by_priv() {
        let mut t = engine(numbers_box(), creds());
        let id = t.connect("OE2XZR-8");
        t.recv(PROMPT);
        assert_answer(&t.sent(), LOGIN);
        t.drain();
        // Ohne vorheriges `priv`: keine Antwort.
        t.recv(PROMPT);
        assert!(t.sent().is_empty());
        t.e.send_user(id, "PRIV\n").unwrap();
        assert_eq!(t.sent(), vec!["PRIV".to_string()]);
        t.recv(PROMPT);
        assert_answer(&t.sent(), SYSOP);
        assert_eq!(t.events(), vec![answered("OE2XZR-8", true)]);
        t.recv(PROMPT);
        assert!(t.sent().is_empty(), "nur eine Antwort je `priv`");
    }

    #[tokio::test(start_paused = true)]
    async fn sysop_expires_after_30_s() {
        let mut t = engine(numbers_box(), creds());
        let id = t.connect("OE2XZR-8");
        t.recv(PROMPT);
        t.drain();
        t.e.send_user(id, "sys\n").unwrap();
        t.sent();
        tokio::time::advance(Duration::from_millis(30_001)).await;
        t.recv(PROMPT);
        assert!(t.sent().is_empty());
        assert!(t.events().is_empty());
    }

    #[tokio::test(start_paused = true)]
    async fn sysop_not_armed_without_stored_secret() {
        let mut t = engine(
            numbers_box(),
            Creds {
                login: Some(LOGIN),
                sysop: None,
                fail: None,
                own: None,
            },
        );
        let id = t.connect("OE2XZR-8");
        t.recv(PROMPT);
        t.drain();
        t.e.send_user(id, "sys\n").unwrap();
        t.sent();
        assert!(t.e.sessions[&id].login.armed.is_none());
        t.recv(PROMPT);
        assert!(t.sent().is_empty());
        assert!(t.events().is_empty());
    }

    #[tokio::test(start_paused = true)]
    async fn vault_error_reports_failed() {
        let mut t = engine(
            numbers_box(),
            Creds {
                login: None,
                sysop: None,
                fail: Some("Passwortspeicher nicht lesbar"),
                own: None,
            },
        );
        t.connect("OE2XZR-8");
        t.recv(PROMPT);
        assert!(t.sent().is_empty());
        assert_eq!(
            t.events(),
            vec![Event::LoginFailed {
                id: SessionId(1),
                call: "OE2XZR-8".into(),
                sysop: false,
                reason: "Passwortspeicher nicht lesbar".into(),
            }]
        );
    }

    #[tokio::test(start_paused = true)]
    async fn disconnect_ends_waiting() {
        let mut t = engine(numbers_box(), creds());
        let id = t.connect("OE2XZR-8");
        assert!(t.e.sessions[&id].login.armed.is_some(), "wartet");
        let remote = t.remote.clone();
        t.e.on_frame(P1, frame(&remote, Control::DISC { p: true }, true, &[]));
        assert!(t.e.sessions[&id].login.armed.is_none());
    }

    #[tokio::test(start_paused = true)]
    async fn debug_messages_name_call_but_never_secret() {
        let mut t = engine(vec![setup("DB0ABC", LoginMethod::Password, "")], creds());
        t.connect("DB0ABC");
        t.recv(b"Password:\r");
        let mut seen = false;
        while let Ok(e) = t.rx.try_recv() {
            match &e {
                // Frame-Einträge zeigen die Aussendung roh (Monitor = Rohansicht).
                Event::Monitor(m) if m.summary.is_some() => {}
                Event::Monitor(m) => {
                    seen |= m.text.contains("DB0ABC") && m.text.contains("Anmeld");
                    assert!(!m.text.contains(LOGIN), "Debug enthält Passwort");
                }
                other => assert!(
                    !format!("{other:?}").contains(LOGIN),
                    "Ereignis enthält Passwort"
                ),
            }
        }
        assert!(seen, "Debug-Meldung mit Rufzeichen");
    }

    #[tokio::test(start_paused = true)]
    async fn login_debug_messages_reach_log_without_secret() {
        use crate::diagnostics::testing::Capture;
        use crate::diagnostics::{logfile::subscriber, LogLevel};
        // Stufe Debug: alles, was ins Protokoll gehen kann, wird durchsucht.
        let cap = Capture::default();
        let (sub, _ctl) = subscriber(cap.clone(), LogLevel::Debug);
        crate::diagnostics::testing::keep_callsites_enabled();
        let _guard = tracing::subscriber::set_default(sub);
        let mut t = engine(vec![setup("DB0ABC", LoginMethod::Password, "")], creds());
        t.connect("DB0ABC");
        t.recv(b"Password:\r");
        assert!(
            t.sent().iter().any(|l| l.contains(LOGIN)),
            "Antwort gesendet"
        );
        // Danach SysOp-Anmeldung mit gespeichertem SysOp-Passwort.
        let id = SessionId(1);
        t.e.send_user(id, "sys\n").unwrap();
        t.sent();
        t.recv(b"Password:\r");
        assert!(
            t.sent().iter().any(|l| l.contains(SYSOP)),
            "SysOp-Antwort gesendet"
        );
        let log = cap.text();
        assert!(!log.contains(LOGIN), "Protokoll enthält Passwort: {log}");
        assert!(
            !log.contains(SYSOP),
            "Protokoll enthält SysOp-Passwort: {log}"
        );
        assert!(
            log.lines()
                .any(|l| l.contains(" INFO  engine: ") && l.contains("SysOp-Anmeldung an DB0ABC")),
            "{log}"
        );
        // Anmelde-Meldung der Automatik auf Stufe Info, mit Rufzeichen.
        assert!(
            log.lines().any(|l| l.contains(" INFO  engine: ")
                && l.contains("DB0ABC")
                && l.contains("Anmeld")),
            "{log}"
        );
    }
}
