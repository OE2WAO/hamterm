//! Entscheidung über eingehende Verbindungswünsche: annehmen oder abweisen,
//! und welcher Begrüßungstext (CTEXT) gesendet wird.

use chrono::NaiveDateTime;

use crate::hmode::sec::KeyChange;
use crate::login::LoginMethod;
use crate::peer::PeerInfo;
use crate::settings::{AcceptMode, CallSettings, Settings, TextTemplate};
use crate::store::{MergeOutcome, StationKind, Store, Trust};
use crate::template::{self, Values};

/// Bekannte Station aus dem Verzeichnis (was die Vorlagen und der
/// hamterm-Modus brauchen).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KnownStation {
    pub name: String,
    pub qth: String,
    pub kind: StationKind,
}

/// Anmeldedaten einer Station für die Anmelde-Automatik.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LoginSetup {
    pub call: String,
    pub method: LoginMethod,
    pub user: String,
}

/// Zugriff auf das Stationsverzeichnis; `Err` = Datenbank nicht nutzbar.
pub trait Directory: Send {
    fn find(&self, call: &str) -> Result<Option<KnownStation>, String>;
    fn last_connection_ms(&self, call: &str) -> Result<Option<i64>, String>;
    /// Übernimmt empfangene Stationsdaten ins Verzeichnis.
    fn merge_peer_info(&self, _call: &str, _info: &PeerInfo) -> Result<MergeOutcome, String> {
        Err("Kontakte nicht verfügbar".into())
    }
    /// Anmeldedaten für genau dieses Rufzeichen (mit SSID) als eigenes
    /// Grundrufzeichen `own_call`, nur wenn die Automatik dafür eingerichtet
    /// ist. Kein Rückgriff auf die Daten eines anderen eigenen Rufzeichens.
    fn login_setup(&self, _call: &str, _own_call: &str) -> Result<Option<LoginSetup>, String> {
        Ok(None)
    }
    /// Genau dieses Rufzeichen (mit SSID) ist als Digi eingetragen. Nur
    /// dann gilt eine von dort gemeldete Weiterverbindung für die
    /// Anmelde-Automatik.
    fn is_digi(&self, _call: &str) -> Result<bool, String> {
        Ok(false)
    }
    /// Vertrauensspeicher (hamterm-Modus Version 3, Protokoll 9.9): die
    /// Gegenstelle hat sich nach erfolgreichem Handshake unter dem
    /// gemeldeten Rufzeichen `call` mit `pk` ausgewiesen.
    fn key_seen(
        &self,
        _call: &str,
        _pk: &[u8; 32],
        _now_ms: i64,
        _keychange: Option<&KeyChange>,
    ) -> Result<Trust, String> {
        Err("Vertrauensspeicher nicht verfügbar".into())
    }
    /// Kennzeile mit `H` vom gesehenen Rufzeichen `call` empfangen.
    fn h_seen_mark(&self, _call: &str) -> Result<(), String> {
        Err("Vertrauensspeicher nicht verfügbar".into())
    }
    /// Kennt hamterm das gesehene Rufzeichen schon als Version-3-Gegenstelle
    /// (Grundlage des Hinweises „Gegenstelle ohne Signatur“)?
    fn peer_known(&self, _call: &str) -> Result<bool, String> {
        Err("Vertrauensspeicher nicht verfügbar".into())
    }
    /// Aktueller Status des Schlüssels `pk` zum erklärten Rufzeichen `call`
    /// (`None`: nicht gespeichert).
    fn key_status(
        &self,
        _call: &str,
        _pk: &[u8; 32],
    ) -> Result<Option<crate::store::TrustStatus>, String> {
        Err("Vertrauensspeicher nicht verfügbar".into())
    }
    /// Gruppenschlüssel zur Kennung `id`: Name und versiegelter Inhalt
    /// (öffnen mit `Credentials::open_sealed`); `None` = unbekannt.
    fn group_key_sealed(&self, _id: &[u8; 4]) -> Result<Option<(String, Vec<u8>)>, String> {
        Err("Kontakte nicht verfügbar".into())
    }
}

impl Directory for Store {
    fn find(&self, call: &str) -> Result<Option<KnownStation>, String> {
        Ok(self.find_station(call)?.map(|s| KnownStation {
            name: s.name,
            qth: s.qth,
            kind: s.kind,
        }))
    }

