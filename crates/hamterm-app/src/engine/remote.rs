//! Fernsteuerbefehle der Gegenstelle („//“), wie in Packet-Terminals üblich:
//! `//HELP`, `//INFO`, `//NEWS`, `//NAME`, `//RT` (Umlaufzeit), `//UPTIME`,
//! `//ACTIVITY`, `//MHEARD`, `//CSTAT` (`//CS`), `//TIME`, `//VERSION`,
//! `//ECHO`, `//RING`, `//QUIT` (`//BYE`). `//COMP` hat einen eigenen Weg (`comp.rs`).
//!
//! **Umlaufzeit (`//RT`, `//RTT`)** wie in Packet-Programmen üblich (z. B.
//! FlexPacket): Der Empfänger antwortet mit `//E //RT <Kennung>`. Die
//! Gegenstelle schickt per Echo `//RT <Kennung>` zurück; die Zeit zwischen
//! Senden und Empfang ist die Umlaufzeit von Endpunkt zu Endpunkt, auch über
//! Digipeater und Knoten.
//!
//! **Echo (`//E <Text>`)** schickt den Text unverändert am Zeilenanfang
//! zurück; so löst `//E //MH` den Befehl beim Absender aus (siehe `echo_text`).
//!
//! Befehle ohne Angaben gelten nur ohne weiteren Text in der Zeile: Eine
//! Befehlsliste wie „//HELP //INFO …“ (z. B. die Antwort eines anderen
//! Programms) ist kein Befehl.
//!
//! Regeln: nur ganze Zeilen der Gegenstelle, die mit `//` beginnen; Schalter
//! `station.remote_commands`; nie bei Zielen, die im Stationsverzeichnis als
//! Mailbox oder Digi stehen (sonst schaukeln sich Programme hoch); höchstens
//! [`MAX_PER_MINUTE`] Befehle je Minute und Sitzung. Antworten beginnen nie mit
//! `/` (außer Umlaufzeit-Messung und Echo).

use std::collections::BTreeMap;

use hamterm_ax25::{Callsign, LinkState};

use super::comp::parse_comp_line;
use super::state::Engine;
use super::{Event, PeerInfoOutcome, SessionId};
use crate::incoming;
use crate::peer::{parse_control, PeerInfo};
use crate::settings::{AcceptMode, TextTemplate};
use crate::store::StationKind;
use crate::template::{self, format_duration};

/// Höchstzahl beantworteter Befehle je Sitzung in [`WINDOW_MS`].
pub const MAX_PER_MINUTE: usize = 20;
const WINDOW_MS: u64 = 60_000;
/// Längste Zeile, die als Befehl gilt.
pub const MAX_LINE: usize = 256;
/// Längster übernommener Name (`//NAME`).
const MAX_NAME: usize = 40;
/// Längste Kennung der Umlaufzeit-Messung.
const MAX_TOKEN: usize = 32;
/// Einträge in der Antwort auf `//MHEARD`.
pub const MHEARD_LINES: usize = 10;
/// Höchstzahl der Verbindungen in der Antwort auf `//CSTAT`.
const CSTAT_LINES: usize = 10;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RemoteCmd {
    Help,
    Info,
    News,
    Name(String),
    /// `//RT`, `//RTT`: Umlaufzeit messen.
    RoundTrip,
    /// `//RT <Kennung>`: Rückmeldung der Gegenstelle auf unser `//E //RT`.
    RoundTripAnswer(String),
    /// `//UPTIME`: Laufzeit von hamterm und der Verbindung.
    Uptime,
    /// `//ACTIVITY`: letzte Eingabe des Funkers.
    Activity,
    /// `//MHEARD`: zuletzt gehörte Stationen.
    Heard,
    /// `//CSTAT`, `//CS`: offene Verbindungen des angerufenen Rufzeichens.
    Connections,
    Time,
    Version,
    Echo(String),
    Ring,
    Quit,
    Unknown(String),
}

/// Gültige Kennung der Umlaufzeit-Messung: Buchstaben und Ziffern.
fn token_ok(t: &str) -> bool {
    !t.is_empty() && t.len() <= MAX_TOKEN && t.chars().all(|c| c.is_ascii_alphanumeric())
}

