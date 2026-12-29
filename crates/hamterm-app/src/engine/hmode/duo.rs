//! Testhilfe: zwei Engines ohne Netz. A (OE2WAO) ruft B (OE5DXL); die
//! gesendeten Frames landen je Engine in einem Kanal und werden von
//! `pump` von Hand an die andere Engine weitergereicht. Die Zeit läuft nur
//! mit `run_for` (Tests mit `start_paused = true`).

// Nicht jeder Test nutzt jede Hilfe (auch für die Dateikanäle gedacht).
#![allow(dead_code)]

use hamterm_ax25::{Frame, LinkParams};
use hamterm_transport::PortId;
use tokio::sync::{broadcast, mpsc};

use super::HamtermInfo;
use crate::engine::state::{Engine, Port};
use crate::engine::{CommandReply, Event, SessionId};
use crate::settings::{PortKind, PortSettings, Settings};

pub(crate) const P1: PortId = PortId(1);

/// Absender eines Frames.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Side {
    A,
    B,
}

pub(crate) struct Duo {
    pub a: Engine,
    pub b: Engine,
    pub ev_a: broadcast::Receiver<Event>,
    pub ev_b: broadcast::Receiver<Event>,
    wire_a: mpsc::Receiver<Vec<u8>>,
    wire_b: mpsc::Receiver<Vec<u8>>,
    /// Sitzung bei A (rufend) bzw. B (angerufen).
    pub sa: SessionId,
    pub sb: SessionId,
    /// Alle weitergereichten Frames in Reihenfolge (Absender, Frame nach
    /// einer Änderung durch `pump_with`).
    pub log: Vec<(Side, Frame)>,
    /// Download-Ordner `dl-a`, `dl-b` (Temp).
    pub dir: tempfile::TempDir,
}

/// Engine mit einem Port ohne Socket; gesendete Frames landen im Kanal.
pub(crate) fn engine_for(
    call: &str,
    dl: &std::path::Path,
    f: impl FnOnce(&mut Settings),
) -> (Engine, broadcast::Receiver<Event>, mpsc::Receiver<Vec<u8>>) {
    engine_with_link(call, dl, f, LinkParams::default())
}