    fn last_connection_ms(&self, call: &str) -> Result<Option<i64>, String> {
        Ok(self.contact_stats(call)?.last_ms)
    }

    fn merge_peer_info(&self, call: &str, info: &PeerInfo) -> Result<MergeOutcome, String> {
        Store::merge_peer_info(self, call, info)
    }

    fn login_setup(&self, call: &str, own_call: &str) -> Result<Option<LoginSetup>, String> {
        // Genauer Treffer: ein Eintrag gilt nie für andere SSIDs.
        let Some(s) = self.station(call)? else {
            return Ok(None);
        };
        if !matches!(s.kind, StationKind::Mailbox | StationKind::Digi) {
            return Ok(None);
        }
        let Some(l) = self.station_login(&s.call, own_call)? else {
            return Ok(None);
        };
        let eligible = l.login_method != LoginMethod::None && l.login_auto;
        Ok(eligible.then_some(LoginSetup {
            call: s.call,
            method: l.login_method,
            user: l.login_user,
        }))
    }

    fn is_digi(&self, call: &str) -> Result<bool, String> {
        // Genauer Treffer wie bei `login_setup`.
        Ok(self
            .station(call)?
            .is_some_and(|s| s.kind == StationKind::Digi))
    }

    fn key_seen(
        &self,
        call: &str,
        pk: &[u8; 32],
        now_ms: i64,
        keychange: Option<&KeyChange>,
    ) -> Result<Trust, String> {
        Store::key_seen(self, call, pk, now_ms, keychange)
    }

    fn h_seen_mark(&self, call: &str) -> Result<(), String> {
        Store::h_seen_mark(self, call)
    }

    fn peer_known(&self, call: &str) -> Result<bool, String> {
        Store::peer_known(self, call)
    }

    fn key_status(
        &self,
        call: &str,
        pk: &[u8; 32],
    ) -> Result<Option<crate::store::TrustStatus>, String> {
        Ok(self
            .key_lookup(call)?
            .into_iter()
            .find(|k| &k.pubkey == pk)
            .map(|k| k.status))
    }

    fn group_key_sealed(&self, id: &[u8; 4]) -> Result<Option<(String, Vec<u8>)>, String> {
        Store::group_key_sealed(self, id)
    }
}

/// Ersatz, wenn die Datenbank nicht geöffnet werden konnte.
pub struct Unavailable;

impl Directory for Unavailable {
    fn find(&self, _call: &str) -> Result<Option<KnownStation>, String> {
        Err("Datenbank nicht verfügbar".into())
    }