/// Erkennt eine Befehlszeile (Groß/klein egal). `//COMP` und Zeilen ohne
/// Befehlsnamen sind kein Fernsteuerbefehl (`None`).
pub fn parse_remote(line: &str) -> Option<RemoteCmd> {
    let line = line.trim_end_matches(['\r', '\n']).trim_start();
    if line.len() > MAX_LINE {
        return None;
    }
    let rest = line.strip_prefix("//")?;
    let (name, args) = match rest.find(char::is_whitespace) {
        Some(i) => (&rest[..i], rest[i..].trim()),
        None => (rest, ""),
    };
    if name.is_empty() || !name.chars().all(|c| c.is_ascii_alphanumeric() || c == '?') {
        return None;
    }
    let upper = name.to_ascii_uppercase();
    let cmd = match upper.as_str() {
        "COMP" => return None,
        "NAME" | "N" => return Some(RemoteCmd::Name(args.to_string())),
        "ECHO" | "E" => return Some(RemoteCmd::Echo(args.to_string())),
        "RT" | "RTT" if !args.is_empty() => {
            return token_ok(args).then(|| RemoteCmd::RoundTripAnswer(args.to_string()))
        }
        "HELP" | "H" | "?" => RemoteCmd::Help,
        "INFO" | "I" => RemoteCmd::Info,
        "NEWS" => RemoteCmd::News,
        "RT" | "RTT" => RemoteCmd::RoundTrip,
        "UPTIME" | "UP" => RemoteCmd::Uptime,
        "ACTIVITY" | "ACT" => RemoteCmd::Activity,
        "MHEARD" | "MH" => RemoteCmd::Heard,
        "CSTAT" | "CS" => RemoteCmd::Connections,
        "TIME" | "DATE" => RemoteCmd::Time,
        "VERSION" | "VER" | "V" => RemoteCmd::Version,
        "RING" => RemoteCmd::Ring,
        "QUIT" | "BYE" | "Q" | "B" => RemoteCmd::Quit,
        _ => RemoteCmd::Unknown(upper),
    };
    // Weiterer Text in der Zeile: kein Befehl (z. B. eine Befehlsliste).
    if !args.is_empty() {
        return None;
    }
    Some(cmd)
}

/// Antwort auf `//ECHO`: der Text unverändert, damit ein Befehl darin bei der
/// Gegenstelle auslöst. Schleifen gibt es nicht, jedes Echo nimmt ein `//E`
/// weg. Nur Zeilen, die Kompression, Dateiübertragung oder den hamterm-Modus
/// schalten, bekommen „> “ davor: Hier schaltet niemand mit.
///
/// Haben wir selbst angerufen (`incoming` = `false`), kann am anderen Ende
/// eine Mailbox stehen und die Zeile aus einer fremden Mail stammen. Dort
/// kommen nur `//`-Zeilen unverändert zurück; anderer Text wäre womöglich ein
/// Befehl unter unserem Login.
fn echo_text(args: &str, incoming: bool) -> String {
    let upper = args.to_ascii_uppercase();
    let switches = parse_comp_line(args.as_bytes()).is_some()
        || parse_control(args).is_some()
        || ["#BIN#", "#OK#", "#NO#", "#ABORT#", "#DIDADIT#"]
            .iter()
            .any(|m| upper.starts_with(m));
    if switches || !(incoming || args.starts_with("//")) {
        format!("> {args}")
    } else {
        args.to_string()
    }
}

/// Antworttext ohne Befehlszeilen: Jede Zeile, die (nach Leerraum) mit „/“
/// beginnt, bekommt „> “ davor – sonst löst sie bei der Gegenstelle einen
/// Befehl aus (Schleife zwischen zwei Programmen).
pub fn defuse(text: &str) -> String {
    let mut out = String::new();
    for line in text.trim_end_matches(['\r', '\n']).split('\n') {
        let line = line.trim_end_matches('\r');
        if line.trim_start().starts_with('/') {
            out.push_str("> ");
        }
        out.push_str(line);
        out.push('\n');
    }
    out
}

/// Umlaufzeit in Sekunden mit einer Nachkommastelle („1,8 s“ bzw. „1.8 s“).
fn seconds(ms: u64, de: bool) -> String {
    let s = format!("{:.1} s", ms as f64 / 1000.0);
    if de {
        s.replace('.', ",")
    } else {
        s
    }
}