/// Wie `engine_for`, mit eigenen Link-Parametern des Ports.
pub(crate) fn engine_with_link(
    call: &str,
    dl: &std::path::Path,
    f: impl FnOnce(&mut Settings),
    link: LinkParams,
) -> (Engine, broadcast::Receiver<Event>, mpsc::Receiver<Vec<u8>>) {
    let mut s = Settings::default();
    s.set_single_call_on(call, 0, P1);
    s.transfer.download_dir = dl.to_string_lossy().into_owned();
    f(&mut s);
    let (tx, events) = broadcast::channel(8192);
    let mut e = Engine::new(s, tx, None, None);
    let (wtx, wire) = mpsc::channel(4096);
    e.ports.insert(
        P1,
        Port {
            cfg: PortSettings {
                id: P1,
                name: "SIM".into(),
                enabled: true,
                kind: PortKind::Axudp {
                    remote_host: "127.0.0.1".into(),
                    remote_port: 1,
                    local_port: 1,
                    keepalive: true,
                },
                link,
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
    (e, events, wire)
}

/// Verbundenes Paar mit Standard-Einstellungen (Absprache gelaufen).
pub(crate) fn duo() -> Duo {
    duo_with(|_| {}, |_| {})
}

/// Wie `duo`, Einstellungen von A und B vorher anpassbar.
pub(crate) fn duo_with(fa: impl FnOnce(&mut Settings), fb: impl FnOnce(&mut Settings)) -> Duo {
    duo_filtered(fa, fb, |_, _| true)
}

/// Wie `duo_with`; `f` sieht beim Verbindungsaufbau jeden Frame (siehe `pump_with`).
pub(crate) fn duo_filtered(
    fa: impl FnOnce(&mut Settings),
    fb: impl FnOnce(&mut Settings),
    f: impl FnMut(Side, &mut Frame) -> bool,
) -> Duo {
    duo_link(fa, fb, f, LinkParams::default())
}

/// Wie `duo_filtered`, beide Ports mit den Link-Parametern `link`.
pub(crate) fn duo_link(
    fa: impl FnOnce(&mut Settings),
    fb: impl FnOnce(&mut Settings),
    f: impl FnMut(Side, &mut Frame) -> bool,
    link: LinkParams,
) -> Duo {
    duo_prep(fa, fb, f, link, |_| {})
}

/// Wie `duo_link`; `prep_a` richtet Engine A vor dem Verbindungsaufbau ein
/// (z. B. ein Stationsverzeichnis).
pub(crate) fn duo_prep(
    fa: impl FnOnce(&mut Settings),
    fb: impl FnOnce(&mut Settings),
    f: impl FnMut(Side, &mut Frame) -> bool,
    link: LinkParams,
    prep_a: impl FnOnce(&mut Engine),
) -> Duo {
    duo_prep2(fa, fb, f, link, prep_a, |_| {})
}

/// Verbundenes Paar; A unterstützt höchstens Modus-Version `a_max`, B
/// höchstens `b_max` (z. B. `duo_with_versions(2, 1)`: B wie eine 5a-Station).
pub(crate) fn duo_with_versions(a_max: u8, b_max: u8) -> Duo {
    duo_prep2(
        |_| {},
        |_| {},
        |_, _| true,
        LinkParams::default(),
        move |e| e.mode_version = a_max,
        move |e| e.mode_version = b_max,
    )
}

/// Wie `duo_prep`, dazu `prep_b` für Engine B.
pub(crate) fn duo_prep2(
    fa: impl FnOnce(&mut Settings),
    fb: impl FnOnce(&mut Settings),
    f: impl FnMut(Side, &mut Frame) -> bool,
    link: LinkParams,
    prep_a: impl FnOnce(&mut Engine),
    prep_b: impl FnOnce(&mut Engine),
) -> Duo {
    duo_connect(fa, fb, f, link, prep_a, prep_b, |a| {
        a.connect(P1, 1, "OE5DXL", &[])
    })
}

/// Paar, bei dem A wie zu einem Winlink-Gateway verbindet
/// (`connect_gateway`); B ist eine gewöhnliche hamterm-Station.
pub(crate) fn duo_gateway() -> Duo {
    duo_connect(
        |_| {},
        |_| {},
        |_, _| true,
        LinkParams::default(),
        |_| {},
        |_| {},
        |a| a.connect_gateway(P1, 1, "OE5DXL", &[], None),
    )
}

/// Wie `duo_prep2`; `connect` baut die Verbindung bei A auf.
fn duo_connect(
    fa: impl FnOnce(&mut Settings),
    fb: impl FnOnce(&mut Settings),
    f: impl FnMut(Side, &mut Frame) -> bool,
    link: LinkParams,
    prep_a: impl FnOnce(&mut Engine),
    prep_b: impl FnOnce(&mut Engine),
    connect: impl FnOnce(&mut Engine) -> Result<CommandReply, String>,
) -> Duo {
    let dir = tempfile::tempdir().unwrap();
    let (mut a, ev_a, wire_a) =
        engine_with_link("OE2WAO", &dir.path().join("dl-a"), fa, link.clone());
    prep_a(&mut a);
    let (mut b, ev_b, wire_b) = engine_with_link("OE5DXL", &dir.path().join("dl-b"), fb, link);
    prep_b(&mut b);
    let mut d = Duo {
        a,
        b,
        ev_a,
        ev_b,
        wire_a,
        wire_b,
        sa: SessionId(0),
        sb: SessionId(0),
        log: Vec::new(),
        dir,
    };
    d.sa = match connect(&mut d.a) {
        Ok(CommandReply::Session(id)) => id,
        r => panic!("{r:?}"),
    };
    d.pump_with(f);
    d.sb = *d.b.sessions.keys().next().expect("Sitzung bei B");
    d
}

impl Duo {
    pub fn eng(&mut self, side: Side) -> &mut Engine {
        match side {
            Side::A => &mut self.a,
            Side::B => &mut self.b,
        }
    }

    pub fn sid(&self, side: Side) -> SessionId {
        match side {
            Side::A => self.sa,
            Side::B => self.sb,
        }
    }

    /// Reicht Frames hin und her, bis keine Seite mehr sendet.
    pub fn pump(&mut self) {
        self.pump_with(|_, _| true);
    }

    /// Wie `pump`; `f` darf jeden Frame ändern, `false` verwirft ihn.
    pub fn pump_with(&mut self, mut f: impl FnMut(Side, &mut Frame) -> bool) {
        for _ in 0..100_000 {
            let (side, raw) = if let Ok(r) = self.wire_a.try_recv() {
                (Side::A, r)
            } else if let Ok(r) = self.wire_b.try_recv() {
                (Side::B, r)
            } else {
                return;
            };
            let mut frame = Frame::decode(&raw).expect("Frame");
            let keep = f(side, &mut frame);
            self.log.push((side, frame.clone()));
            if !keep {
                continue;
            }
            let to = match side {
                Side::A => &mut self.b,
                Side::B => &mut self.a,
            };
            to.on_frame(P1, frame.encode());
        }
        panic!("Frames hören nicht auf");
    }

    /// Lässt `ms` vergehen: Fristen beider Engines der Reihe nach, nach
    /// jedem Schritt `tick` und `pump`.
    pub async fn run_for(&mut self, ms: u64) {
        self.run_with(ms, true).await;
    }

    /// Wie `run_for`, aber jeder Frame geht unterwegs verloren.
    pub async fn run_dropping(&mut self, ms: u64) {
        self.run_with(ms, false).await;
    }

    async fn run_with(&mut self, ms: u64, keep: bool) {
        // Zuvor von Befehlen erzeugte Frames zuerst zustellen: sonst springt die Uhr
        // zur nächsten Frist (T1), bevor sie ankommen.
        self.pump_with(|_, _| keep);
        let end = self.a.now_ms() + ms;
        loop {
            let now = self.a.now_ms();
            let next = [self.a.next_deadline(), self.b.next_deadline(), Some(end)]
                .into_iter()
                .flatten()
                .map(|d| d.max(now))
                .min()
                .unwrap_or(end)
                .min(end);
            tokio::time::advance(std::time::Duration::from_millis(next - now)).await;
            self.a.tick();
            self.b.tick();
            self.pump_with(|_, _| keep);
            if next >= end {
                return;
            }
        }
    }

    /// Ereignisse einer Seite seit dem letzten Aufruf.
    pub fn events(&mut self, side: Side) -> Vec<Event> {
        let rx = match side {
            Side::A => &mut self.ev_a,
            Side::B => &mut self.ev_b,
        };
        let mut v = Vec::new();
        while let Ok(e) = rx.try_recv() {
            v.push(e);
        }
        v
    }

    /// Info-Felder der I-Frames einer Seite im Protokoll ab Eintrag `from`.
    pub fn iframes_from(&self, side: Side, from: usize) -> Vec<Vec<u8>> {
        self.log[from..]
            .iter()
            .filter(|(s, f)| *s == side && matches!(f.control, hamterm_ax25::Control::I { .. }))
            .map(|(_, f)| f.info.clone())
            .collect()
    }
}

// --- Version 3: Stationsschlüssel und Vertrauensspeicher je Seite ---

/// Tresor der Engine mit nur dem Stationsschlüssel (wie `VaultCredentials`).
pub(crate) struct KeyCreds(pub Option<zeroize::Zeroizing<String>>);

impl crate::engine::Credentials for KeyCreds {
    fn secret(
        &self,
        _call: &str,
        kind: crate::vault::SecretKind,
    ) -> Result<Option<zeroize::Zeroizing<String>>, String> {
        Ok(match kind {
            crate::vault::SecretKind::StationKey => self.0.clone(),
            _ => None,
        })
    }
    fn open_sealed(&self, sealed: &[u8]) -> Result<zeroize::Zeroizing<Vec<u8>>, String> {
        // Testsiegel: Vorsatz `TEST_SEAL` vor dem Klartext.
        sealed
            .strip_prefix(TEST_SEAL)
            .map(|p| zeroize::Zeroizing::new(p.to_vec()))
            .ok_or_else(|| "nicht lesbar".to_string())
    }
}

/// Vorsatz des Testsiegels (statt des lokalen Tresors).
pub(crate) const TEST_SEAL: &[u8] = b"TESTSEAL";

/// Vertrauensspeicher, der eine Verbindung überdauert (mehrere Duos).
#[derive(Clone)]
pub(crate) struct SharedStore(pub std::sync::Arc<std::sync::Mutex<crate::store::Store>>);

impl SharedStore {
    pub fn new() -> SharedStore {
        SharedStore(std::sync::Arc::new(std::sync::Mutex::new(
            crate::store::Store::open_memory().unwrap(),
        )))
    }
    pub fn with<T>(&self, f: impl FnOnce(&crate::store::Store) -> T) -> T {
        f(&self.0.lock().unwrap())
    }
}

impl crate::incoming::Directory for SharedStore {
    fn find(&self, call: &str) -> Result<Option<crate::incoming::KnownStation>, String> {
        self.with(|s| crate::incoming::Directory::find(s, call))
    }
    fn last_connection_ms(&self, call: &str) -> Result<Option<i64>, String> {
        self.with(|s| s.contact_stats(call).map(|c| c.last_ms))
    }
    fn key_seen(
        &self,
        call: &str,
        pk: &[u8; 32],
        now_ms: i64,
        kc: Option<&crate::hmode::sec::KeyChange>,
    ) -> Result<crate::store::Trust, String> {
        self.with(|s| s.key_seen(call, pk, now_ms, kc))
    }
    fn h_seen_mark(&self, call: &str) -> Result<(), String> {
        self.with(|s| s.h_seen_mark(call))
    }
    fn peer_known(&self, call: &str) -> Result<bool, String> {
        self.with(|s| s.peer_known(call))
    }
    fn key_status(
        &self,
        call: &str,
        pk: &[u8; 32],
    ) -> Result<Option<crate::store::TrustStatus>, String> {
        self.with(|s| crate::incoming::Directory::key_status(s, call, pk))
    }
    fn group_key_sealed(&self, id: &[u8; 4]) -> Result<Option<(String, Vec<u8>)>, String> {
        self.with(|s| s.group_key_sealed(id))
    }
}

impl SharedStore {
    /// Gruppenschlüssel mit Testsiegel speichern (wie mit dem Tresor).
    pub fn add_group(&self, name: &str, key: &[u8; 32]) -> [u8; 4] {
        let id = crate::hmode::sec::group_id(key);
        let mut sealed = TEST_SEAL.to_vec();
        sealed.extend_from_slice(key);
        let row = crate::store::groupkeys::SealedRow {
            id,
            name: name.into(),
            sealed,
        };
        self.with(|s| s.group_key_apply(&[row], 0)).unwrap();
        id
    }
}

/// Station für Version 3: Schlüssel (mit Nachweis) und Vertrauensspeicher.
pub(crate) struct Sta {
    pub key: crate::hmode::sec::StationKey,
    pub kc: Option<crate::hmode::sec::KeyChange>,
    pub store: SharedStore,
}

impl Sta {
    pub fn new() -> Sta {
        Sta {
            key: crate::hmode::sec::StationKey::generate(),
            kc: None,
            store: SharedStore::new(),
        }
    }

    pub fn public(&self) -> [u8; 32] {
        self.key.public()
    }

    /// Richtet Engine `e` mit diesem Schlüssel und Speicher ein.
    pub fn apply(&self, e: &mut Engine) {
        let now = crate::monitor::wall_ms() as i64;
        let secret = crate::keys::secret_for_test(&self.key, now, self.kc.as_ref());
        e.credentials = Some(Box::new(KeyCreds(Some(secret))));
        e.directory = Some(Box::new(self.store.clone()));
    }
}

/// Verbundenes Paar mit Stationsschlüsseln (Version 3), Filter `f` beim Aufbau.
pub(crate) fn duo_v3_filtered(a: &Sta, b: &Sta, f: impl FnMut(Side, &mut Frame) -> bool) -> Duo {
    duo_prep2(
        |_| {},
        |_| {},
        f,
        LinkParams::default(),
        |e| a.apply(e),
        |e| b.apply(e),
    )
}

/// Verbundenes Paar mit Stationsschlüsseln (Version 3).
pub(crate) fn duo_v3(a: &Sta, b: &Sta) -> Duo {
    duo_v3_filtered(a, b, |_, _| true)
}

/// `HamtermNote`-Ereignisse.
pub(crate) fn notes_of(ev: &[Event]) -> Vec<crate::engine::HamtermNote> {
    ev.iter()
        .filter_map(|e| match e {
            Event::HamtermNote { note, .. } => Some(note.clone()),
            _ => None,
        })
        .collect()
}

/// Empfangener Terminaltext mit Markierung „nicht bestätigt“.
pub(crate) fn chat_of(ev: &[Event]) -> Vec<(String, bool)> {
    ev.iter()
        .filter_map(|e| match e {
            Event::SessionData {
                text, unverified, ..
            } => Some((text.clone(), *unverified)),
            _ => None,
        })
        .collect()
}

/// `Hamterm`-Ereignisse.
pub(crate) fn hamterm_infos(ev: &[Event]) -> Vec<HamtermInfo> {
    ev.iter()
        .filter_map(|e| match e {
            Event::Hamterm { info, .. } => Some(info.clone()),
            _ => None,
        })
        .collect()
}

/// Empfangener Terminaltext.
pub(crate) fn text_of(ev: &[Event]) -> String {
    ev.iter()
        .filter_map(|e| match e {
            Event::SessionData { text, .. } => Some(text.as_str()),
            _ => None,
        })
        .collect()
}

/// Ein Monitor-Debug-Eintrag enthält `needle`.
pub(crate) fn has_debug(ev: &[Event], needle: &str) -> bool {
    ev.iter()
        .any(|e| matches!(e, Event::Monitor(m) if m.text.contains(needle)))
}