    fn last_connection_ms(&self, _call: &str) -> Result<Option<i64>, String> {
        Err("Datenbank nicht verfügbar".into())
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Decision {
    Accept { greeting: Option<String> },
    Reject,
}

/// Werte der eigenen Station, Datum, Zeit und Version (auch für die Vorschau).
/// `own` sind die Angaben des Rufzeichens der Sitzung (eingehend: des
/// angerufenen); ohne sie bleiben die `%my…%`-Werte außer `mycall` leer.
pub fn station_values(
    s: &Settings,
    own: Option<&CallSettings>,
    mycall: &str,
    now: NaiveDateTime,
) -> Values {
    let style = template::date_style(s.ui.date_format, &s.ui.lang);
    let me = own.cloned().unwrap_or_default();
    Values {
        mycall: mycall.to_string(),
        myname: me.name,
        myqth: me.qth,
        mylocator: me.locator,
        myemail: me.email,
        mywebsite: me.website,
        mynote: me.note,
        date: template::format_date(now, style),
        time: template::format_time(now, style),
        version: template::VERSION.to_string(),
        uptime: template::uptime_text(),
        ..Values::default()
    }
}

/// Fähigkeit „hamterm-Modus“ (Mehrkanal-Blockprotokoll) in der Kennzeile.
pub const CAP_MODE: char = 'H';

/// hamterm-Kennzeile im Stil der Mailbox-SID (Spec 7.7). Nach der Version folgen,
/// durch Bindestrich getrennt, Buchstaben für Fähigkeiten; mit `hamterm_mode`
/// die Fähigkeit `H`.
pub fn sid_line(hamterm_mode: bool) -> String {
    if hamterm_mode {
        format!("[hamterm-{}-{CAP_MODE}]", template::VERSION)
    } else {
        format!("[hamterm-{}]", template::VERSION)
    }
}

/// Erstes Paket einer angenommenen eingehenden Verbindung: die Kennzeile
/// (Pflicht, unabhängig von `send_sid`), darunter die Begrüßung, falls vorhanden.
pub fn first_text(greeting: Option<&str>, hamterm_mode: bool) -> String {
    let mut out = sid_line(hamterm_mode);
    out.push('\n');
    out.push_str(greeting.unwrap_or(""));
    out
}

/// Begrüßungstext mit Zeilenende wie bei eigener Eingabe: abschließende
/// CR/LF entfernt, genau ein LF angehängt. Leer/deaktiviert: keine Begrüßung.
fn greeting(t: &TextTemplate, v: &Values) -> Option<String> {
    if !t.enabled {
        return None;
    }
    let text = template::render(&t.text, v).text;
    if text.trim().is_empty() {
        return None;
    }
    let mut out = text.trim_end_matches(['\r', '\n']).to_string();
    out.push('\n');
    Some(out)
}

/// Wie `decide`, liefert aber zusätzlich einen Hinweis, wenn die Datenbank
/// nicht nutzbar war (für die Debug-Anzeige).
pub fn decide_noted(
    s: &Settings,
    dir: &dyn Directory,
    local: &str,
    remote: &str,
    now: NaiveDateTime,
) -> (Decision, Option<String>) {
    if s.incoming.accept == AcceptMode::None {
        return (Decision::Reject, None);
    }
    let found = dir.find(remote);
    let mut note = found
        .as_ref()
        .err()
        .map(|e| format!("Kontakte nicht nutzbar (Datenbank): {e}"));
    let known = matches!(found, Ok(Some(_)));
    if s.incoming.accept == AcceptMode::Known && !known {
        return (Decision::Reject, note);
    }
    let lang = s.ui.lang.as_str();
    let style = template::date_style(s.ui.date_format, lang);
    let mut v = station_values(s, s.call_entry(local), local, now);
    v.call = remote.to_string();
    let tpl = match found {
        Ok(Some(k)) => {
            v.name = if k.name.trim().is_empty() {
                remote.to_string()
            } else {
                k.name
            };
            v.qth = k.qth;
            match dir.last_connection_ms(remote) {
                Ok(last) => v.last_conn = template::format_last_conn(last, style, lang),
                Err(e) => {
                    note = Some(format!("Letzte Verbindung nicht lesbar (Datenbank): {e}"));
                }
            }
            &s.texts.ctext_known
        }
        _ => &s.texts.ctext_unknown,
    };
    let greeting = greeting(tpl, &v);
    (Decision::Accept { greeting }, note)
}

/// Entscheidet über einen Verbindungswunsch von `remote` an `local`.
pub fn decide(
    s: &Settings,
    dir: &dyn Directory,
    local: &str,
    remote: &str,
    now: NaiveDateTime,
) -> Decision {
    decide_noted(s, dir, local, remote, now).0
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::{EndReason, NewLogEntry, Station, StationKind};
    use chrono::NaiveDate;
    use std::collections::HashMap;

    struct Fake {
        stations: HashMap<String, KnownStation>,
        last: Option<i64>,
        down: bool,
        last_down: bool,
    }

    impl Fake {
        fn new() -> Fake {
            let mut stations = HashMap::new();
            stations.insert(
                "OE5DXL".to_string(),
                KnownStation {
                    name: "Rudi".into(),
                    qth: "Linz".into(),
                    kind: StationKind::User,
                },
            );
            Fake {
                stations,
                last: None,
                down: false,
                last_down: false,
            }
        }
    }

    impl Directory for Fake {
        fn find(&self, call: &str) -> Result<Option<KnownStation>, String> {
            if self.down {
                return Err("down".into());
            }
            let base = call.split('-').next().unwrap();
            Ok(self.stations.get(base).cloned())
        }
        fn last_connection_ms(&self, _call: &str) -> Result<Option<i64>, String> {
            if self.down || self.last_down {
                return Err("down".into());
            }
            Ok(self.last)
        }
    }

    fn now() -> NaiveDateTime {
        NaiveDate::from_ymd_opt(2026, 11, 22)
            .unwrap()
            .and_hms_opt(10, 30, 0)
            .unwrap()
    }

    fn settings(mode: AcceptMode) -> Settings {
        let mut s = Settings::default();
        s.ui.lang = "de".into();
        s.incoming.accept = mode;
        s
    }

    fn greet(d: Decision) -> String {
        match d {
            Decision::Accept { greeting } => greeting.expect("Begrüßung"),
            Decision::Reject => panic!("abgewiesen"),
        }
    }

    #[test]
    fn none_rejects_everyone() {
        let s = settings(AcceptMode::None);
        let d = Fake::new();
        assert_eq!(
            decide(&s, &d, "OE2WAO-1", "OE5DXL", now()),
            Decision::Reject
        );
        assert_eq!(
            decide(&s, &d, "OE2WAO-1", "DL1ABC", now()),
            Decision::Reject
        );
    }

    #[test]
    fn all_accepts_unknown_with_unknown_text() {
        let s = settings(AcceptMode::All);
        let g = greet(decide(&s, &Fake::new(), "OE2WAO-1", "DL1ABC", now()));
        assert!(
            g.starts_with("Hello DL1ABC, welcome to OE2WAO-1 (hamterm "),
            "{g}"
        );
        assert!(!g.contains('%'));
    }

    #[test]
    fn known_accepts_known_with_name_and_last_conn() {
        let s = settings(AcceptMode::Known);
        let mut d = Fake::new();
        let g = greet(decide(&s, &d, "OE2WAO", "OE5DXL", now()));
        assert!(
            g.starts_with("Hello Rudi, welcome to OE2WAO (hamterm "),
            "{g}"
        );
        assert!(g.contains("Last connection: erste Verbindung"), "{g}");
        d.last = Some(1_700_000_000_000);
        let g = greet(decide(&s, &d, "OE2WAO", "OE5DXL", now()));
        let expect = template::format_last_conn(d.last, template::DateStyle::De, "de");
        assert!(g.contains(&format!("Last connection: {expect}")), "{g}");
        assert!(!g.contains("erste"), "{g}");
    }

    #[test]
    fn known_rejects_unknown() {
        let s = settings(AcceptMode::Known);
        assert_eq!(
            decide(&s, &Fake::new(), "OE2WAO", "DL1ABC", now()),
            Decision::Reject
        );
    }

    #[test]
    fn ssid_rule() {
        let s = settings(AcceptMode::Known);
        let g = greet(decide(&s, &Fake::new(), "OE2WAO", "OE5DXL-7", now()));
        assert!(g.starts_with("Hello Rudi,"), "{g}");
    }

    #[test]
    fn db_down_all_accepts_unknown_text() {
        let s = settings(AcceptMode::All);
        let mut d = Fake::new();
        d.down = true;
        let g = greet(decide(&s, &d, "OE2WAO", "OE5DXL", now()));
        assert!(g.starts_with("Hello OE5DXL, welcome to OE2WAO"), "{g}");
        let g = greet(decide(&s, &Unavailable, "OE2WAO", "OE5DXL", now()));
        assert!(g.starts_with("Hello OE5DXL,"), "{g}");
    }

    #[test]
    fn db_down_known_rejects() {
        let s = settings(AcceptMode::Known);
        let mut d = Fake::new();
        d.down = true;
        assert_eq!(decide(&s, &d, "OE2WAO", "OE5DXL", now()), Decision::Reject);
        assert_eq!(
            decide(&s, &Unavailable, "OE2WAO", "OE5DXL", now()),
            Decision::Reject
        );
    }

    #[test]
    fn disabled_or_blank_text_gives_no_greeting() {
        let mut s = settings(AcceptMode::All);
        s.texts.ctext_unknown.enabled = false;
        assert_eq!(
            decide(&s, &Fake::new(), "OE2WAO", "DL1ABC", now()),
            Decision::Accept { greeting: None }
        );
        s.texts.ctext_unknown.enabled = true;
        s.texts.ctext_unknown.text = " \n\t".into();
        assert_eq!(
            decide(&s, &Fake::new(), "OE2WAO", "DL1ABC", now()),
            Decision::Accept { greeting: None }
        );
    }

    #[test]
    fn station_values_fill_own_fields() {
        let mut s = settings(AcceptMode::All);
        s.set_single_call("OE2WAO", 0);
        s.calls[0].name = "Mike".into();
        s.calls[0].note = "Hi".into();
        let v = station_values(&s, s.call_entry("OE2WAO-3"), "OE2WAO-3", now());
        assert_eq!(v.mycall, "OE2WAO-3");
        assert_eq!(v.myname, "Mike");
        assert_eq!(v.mynote, "Hi");
        assert_eq!(v.date, "22.11.2026");
        assert_eq!(v.time, "10:30");
        assert_eq!(v.version, template::VERSION);
    }

    #[test]
    fn store_directory_roundtrip() {
        let db = Store::open_memory().unwrap();
        db.save_station(
            &Station {
                call: "OE5DXL".into(),
                kind: StationKind::User,
                name: "Rudi".into(),
                qth: "Linz".into(),
                locator: String::new(),
                email: String::new(),
                website: String::new(),
                notes: String::new(),
                preferred_port: None,
                ..Default::default()
            },
            None,
        )
        .unwrap();
        assert_eq!(db.find("DL1ABC").unwrap(), None);
        assert_eq!(db.last_connection_ms("OE5DXL").unwrap(), None);
        let id = db
            .log_open(&NewLogEntry {
                started_ms: 1_000,
                local: "OE2WAO".into(),
                remote: "OE5DXL".into(),
                via: vec![],
                incoming: true,
                port_id: 1,
                port_name: "HAMNET".into(),
            })
            .unwrap();
        db.log_connected(id, 2_000).unwrap();
        db.log_close(id, 5_000, EndReason::Remote, 1, 1).unwrap();
        let k = db.find("OE5DXL-3").unwrap().unwrap();
        assert_eq!((k.name.as_str(), k.qth.as_str()), ("Rudi", "Linz"));
        assert!(db.last_connection_ms("OE5DXL").unwrap().is_some());
    }

    #[test]
    fn last_connection_is_per_callsign_not_per_entry() {
        let db = Store::open_memory().unwrap();
        for c in ["OE5DXL", "OE5DXL-7"] {
            db.save_station(
                &Station {
                    call: c.into(),
                    kind: StationKind::User,
                    name: String::new(),
                    qth: String::new(),
                    locator: String::new(),
                    email: String::new(),
                    website: String::new(),
                    notes: String::new(),
                    preferred_port: None,
                    ..Default::default()
                },
                None,
            )
            .unwrap();
        }
        let id = db
            .log_open(&NewLogEntry {
                started_ms: 1_000,
                local: "OE2WAO".into(),
                remote: "OE5DXL".into(),
                via: vec![],
                incoming: true,
                port_id: 1,
                port_name: "HAMNET".into(),
            })
            .unwrap();
        db.log_connected(id, 2_000).unwrap();
        db.log_close(id, 5_000, EndReason::Remote, 1, 1).unwrap();
        assert_eq!(db.last_connection_ms("OE5DXL-7").unwrap(), Some(2_000));
    }

    #[test]
    fn login_setup_exact_call_only() {
        use crate::login::LoginMethod;
        use crate::store::StationLogin;
        let db = Store::open_memory().unwrap();
        for (call, kind, method, auto) in [
            ("OE2XZR", StationKind::Digi, LoginMethod::Numbers, true),
            ("OE5USR", StationKind::User, LoginMethod::Numbers, true),
            ("OE5NON", StationKind::Mailbox, LoginMethod::None, true),
            ("OE5MAN", StationKind::Mailbox, LoginMethod::Password, false),
        ] {
            db.save_station(
                &Station {
                    call: call.into(),
                    kind,
                    ..Default::default()
                },
                None,
            )
            .unwrap();
            db.save_station_login(&StationLogin {
                call: call.into(),
                own_call: "OE2WAO".into(),
                login_user: "oe2wao".into(),
                login_method: method,
                login_auto: auto,
            })
            .unwrap();
        }
        assert_eq!(db.login_setup("OE2XZR-8", "OE2WAO").unwrap(), None);
        // Anderes eigenes Rufzeichen: keine Automatik.
        assert_eq!(db.login_setup("OE2XZR", "OE2XKL").unwrap(), None);
        let got = db.login_setup("OE2XZR", "OE2WAO-3").unwrap().unwrap();
        assert_eq!(
            got,
            LoginSetup {
                call: "OE2XZR".into(),
                method: LoginMethod::Numbers,
                user: "oe2wao".into()
            }
        );
        for c in ["OE5USR", "OE5NON", "OE5MAN", "DL9XYZ", "!!"] {
            assert_eq!(db.login_setup(c, "OE2WAO").unwrap(), None, "{c}");
        }
        assert_eq!(Unavailable.login_setup("OE2XZR", "OE2WAO").unwrap(), None);
    }

    #[test]
    fn is_digi_exact_call_only() {
        let db = Store::open_memory().unwrap();
        for (call, kind) in [
            ("OE2XZR", StationKind::Digi),
            ("OE5USR", StationKind::User),
            ("OE5BOX", StationKind::Mailbox),
        ] {
            db.save_station(
                &Station {
                    call: call.into(),
                    kind,
                    ..Default::default()
                },
                None,
            )
            .unwrap();
        }
        assert!(db.is_digi("OE2XZR").unwrap());
        for c in ["OE2XZR-1", "OE5USR", "OE5BOX", "DL9XYZ", "!!"] {
            assert!(!db.is_digi(c).unwrap(), "{c}");
        }
        assert!(!Unavailable.is_digi("OE2XZR").unwrap());
    }

    #[test]
    fn first_text_sid_then_greeting() {
        let v = template::VERSION;
        assert_eq!(
            first_text(Some("Hi DL1ABC\n"), false),
            format!("[hamterm-{v}]\nHi DL1ABC\n")
        );
        // Ohne Begrüßung nur die Kennzeile.
        assert_eq!(first_text(None, false), format!("[hamterm-{v}]\n"));
        assert_eq!(first_text(None, true), format!("[hamterm-{v}-H]\n"));
    }

    #[test]
    fn sid_line_format() {
        assert_eq!(
            sid_line(false),
            format!("[hamterm-{}]", env!("CARGO_PKG_VERSION"))
        );
        assert!(!sid_line(false).contains('$'));
    }

    #[test]
    fn sid_line_carries_mode_capability() {
        assert_eq!(sid_line(true), format!("[hamterm-{}-H]", template::VERSION));
        assert_eq!(sid_line(false), format!("[hamterm-{}]", template::VERSION));
        assert!(matches!(
            crate::peer::parse_control(&sid_line(true)),
            Some(crate::peer::ControlLine::Sid { caps, .. }) if caps == "H"
        ));
    }

    #[test]
    fn greeting_gets_exactly_one_line_end() {
        let mut s = settings(AcceptMode::All);
        s.texts.ctext_unknown.text = "Hi %call%".into();
        let g = greet(decide(&s, &Fake::new(), "OE2WAO", "DL1ABC", now()));
        assert_eq!(g, "Hi DL1ABC\n");
        s.texts.ctext_unknown.text = "Hi %call%\n\r\n\n".into();
        let g = greet(decide(&s, &Fake::new(), "OE2WAO", "DL1ABC", now()));
        assert_eq!(g, "Hi DL1ABC\n");
        s.texts.ctext_unknown.text = "A\nB\n".into();
        let g = greet(decide(&s, &Fake::new(), "OE2WAO", "DL1ABC", now()));
        assert_eq!(g, "A\nB\n");
    }

    #[test]
    fn last_conn_error_is_not_first_contact() {
        let s = settings(AcceptMode::Known);
        let mut d = Fake::new();
        d.last_down = true;
        let (dec, note) = decide_noted(&s, &d, "OE2WAO", "OE5DXL", now());
        let g = greet(dec);
        assert!(g.contains("Last connection: \n"), "{g}");
        assert!(!g.contains("erste"), "{g}");
        assert!(note.is_some());
    }

    #[test]
    fn known_with_empty_name_falls_back_to_call() {
        let s = settings(AcceptMode::Known);
        let mut d = Fake::new();
        d.stations.get_mut("OE5DXL").unwrap().name = String::new();
        let g = greet(decide(&s, &d, "OE2WAO", "OE5DXL-7", now()));
        assert!(g.starts_with("Hello OE5DXL-7, welcome"), "{g}");
    }

    #[test]
    fn db_error_in_known_mode_is_noted() {
        let s = settings(AcceptMode::Known);
        let (dec, note) = decide_noted(&s, &Unavailable, "OE2WAO", "OE5DXL", now());
        assert_eq!(dec, Decision::Reject);
        assert!(note.unwrap().contains("Datenbank"));
        let (_, note) = decide_noted(&s, &Fake::new(), "OE2WAO", "DL1ABC", now());
        assert_eq!(note, None);
    }
}