/// Antwort auf Deutsch (Oberfläche Deutsch) oder Englisch.
fn tr<'a>(de: bool, d: &'a str, e: &'a str) -> &'a str {
    if de {
        d
    } else {
        e
    }
}

/// Eine gehörte Station (`//MHEARD`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Heard {
    pub last_ms: u64,
    pub port: hamterm_transport::PortId,
    pub frames: u32,
}

/// Höchstzahl gemerkter Stationen; die am längsten nicht gehörte fällt heraus.
pub const HEARD_MAX: usize = 200;

/// Was auf einen Befehl gesendet wird.
enum Reply {
    /// Text, entschärft (keine Zeile beginnt mit „/“).
    Text(String),
    /// Umlaufzeit-Messung oder Echo, unverändert am Zeilenanfang.
    Raw(String),
    /// Nichts senden.
    None,
}

impl Engine {
    /// Empfangener Frame von `call` auf `port` (für `//MHEARD`).
    pub(super) fn heard_frame(&mut self, call: &str, port: hamterm_transport::PortId) {
        let now = self.now_ms();
        let e = self.heard.entry(call.to_string()).or_insert(Heard {
            last_ms: now,
            port,
            frames: 0,
        });
        e.last_ms = now;
        e.port = port;
        e.frames = e.frames.saturating_add(1);
        if self.heard.len() > HEARD_MAX {
            if let Some(oldest) = self
                .heard
                .iter()
                .min_by_key(|(_, h)| h.last_ms)
                .map(|(c, _)| c.clone())
            {
                self.heard.remove(&oldest);
            }
        }
    }

    /// Empfangener Text der Gegenstelle (Textmodus und Chat im hamterm-Modus):
    /// sammelt ganze Zeilen und beantwortet Fernsteuerbefehle darin.
    pub(super) fn remote_feed(&mut self, id: SessionId, text: &str) {
        for piece in text.split_inclusive('\n') {
            let Some(s) = self.sessions.get_mut(&id) else {
                return;
            };
            if s.rc_line.len() < MAX_LINE + 2 {
                s.rc_line.push_str(piece);
            }
            if piece.ends_with('\n') {
                let line = std::mem::take(&mut s.rc_line);
                self.on_remote_line(id, &line);
            }
        }
    }

    /// Ganze empfangene Zeile: Fernsteuerbefehl beantworten, falls einer.
    pub(super) fn on_remote_line(&mut self, id: SessionId, line: &str) {
        if !self.settings.station.remote_commands {
            return;
        }
        let Some(cmd) = parse_remote(line) else {
            return;
        };
        let now = self.now_ms();
        let Some(s) = self.sessions.get_mut(&id) else {
            return;
        };
        if !s.text_mode() {
            return;
        }
        let port = s.port;
        let mycall = s.link.local().to_string();
        let opened = s.opened_ms;
        let incoming = s.incoming;
        s.rc_times.retain(|t| now.saturating_sub(*t) < WINDOW_MS);
        // Rückmeldung einer Umlaufzeit-Messung: nur die zur laufenden Messung
        // passende zählt nicht (Teil der eigenen Messung); jede andere wird
        // sofort und ohne weitere Arbeit verworfen.
        if let RemoteCmd::RoundTripAnswer(tok) = &cmd {
            if !s.rt_probe.as_ref().is_some_and(|(t, _)| t == tok) {
                return;
            }
        }
        let counted = !matches!(cmd, RemoteCmd::RoundTripAnswer(_));
        if counted && s.rc_times.len() >= MAX_PER_MINUTE {
            self.debug(
                port,
                format!(
                    "Fernsteuerbefehl ignoriert (mehr als {MAX_PER_MINUTE} je Minute): {}",
                    line.trim()
                ),
            );
            return;
        }
        if counted {
            s.rc_times.push(now);
        }
        let Some(call) = self.target(id) else {
            return;
        };
        // Mailboxen und Digis: keine Antworten (Schleifen, Befehlsechos).
        let known = self
            .directory
            .as_deref()
            .and_then(|d| d.find(&call).ok().flatten());
        if known
            .as_ref()
            .is_some_and(|k| matches!(k.kind, StationKind::Mailbox | StationKind::Digi))
        {
            return;
        }
        let de = self.settings.ui.lang.starts_with("de");
        let local_now = chrono::Local::now().naive_local();
        let own = self.session_entry(id);
        let mut v = incoming::station_values(&self.settings, own, &mycall, local_now);
        v.call = call.clone();
        v.name = known
            .as_ref()
            .map(|k| k.name.trim().to_string())
            .filter(|n| !n.is_empty())
            .unwrap_or_else(|| call.clone());
        v.qth = known.map(|k| k.qth).unwrap_or_default();
        let render = |t: &TextTemplate, fallback: &str| -> String {
            let text = if t.enabled {
                template::render(&t.text, &v).text
            } else {
                String::new()
            };
            if text.trim().is_empty() {
                fallback.to_string()
            } else {
                text
            }
        };
        let texts = self.settings.texts.clone();
        let mut quit = false;
        let mut probe: Option<String> = None;
        let reply = match &cmd {
            RemoteCmd::Help => {
                let mut list = vec!["//HELP"];
                if texts.info.enabled {
                    list.push("//INFO");
                }
                if texts.news.enabled {
                    list.push("//NEWS");
                }
                list.extend([
                    "//NAME <name>",
                    "//RT",
                    "//UPTIME",
                    "//ACTIVITY",
                    "//MHEARD",
                    "//CSTAT",
                    "//TIME",
                    "//VERSION",
                    "//ECHO <text>",
                    "//RING",
                    "//QUIT",
                ]);
                // Eine Zeile, nicht mit „//“ beginnend (sonst Befehlsschleife).
                Reply::Text(format!(
                    "{} {}: {}",
                    tr(de, "Fernsteuerbefehle von", "Remote commands of"),
                    mycall,
                    list.join("  ")
                ))
            }
            RemoteCmd::Info => Reply::Text(render(
                &texts.info,
                tr(de, "Keine Info vorhanden.", "No info available."),
            )),
            RemoteCmd::News => Reply::Text(render(
                &texts.news,
                tr(de, "Keine Neuigkeiten.", "No news."),
            )),
            RemoteCmd::RoundTrip => {
                // Kennung: Zeit und Sitzung, nur Buchstaben und Ziffern.
                let token = format!("H{:X}{:X}", id.0, now);
                probe = Some(token.clone());
                Reply::Raw(format!("//E //RT {token}"))
            }
            RemoteCmd::RoundTripAnswer(tok) => self.rt_answer(id, tok, &mycall, &call, now, de),
            RemoteCmd::Uptime => Reply::Text(format!(
                "{} {}, {} {}",
                tr(de, "hamterm läuft seit", "hamterm running for"),
                template::uptime_text(),
                tr(de, "diese Verbindung besteht seit", "this connection for"),
                format_duration(now.saturating_sub(opened))
            )),
            RemoteCmd::Activity => Reply::Text(match self.last_input_ms {
                Some(t) => {
                    let ago = format_duration(now.saturating_sub(t));
                    if de {
                        format!("Letzte Eingabe bei {mycall}: vor {ago}")
                    } else {
                        format!("Last input at {mycall}: {ago} ago")
                    }
                }
                None => format!(
                    "{} {mycall} {} ({} {})",
                    tr(de, "Bei", "No input at"),
                    tr(
                        de,
                        "seit dem Programmstart noch keine Eingabe",
                        "since hamterm started"
                    ),
                    tr(de, "läuft seit", "running for"),
                    template::uptime_text()
                ),
            }),
            RemoteCmd::Heard => Reply::Text(self.heard_text(&mycall, now, de)),
            RemoteCmd::Connections => Reply::Text(self.connections_text(id, now, de)),
            RemoteCmd::Time => {
                let l = chrono::Local::now();
                let u = chrono::Utc::now();
                Reply::Text(format!(
                    "{} {mycall}: {} ({} UTC)",
                    tr(de, "Zeit bei", "Time at"),
                    l.format("%Y-%m-%d %H:%M:%S"),
                    u.format("%H:%M:%S")
                ))
            }
            RemoteCmd::Version => Reply::Text(format!("hamterm {}", template::VERSION)),
            RemoteCmd::Echo(t) if t.is_empty() => {
                Reply::Text(tr(de, "Echo: (leer)", "Echo: (empty)").to_string())
            }
            RemoteCmd::Echo(t) => Reply::Raw(echo_text(t, incoming)),
            RemoteCmd::Ring => {
                if self.settings.incoming.accept == AcceptMode::None {
                    Reply::Text(format!(
                        "{mycall} {}",
                        tr(
                            de,
                            "möchte gerade nicht gestört werden.",
                            "does not want to be disturbed right now."
                        )
                    ))
                } else {
                    self.emit(Event::RemoteRing {
                        id,
                        call: call.clone(),
                    });
                    Reply::Text(format!(
                        "{} {mycall} …",
                        tr(de, "Es klingelt bei", "Ringing")
                    ))
                }
            }
            RemoteCmd::Name(n) => Reply::Text(self.remote_name(id, port, &call, n, de)),
            RemoteCmd::Quit => {
                quit = true;
                Reply::Text(render(&texts.bye, "73"))
            }
            RemoteCmd::Unknown(n) => Reply::Text(format!(
                "{} //{n} – //HELP {}",
                tr(de, "Unbekannter Befehl", "Unknown command"),
                tr(de, "zeigt alle Befehle", "lists all commands")
            )),
        };
        let text = match reply {
            Reply::Text(t) => defuse(&t),
            Reply::Raw(t) => format!("{}\n", t.trim_end()),
            Reply::None => return,
        };
        self.emit(Event::RemoteCommand {
            id,
            call: call.clone(),
            command: line.trim().chars().take(60).collect(),
        });
        match self.reply_send(id, &text) {
            Ok(send) => {
                if let Some(token) = probe {
                    let t = self.now_ms();
                    if let Some(s) = self.sessions.get_mut(&id) {
                        s.rt_probe = Some((token, t));
                    }
                }
                self.emit(Event::Greeting {
                    id,
                    text,
                    send,
                    reply: true,
                })
            }
            Err(e) => self.debug(
                port,
                format!("Antwort auf Fernsteuerbefehl nicht gesendet: {e}"),
            ),
        }
        if quit {
            self.debug(port, format!("{call} trennt per Fernsteuerbefehl"));
            if let Err(e) = self.disconnect(id) {
                self.debug(port, format!("Trennen nach //QUIT: {e}"));
            }
        }
    }

    /// `//RT <Kennung>` kam zurück: passt sie zur laufenden Messung, die
    /// Umlaufzeit melden; sonst still verwerfen.
    fn rt_answer(
        &mut self,
        id: SessionId,
        tok: &str,
        mycall: &str,
        call: &str,
        now: u64,
        de: bool,
    ) -> Reply {
        let Some(s) = self.sessions.get_mut(&id) else {
            return Reply::None;
        };
        let start = match &s.rt_probe {
            Some((t, start)) if t == tok => *start,
            _ => return Reply::None,
        };
        s.rt_probe = None;
        Reply::Text(format!(
            "{} {mycall} <-> {call}: {}",
            tr(de, "Umlaufzeit", "Round trip time"),
            seconds(now.saturating_sub(start), de)
        ))
    }

    /// Antwort auf `//MHEARD`: die zuletzt gehörten Stationen, neueste zuerst.
    fn heard_text(&self, mycall: &str, now: u64, de: bool) -> String {
        let mut list: Vec<(&String, &Heard)> = self.heard.iter().collect();
        list.sort_by(|a, b| b.1.last_ms.cmp(&a.1.last_ms).then(a.0.cmp(b.0)));
        if list.is_empty() {
            return format!(
                "{} {mycall}.",
                tr(
                    de,
                    "Noch keine Stationen gehört bei",
                    "No stations heard yet at"
                )
            );
        }
        let mut out = format!(
            "{} {mycall} ({} {}):\n",
            tr(de, "Gehört bei", "Heard at"),
            tr(de, "die letzten", "last"),
            list.len().min(MHEARD_LINES)
        );
        for (call, h) in list.into_iter().take(MHEARD_LINES) {
            let port = self.port_name(h.port);
            let ago = format_duration(now.saturating_sub(h.last_ms));
            let ago = if de {
                format!("vor {ago}")
            } else {
                format!("{ago} ago")
            };
            out.push_str(&format!("{call:<10} {ago:<16} {port}\n"));
        }
        out
    }

    /// Name eines Ports, auch wenn er gerade nicht läuft.
    fn port_name(&self, id: hamterm_transport::PortId) -> String {
        self.ports
            .get(&id)
            .map(|p| p.cfg.name.clone())
            .or_else(|| {
                self.settings
                    .ports
                    .iter()
                    .find(|p| p.id == id)
                    .map(|p| p.name.clone())
            })
            .unwrap_or_default()
    }

    /// Antwort auf `//CSTAT`: stehende Verbindungen des Rufzeichens (jede
    /// SSID), mit dem die Gegenstelle verbunden ist. Andere eigene Rufzeichen
    /// und Sitzungen einer Automatik (Mail) bleiben außen vor.
    fn connections_text(&self, id: SessionId, now: u64, de: bool) -> String {
        let Some(own) = self.sessions.get(&id).map(|s| s.link.local().clone()) else {
            return String::new();
        };
        let list: Vec<_> = self
            .sessions
            .iter()
            .filter(|(_, s)| {
                matches!(
                    s.link.state(),
                    LinkState::Connected | LinkState::TimerRecovery
                ) && !s.automation
                    && s.link.local().call == own.call
            })
            .collect();
        let mut out = format!(
            "{} {own}: {}\n",
            tr(de, "Verbindungen bei", "Connections at"),
            list.len()
        );
        for (sid, s) in list.iter().take(CSTAT_LINES) {
            let call = self.target(**sid).unwrap_or_default();
            // Weg: Digipeater, dann die Knoten bis vor das Ziel.
            let mut way: Vec<String> = s.link.via().iter().map(Callsign::to_string).collect();
            if let Some((_, nodes)) = s.hops.hops().split_last() {
                way.push(s.link.remote().to_string());
                way.extend(nodes.iter().cloned());
            }
            out.push_str(&format!(
                "{call:<10} {}, {} {}",
                self.port_name(s.port),
                tr(de, "seit", "for"),
                format_duration(now.saturating_sub(s.opened_ms))
            ));
            if !way.is_empty() {
                out.push_str(&format!(", {} {}", tr(de, "über", "via"), way.join(" ")));
            }
            out.push('\n');
        }
        if list.len() > CSTAT_LINES {
            out.push_str(&format!(
                "… {} {}\n",
                list.len() - CSTAT_LINES,
                tr(de, "weitere", "more")
            ));
        }
        out
    }

    /// Automatische Antwort senden: im hamterm-Modus als Chat-Block (signiert,
    /// bestätigt über die Block-Sendung), sonst als Text.
    fn reply_send(&mut self, id: SessionId, text: &str) -> Result<u64, String> {
        if self.hm_active(id) {
            self.hm_send_chat(id, text)
        } else {
            self.send_id(id, text)
        }
    }

    /// `//NAME`: Name der Gegenstelle ins Stationsverzeichnis (neuer Eintrag
    /// bei Bedarf, Typ Benutzer).
    fn remote_name(
        &mut self,
        id: SessionId,
        port: hamterm_transport::PortId,
        call: &str,
        name: &str,
        de: bool,
    ) -> String {
        let name: String = name
            .chars()
            .filter(|c| !c.is_control())
            .take(MAX_NAME)
            .collect::<String>()
            .trim()
            .to_string();
        if name.is_empty() {
            return tr(de, "Bitte so: //NAME Vorname", "Usage: //NAME first name").to_string();
        }
        let info = PeerInfo {
            fields: BTreeMap::from([("name".to_string(), name.clone())]),
        };
        let res = match self.directory.as_deref() {
            Some(dir) => dir.merge_peer_info(call, &info),
            None => Err("Keine Kontakte verfügbar".into()),
        };
        match res {
            Ok(m) => {
                self.emit(Event::PeerInfoResult {
                    id,
                    call: call.to_string(),
                    outcome: PeerInfoOutcome::Merged {
                        entry: m.call,
                        created: m.created,
                        changed: m.changed,
                    },
                });
                format!("{} {name}", tr(de, "Danke, gespeichert:", "Thanks, saved:"))
            }
            Err(e) => {
                self.debug(port, format!("//NAME von {call} nicht übernommen: {e}"));
                tr(
                    de,
                    "Name konnte nicht gespeichert werden.",
                    "Name could not be saved.",
                )
                .to_string()
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_commands() {
        assert_eq!(parse_remote("//INFO"), Some(RemoteCmd::Info));
        assert_eq!(parse_remote("  //info\r"), Some(RemoteCmd::Info));
        assert_eq!(parse_remote("//rt\n"), Some(RemoteCmd::RoundTrip));
        assert_eq!(parse_remote("//RTT"), Some(RemoteCmd::RoundTrip));
        assert_eq!(
            parse_remote("//RT H1A2B"),
            Some(RemoteCmd::RoundTripAnswer("H1A2B".into()))
        );
        assert_eq!(parse_remote("//RT kein token!"), None);
        assert_eq!(parse_remote("//UPTIME"), Some(RemoteCmd::Uptime));
        assert_eq!(parse_remote("//act"), Some(RemoteCmd::Activity));
        assert_eq!(parse_remote("//ACTIVITY"), Some(RemoteCmd::Activity));
        assert_eq!(parse_remote("//MHeard"), Some(RemoteCmd::Heard));
        assert_eq!(parse_remote("//mh"), Some(RemoteCmd::Heard));
        assert_eq!(parse_remote("//cs"), Some(RemoteCmd::Connections));
        assert_eq!(parse_remote("//CSTAT"), Some(RemoteCmd::Connections));
        // Befehlsliste eines anderen Programms ist kein Befehl (sonst Antwortflut).
        assert_eq!(
            parse_remote("//HELP  //INFO  //NEWS  //NAME <name>  //RT"),
            None
        );
        assert_eq!(parse_remote("//INFO bitte"), None);
        assert_eq!(
            parse_remote("//Name  Rudi Maier "),
            Some(RemoteCmd::Name("Rudi Maier".into()))
        );
        assert_eq!(parse_remote("//BYE"), Some(RemoteCmd::Quit));
        assert_eq!(parse_remote("//q"), Some(RemoteCmd::Quit));
        assert_eq!(
            parse_remote("//e //RT H1"),
            Some(RemoteCmd::Echo("//RT H1".into()))
        );
        assert_eq!(
            parse_remote("//xyz"),
            Some(RemoteCmd::Unknown("XYZ".into()))
        );
        // Kein Befehl.
        assert_eq!(parse_remote("//COMP 1"), None);
        assert_eq!(parse_remote("// INFO"), None);
        assert_eq!(parse_remote("//"), None);
        assert_eq!(parse_remote("text //INFO"), None);
        assert_eq!(parse_remote("http://x"), None);
        assert_eq!(parse_remote("//a/b"), None);
        assert_eq!(parse_remote(&format!("//ECHO {}", "x".repeat(300))), None);
    }

    #[test]
    fn echo_returns_text_unchanged_except_link_switches() {
        for t in [
            "//mh",
            "//RT H12AB",
            "//e //mh",
            "//QUIT",
            "hallo",
            "/x",
            "#5 bitte",
        ] {
            assert_eq!(echo_text(t, true), t);
        }
        // Selbst angerufen: nur „//“-Zeilen unverändert.
        assert_eq!(echo_text("//mh", false), "//mh");
        for t in ["hallo", "KILL 123", "/x", "//COMP 1"] {
            assert_eq!(echo_text(t, false), format!("> {t}"));
        }
        // Schaltet Kompression, Dateiübertragung oder hamterm-Modus: nicht am Zeilenanfang.
        for t in [
            "//COMP 1",
            "//comp off",
            "#BIN#100#|1#x.bin",
            "#abort#",
            "[hamterm-9.9.9-H]",
        ] {
            assert_eq!(echo_text(t, true), format!("> {t}"));
        }
    }

    #[test]
    fn replies_never_start_with_a_command() {
        assert_eq!(defuse("a\n//HELP x\n  /x\nb"), "a\n> //HELP x\n>   /x\nb\n");
        assert_eq!(defuse("ok\r\n"), "ok\n");
        assert_eq!(seconds(1840, true), "1,8 s");
        assert_eq!(seconds(1840, false), "1.8 s");
    }

    #[test]
    fn durations() {
        assert_eq!(format_duration(45_000), "45 s");
        assert_eq!(format_duration(750_000), "12 min 30 s");
        assert_eq!(format_duration(7_500_000), "2 h 05 min");
        assert_eq!(format_duration(273_900_000), "3 d 4 h 05 min");
    }
}
