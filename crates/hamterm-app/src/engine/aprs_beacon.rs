//! Automatische APRS-Bake.
//!
//! Anders als die MONITOR-Bake (`beacon`, eigener Zustand) läuft sie nach dem
//! Programmstart bzw. beim Einschalten von selbst, aber nur bei vollständiger
//! Einrichtung (`Engine::aprs_setup`). Die erste Aussendung folgt nach einer
//! zufälligen Wartezeit von 10–60 s (nicht alle Stationen gleichzeitig nach
//! einem Stromausfall), danach im eingestellten Abstand (10–60 min).
//! Änderungen an Position, Symbol, Kommentar oder Pfad senden die nächste
//! Bake frühestens 30 s später. „Pause“ gilt bis zum Fortsetzen oder bis
//! Programmende und wird nicht gespeichert.
//!
//! Über NET geht die Bake im selben Zeitplan, wenn „Bake auch über NET“ an
//! und NET bestätigt angemeldet ist; ohne Funk-Sendeport nur über NET. Nach
//! geänderter Position geht die nächste Bake auch bei ausgeschaltetem
//! Schalter über NET (Umkreis `m/…` des Servers). Unabhängig davon folgt
//! jeder bestätigten Anmeldung sofort eine Bake über NET (Anmeldebake), ohne
//! den Zeitplan zu verschieben.

use std::collections::HashMap;

use serde::{Deserialize, Serialize};

use super::aprs::AprsTx;
use super::state::{Engine, MSG_RESTORING};
use super::{CommandReply, Event};
use crate::aprs_settings::{AprsSettings, APRS_BEACON_MAX, APRS_BEACON_MIN, APRS_COMMENT_MAX};

/// Zustand der Bake für die Anzeige.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum AprsBeaconStatus {
    Off,
    /// Was fehlt: `call`, `position`, `tx_port`, `port_not_assigned`.
    Missing {
        what: Vec<String>,
    },
    Paused,
    Running {
        from: String,
        every_min: u32,
        /// Letzte Aussendung (Unix-ms).
        last_ms: Option<i64>,
        /// Nächste Aussendung (Unix-ms).
        next_ms: i64,
        /// Bereite Ports, auf denen gesendet wird.
        ports: Vec<u32>,
    },
}

/// Erste Aussendung frühestens bzw. spätestens so lange nach dem Start (ms).
const FIRST_MIN_MS: u64 = 10_000;
const FIRST_MAX_MS: u64 = 60_000;
/// Nach einer Änderung der Bake frühestens so lange warten (ms).
const CHANGE_DELAY_MS: u64 = 30_000;
/// Nach einer Änderung frühestens so lange nach der letzten Aussendung (ms),
/// damit wiederholtes Speichern den Kanal nicht flutet.
const CHANGE_AFTER_LAST_MS: u64 = 120_000;
/// „Jetzt senden“ höchstens so oft (ms).
const NOW_GAP_MS: u64 = 30_000;

/// Laufzeitzustand der Bake.
#[derive(Default)]
pub(super) struct AprsBeaconRun {
    paused: bool,
    /// Nächste Aussendung (Engine-Zeit); `None` = läuft nicht.
    due: Option<u64>,
    /// Letzte Aussendung (Engine-Zeit bzw. Unix-ms).
    last: Option<u64>,
    last_ms: Option<i64>,
    /// Rufzeichen, für das `last` gilt.
    call: Option<String>,
    /// Letzte Aussendung je Rufzeichen (Engine-Zeit, Unix-ms): ein kurzer
    /// Wechsel (A → keins → A) hebt den Mindestabstand nicht auf.
    sent: HashMap<String, (u64, i64)>,
    /// Zuletzt gemeldeter Status.
    shown: Option<AprsBeaconStatus>,
    /// Position geändert, seit zuletzt über NET gesendet wurde: die nächste
    /// Bake geht auch ohne „Bake auch über NET“ dorthin.
    net_pos: bool,
}

/// Abstand in ms; ungültige Werte (Backup, Handänderung) werden begrenzt.
fn interval_min(s: &AprsSettings) -> u32 {
    s.interval_min.clamp(APRS_BEACON_MIN, APRS_BEACON_MAX)
}

fn interval_ms(s: &AprsSettings) -> u64 {
    u64::from(interval_min(s)) * 60_000
}

/// Ändert sich der Inhalt der Bake?
fn content_changed(a: &AprsSettings, b: &AprsSettings) -> bool {
    a.lat != b.lat
        || a.lon != b.lon
        || a.symbol != b.symbol
        || a.comment != b.comment
        || a.path != b.path
}

impl Engine {
    /// Läuft die Bake (an, vollständig, nicht angehalten)?
    fn aprs_beacon_runnable(&self) -> bool {
        self.settings.aprs.enabled && !self.aprs.beacon.paused && self.aprs_setup().is_ok()
    }

    /// Erste Aussendung: zufällig 10–60 s ab jetzt, aber nie früher als ein
    /// Abstand nach der letzten Aussendung desselben Rufzeichens.
    fn aprs_beacon_first_due(&self) -> u64 {
        use rand::Rng;
        let wait = rand::thread_rng().gen_range(FIRST_MIN_MS..=FIRST_MAX_MS);
        let first = self.now_ms() + wait;
        match self.aprs.beacon.last {
            Some(last) => first.max(last + interval_ms(&self.settings.aprs)),
            None => first,
        }
    }

    /// Zeitplan an Schalter, Einrichtung, Pause und Rufzeichen anpassen und
    /// den Status melden, wenn er sich geändert hat.
    pub(super) fn aprs_beacon_update(&mut self) {
        let call = self.aprs_own_call();
        if call != self.aprs.beacon.call {
            let b = &mut self.aprs.beacon;
            let prev = call.as_ref().and_then(|c| b.sent.get(c)).copied();
            b.last = prev.map(|p| p.0);
            b.last_ms = prev.map(|p| p.1);
            b.call = call;
            b.due = None;
        }
        if !self.aprs_beacon_runnable() {
            self.aprs.beacon.due = None;
        } else if self.aprs.beacon.due.is_none() {
            self.aprs.beacon.due = Some(self.aprs_beacon_first_due());
        }
        self.aprs_beacon_emit();
    }

    /// Neue Einstellungen, nie sofort gesendet: geänderter Abstand gilt ab
    /// der letzten Aussendung, frühestens 30 s nach dem Speichern; geänderter
    /// Inhalt zieht die nächste Aussendung auf frühestens 30 s nach dem
    /// Speichern und 2 min nach der letzten vor (nur, wenn die reguläre
    /// später läge).
    pub(super) fn aprs_beacon_settings(&mut self, old: &AprsSettings) {
        let was = self.aprs.beacon.due;
        let new = &self.settings.aprs;
        if old.lat != new.lat || old.lon != new.lon {
            self.aprs.beacon.net_pos = true;
        }
        let content = content_changed(old, new);
        let interval = interval_min(old) != interval_min(new);
        self.aprs_beacon_update();
        let (Some(_), Some(mut due)) = (was, self.aprs.beacon.due) else {
            return;
        };
        if !content && !interval {
            return;
        }
        let floor = self.now_ms() + CHANGE_DELAY_MS;
        let last = self.aprs.beacon.last;
        if let (true, Some(l)) = (interval, last) {
            due = (l + interval_ms(&self.settings.aprs)).max(floor);
        }
        if content {
            let earliest = last.map_or(floor, |l| floor.max(l + CHANGE_AFTER_LAST_MS));
            due = due.min(earliest);
        }
        self.aprs.beacon.due = Some(due);
        self.aprs_beacon_emit();
    }

    pub(super) fn aprs_beacon_deadline(&self) -> Option<u64> {
        self.aprs.beacon.due
    }

    /// Fällige Aussendung. Geht sie auf keinem Port hinaus (nicht bereit),
    /// wird nichts nachgeholt: die nächste folgt im Abstand.
    pub(super) fn aprs_beacon_tick(&mut self, now: u64) {
        if !self.aprs.beacon.due.is_some_and(|d| d <= now) {
            return;
        }
        self.aprs.beacon.due = Some(now + interval_ms(&self.settings.aprs));
        self.aprs_beacon_send();
        self.aprs_beacon_update();
    }

    /// Einrichtung und Inhalt der Bake; `None` bei unvollständiger
    /// Einrichtung.
    pub(super) fn aprs_beacon_info(&self) -> Option<(AprsTx, String)> {
        let tx = self.aprs_setup().ok()?;
        let a = &self.settings.aprs;
        let pos = a.position()?;
        let comment = self.aprs_comment(&tx);
        let info = hamterm_aprs::encode::position(pos, a.symbol(), &comment);
        Some((tx, info))
    }

    /// Kommentar mit ersetzten Platzhaltern (`%myname%` usw. aus STATION des
    /// verwendeten Rufzeichens, wie bei Baken und CTEXT).
    pub(super) fn aprs_comment(&self, tx: &AprsTx) -> String {
        let a = &self.settings.aprs;
        let entry = self.settings.profile(a.profile).map(|(e, _)| e);
        let now = chrono::Local::now().naive_local();
        let values =
            crate::incoming::station_values(&self.settings, entry, &tx.from.to_string(), now);
        let text = crate::template::render(&a.comment, &values).text;
        let mut out = String::new();
        for c in text.chars() {
            match c {
                'ä' => out.push_str("ae"),
                'ö' => out.push_str("oe"),
                'ü' => out.push_str("ue"),
                'Ä' => out.push_str("Ae"),
                'Ö' => out.push_str("Oe"),
                'Ü' => out.push_str("Ue"),
                'ß' => out.push_str("ss"),
                '\r' | '\n' | '\t' => out.push(' '),
                // `|` und `~` sind im Kommentar nicht erlaubt.
                '|' | '~' => {}
                c => out.push(c),
            }
        }
        // Ersetzte Platzhalter können länger sein als die Vorlage.
        out.chars().take(APRS_COMMENT_MAX).collect()
    }

    /// Sendet die Bake auf allen bereiten Sendeports und über NET (mit
    /// „Bake auch über NET“ oder nach geänderter Position); `false`, wenn
    /// sie nirgends hinausging. Über beide Wege abgelegt wird nur der
    /// Funk-Frame.
    fn aprs_beacon_send(&mut self) -> bool {
        let Some((tx, info)) = self.aprs_beacon_info() else {
            return false;
        };
        let ports = tx.ports.clone();
        let rf = !self.aprs_transmit(&tx, &ports, &info).is_empty();
        let via_net = self.settings.aprs.net_beacon || self.aprs.beacon.net_pos;
        let net = via_net && self.aprs_transmit_net_as(&tx, &info, !rf);
        if net {
            self.aprs.beacon.net_pos = false;
        }
        if !rf && !net {
            return false;
        }
        let now = self.now_ms();
        let clock = self.aprs_clock();
        let b = &mut self.aprs.beacon;
        b.last = Some(now);
        b.last_ms = Some(clock);
        b.sent.insert(tx.from.to_string(), (now, clock));
        true
    }

    /// `Command::AprsBeaconNow`: sofort senden (nur bei vollständiger
    /// Einrichtung, höchstens alle 30 s); die reguläre Aussendung folgt
    /// danach im Abstand.
    pub(super) fn aprs_beacon_now(&mut self) -> Result<CommandReply, String> {
        self.aprs_ready()?;
        if self.restoring {
            return Err(MSG_RESTORING.into());
        }
        let now = self.now_ms();
        if self.aprs.beacon.last.is_some_and(|l| now < l + NOW_GAP_MS) {
            return Err("APRS-Bake eben erst gesendet".into());
        }
        if !self.aprs_beacon_send() {
            if self.aprs_net_ready() {
                return Err("Kein Port mit „APRS senden“ bereit (Bake über NET ist aus)".into());
            }
            // Kein Funkport bereit und NET eingeschaltet, aber nicht bereit:
            // die Ursache ist NET.
            if self.settings.aprs.net_enabled {
                return Err("NET nicht bereit (nicht verbunden oder ohne Passcode)".into());
            }
            return Err("Kein Port mit „APRS senden“ bereit".into());
        }
        if self.aprs.beacon.due.is_some() {
            self.aprs.beacon.due = Some(now + interval_ms(&self.settings.aprs));
        }
        self.aprs_beacon_update();
        Ok(CommandReply::None)
    }

    /// Anmeldebake nach bestätigter Anmeldung bei NET: sofort über NET,
    /// unabhängig von „Bake auch über NET“; Zeitplan und letzte Aussendung
    /// der regelmäßigen Bake bleiben unverändert. Nicht beim Einspielen.
    pub(super) fn aprs_beacon_login(&mut self) {
        if !self.settings.aprs.enabled || self.restoring {
            return;
        }
        let Some((tx, info)) = self.aprs_beacon_info() else {
            return;
        };
        if self.aprs_transmit_net(&tx, &info) {
            self.aprs.beacon.net_pos = false;
        }
    }

    /// Hat der Nutzer die Bake angehalten?
    pub(super) fn aprs_beacon_paused(&self) -> bool {
        self.aprs.beacon.paused
    }

    /// `Command::AprsBeaconPause`: anhalten bzw. fortsetzen.
    pub(super) fn aprs_beacon_pause(&mut self, on: bool) {
        self.aprs.beacon.paused = on;
        self.aprs_beacon_update();
    }

    /// Aktueller Zustand (auch für `Command::AprsBeaconStatus`: die Oberfläche
    /// kann die erste Meldung beim Start verpasst haben).
    pub(super) fn aprs_beacon_status(&self) -> AprsBeaconStatus {
        let a = &self.settings.aprs;
        if !a.enabled {
            return AprsBeaconStatus::Off;
        }
        let tx = match self.aprs_setup() {
            Ok(tx) => tx,
            Err(what) => return AprsBeaconStatus::Missing { what },
        };
        let b = &self.aprs.beacon;
        let Some(due) = b.due.filter(|_| !b.paused) else {
            return AprsBeaconStatus::Paused;
        };
        AprsBeaconStatus::Running {
            from: tx.from.to_string(),
            every_min: interval_min(a),
            last_ms: b.last_ms,
            next_ms: self.aprs_wall(due),
            ports: tx
                .ports
                .iter()
                .filter(|p| self.port_ready(**p).is_ok())
                .map(|p| p.0)
                .collect(),
        }
    }

    /// Ein Port wurde bereit bzw. fiel aus: Status neu melden, wenn sich die
    /// Liste der Sendeports ändert.
    pub(super) fn aprs_beacon_refresh(&mut self) {
        if self.aprs.beacon.shown.is_some() {
            self.aprs_beacon_emit();
        }
    }

    /// Status melden, wenn er sich geändert hat (beim ersten Mal immer).
    fn aprs_beacon_emit(&mut self) {
        let status = self.aprs_beacon_status();
        if self.aprs.beacon.shown.as_ref() == Some(&status) {
            return;
        }
        self.aprs.beacon.shown = Some(status.clone());
        self.emit(Event::AprsBeacon { status });
    }
}

#[cfg(test)]
mod tests {

    use hamterm_aprs::stations::NET_PORT;
    use tokio::sync::broadcast;

    use super::super::aprs::testkit::*;
    use super::*;
    use crate::settings::Settings;

    fn statuses(rx: &mut broadcast::Receiver<Event>) -> Vec<AprsBeaconStatus> {
        std::iter::from_fn(|| rx.try_recv().ok())
            .filter_map(|e| match e {
                Event::AprsBeacon { status } => Some(status),
                _ => None,
            })
            .collect()
    }

    fn last_status(rx: &mut broadcast::Receiver<Event>) -> AprsBeaconStatus {
        statuses(rx).pop().expect("Bakenstatus gemeldet")
    }

    /// Wie `ApplySettings` (nur der APRS-Teil der Engine).
    fn apply(e: &mut Engine, f: impl FnOnce(&mut Settings)) {
        let old = e.settings.aprs.clone();
        f(&mut e.settings);
        e.aprs_settings_changed(&old);
    }

    /// Alle Fristen bis `until` (Engine-Zeit) abarbeiten.
    async fn run_until(e: &mut Engine, until: u64) {
        while let Some(d) = e.next_deadline().filter(|d| *d <= until) {
            run_to(e, d).await;
        }
        run_to(e, until).await;
    }

    const BEACON: &str = "OE2WAO>APHMTM,WIDE2-1:=4748.10N/01302.69E-hamterm";

    #[tokio::test(start_paused = true)]
    async fn status_query_matches_current_state() {
        let mut t = tx_engine();
        // Vor dem Start noch nichts gemeldet: trotzdem der aktuelle Zustand.
        assert!(statuses(&mut t.ev).is_empty());
        assert!(matches!(t.e.aprs_beacon_status(), AprsBeaconStatus::Paused));
        t.e.aprs_start();
        let shown = last_status(&mut t.ev);
        assert!(matches!(shown, AprsBeaconStatus::Running { .. }));
        assert_eq!(t.e.aprs_beacon_status(), shown);
        apply(&mut t.e, |s| s.aprs.enabled = false);
        assert_eq!(t.e.aprs_beacon_status(), AprsBeaconStatus::Off);
    }

    #[tokio::test(start_paused = true)]
    async fn comment_placeholders_from_station() {
        let mut t = tx_engine();
        apply(&mut t.e, |s| {
            s.calls[0].name = "Jürgen".into();
            s.aprs.comment = "%myname% %mycall% |x~".into();
        });
        let (_, info) = t.e.aprs_beacon_info().expect("Bake vollständig");
        assert!(info.ends_with("-Juergen OE2WAO x"), "{info}");
        // Ersetzt länger als erlaubt: gekürzt.
        apply(&mut t.e, |s| {
            s.calls[0].name = "N".repeat(60);
            s.aprs.comment = "%myname%".into();
        });
        let (_, info) = t.e.aprs_beacon_info().expect("Bake vollständig");
        assert!(
            info.ends_with(&format!("-{}", "N".repeat(APRS_COMMENT_MAX))),
            "{info}"
        );
    }

    #[test]
    fn status_reply_serde_form() {
        let j = serde_json::to_string(&AprsBeaconStatus::Running {
            from: "OE2WAO".into(),
            every_min: 30,
            last_ms: None,
            next_ms: 1_700_000_000_000,
            ports: vec![1],
        })
        .unwrap();
        assert_eq!(
            j,
            r#"{"state":"running","from":"OE2WAO","every_min":30,"last_ms":null,"next_ms":1700000000000,"ports":[1]}"#
        );
    }

    #[tokio::test(start_paused = true)]
    async fn beacon_starts_after_random_delay_when_complete() {
        let mut t = tx_engine();
        let start = t.e.now_ms();
        t.e.aprs_start();
        let due = t.e.aprs_beacon_deadline().expect("Bake geplant");
        assert!(
            (start + 10_000..=start + 60_000).contains(&due),
            "erste Aussendung nach 10–60 s: {}",
            due - start
        );
        match last_status(&mut t.ev) {
            AprsBeaconStatus::Running {
                from,
                every_min,
                last_ms,
                ports,
                next_ms,
            } => {
                assert_eq!(from, "OE2WAO");
                assert_eq!(every_min, 30);
                assert_eq!(last_ms, None);
                assert_eq!(ports, [1]);
                assert_eq!(next_ms, t.e.aprs_wall(due));
            }
            other => panic!("unerwartet: {other:?}"),
        }
        run_to(&mut t.e, due - 1).await;
        assert!(sent(&mut t.wire1).is_empty(), "nicht vor der Frist");
        run_to(&mut t.e, due).await;
        assert_eq!(sent(&mut t.wire1), [BEACON]);
        assert!(sent(&mut t.wire2).is_empty(), "Port 2 ohne „APRS senden“");
        // Eigene Station auf der Karte, auch in der Ablage.
        let own = t.e.aprs.table.get("OE2WAO").expect("eigene Station");
        assert!(own.pos.is_some());
        assert_eq!(t.fake.frames.lock().unwrap().len(), 1);
        assert_eq!(t.e.aprs_beacon_deadline(), Some(due + 30 * 60_000));
        assert!(matches!(
            last_status(&mut t.ev),
            AprsBeaconStatus::Running {
                last_ms: Some(_),
                ..
            }
        ));

        // Die Wartezeit ist zufällig und liegt immer in 10–60 s.
        let firsts: Vec<u64> = (0..20)
            .map(|_| {
                let mut t = tx_engine();
                t.e.aprs_start();
                t.e.aprs_beacon_deadline().unwrap() - t.e.now_ms()
            })
            .collect();
        assert!(firsts.iter().all(|d| (10_000..=60_000).contains(d)));
        assert!(firsts.iter().any(|d| *d != firsts[0]), "{firsts:?}");
    }

    #[tokio::test(start_paused = true)]
    async fn beacon_status_follows_port_readiness() {
        let mut t = tx_engine();
        t.e.ports.get_mut(&P1).unwrap().up = false;
        t.e.aprs_start();
        assert!(matches!(
            last_status(&mut t.ev),
            AprsBeaconStatus::Running { ref ports, .. } if ports.is_empty()
        ));
        // Nicht bereit: übersprungen, nichts nachgeholt.
        let due = t.e.aprs_beacon_deadline().unwrap();
        run_to(&mut t.e, due).await;
        assert!(sent(&mut t.wire1).is_empty());
        assert_eq!(t.e.aprs_beacon_deadline(), Some(due + 30 * 60_000));
        t.e.ports.get_mut(&P1).unwrap().up = true;
        t.e.aprs_beacon_refresh();
        assert!(matches!(
            last_status(&mut t.ev),
            AprsBeaconStatus::Running { ref ports, last_ms: None, .. } if ports == &[1]
        ));
        t.e.aprs_beacon_refresh();
        assert!(statuses(&mut t.ev).is_empty(), "nur bei Änderung");
    }

    #[tokio::test(start_paused = true)]
    async fn beacon_missing_reports_what() {
        let mut t = tx_engine();
        t.e.settings.aprs.lat = None;
        t.e.aprs_start();
        assert_eq!(
            last_status(&mut t.ev),
            AprsBeaconStatus::Missing {
                what: vec!["position".into()]
            }
        );
        assert_eq!(t.e.aprs_beacon_deadline(), None);
        run_until(&mut t.e, 2 * 3_600_000).await;
        assert!(sent(&mut t.wire1).is_empty());
        assert!(t.e.aprs_beacon_now().is_err());
        assert!(sent(&mut t.wire1).is_empty());

        // Kein Sendeport, Port nicht zugeordnet, SSID nicht im Pool, aus.
        apply(&mut t.e, |s| s.aprs.tx_ports.clear());
        assert_eq!(
            last_status(&mut t.ev),
            AprsBeaconStatus::Missing {
                what: vec!["position".into(), "tx_port".into()]
            }
        );
        apply(&mut t.e, |s| {
            s.aprs.lat = Some(47.8017);
            s.aprs.tx_ports = vec![3];
        });
        assert_eq!(
            last_status(&mut t.ev),
            AprsBeaconStatus::Missing {
                what: vec!["port_not_assigned".into()]
            }
        );
        apply(&mut t.e, |s| {
            s.aprs.tx_ports = vec![1];
            s.calls[0].profiles[0].ssids = vec![1, 2];
        });
        assert_eq!(
            last_status(&mut t.ev),
            AprsBeaconStatus::Missing {
                what: vec!["call".into()]
            }
        );
        // Position außerhalb des Wertebereichs (Handänderung) fehlt ebenso.
        apply(&mut t.e, |s| {
            s.calls[0].profiles[0].ssids = vec![0];
            s.aprs.lon = Some(f64::NAN);
        });
        assert_eq!(
            last_status(&mut t.ev),
            AprsBeaconStatus::Missing {
                what: vec!["position".into()]
            }
        );
        apply(&mut t.e, |s| s.aprs.enabled = false);
        assert_eq!(last_status(&mut t.ev), AprsBeaconStatus::Off);
        run_until(&mut t.e, 4 * 3_600_000).await;
        assert!(sent(&mut t.wire1).is_empty());
    }

    #[tokio::test(start_paused = true)]
    async fn beacon_interval_and_pause_resume() {
        let mut t = tx_engine();
        // Ungültiger Abstand (Handänderung) wird auf 10 min begrenzt.
        t.e.settings.aprs.interval_min = 5;
        t.e.aprs_start();
        let first = t.e.aprs_beacon_deadline().unwrap();
        run_to(&mut t.e, first).await;
        assert_eq!(sent(&mut t.wire1).len(), 1);
        assert!(matches!(
            last_status(&mut t.ev),
            AprsBeaconStatus::Running { every_min: 10, .. }
        ));
        run_to(&mut t.e, first + 10 * 60_000 - 1).await;
        assert!(sent(&mut t.wire1).is_empty());
        run_to(&mut t.e, first + 10 * 60_000).await;
        assert_eq!(sent(&mut t.wire1), [BEACON]);

        // Pause: nichts mehr, auch nicht „Jetzt senden“ durch den Zeitplan.
        t.e.aprs_beacon_pause(true);
        assert_eq!(last_status(&mut t.ev), AprsBeaconStatus::Paused);
        assert_eq!(t.e.aprs_beacon_deadline(), None);
        let paused_at = t.e.now_ms();
        run_until(&mut t.e, paused_at + 30 * 60_000).await;
        assert!(sent(&mut t.wire1).is_empty());

        // Fortsetzen: wieder nach 10–60 s, danach im Abstand.
        t.e.aprs_beacon_pause(false);
        let now = t.e.now_ms();
        let due = t.e.aprs_beacon_deadline().unwrap();
        assert!((now + 10_000..=now + 60_000).contains(&due));
        assert!(matches!(
            last_status(&mut t.ev),
            AprsBeaconStatus::Running { .. }
        ));
        run_to(&mut t.e, due).await;
        assert_eq!(sent(&mut t.wire1).len(), 1);

        // Kurz angehalten: der Abstand zur letzten Aussendung bleibt.
        t.e.aprs_beacon_pause(true);
        t.e.aprs_beacon_pause(false);
        assert_eq!(t.e.aprs_beacon_deadline(), Some(due + 10 * 60_000));

        // „Jetzt senden“ sofort, aber nicht zweimal innerhalb von 30 s.
        run_to(&mut t.e, due + 60_000).await;
        assert_eq!(t.e.aprs_beacon_now(), Ok(CommandReply::None));
        assert_eq!(sent(&mut t.wire1).len(), 1);
        assert!(t.e.aprs_beacon_now().is_err());
        assert!(sent(&mut t.wire1).is_empty());
        let now = t.e.now_ms();
        assert_eq!(t.e.aprs_beacon_deadline(), Some(now + 10 * 60_000));
    }

    #[tokio::test(start_paused = true)]
    async fn settings_change_sends_within_30s_not_immediately() {
        let mut t = tx_engine();
        t.e.aprs_start();
        let first = t.e.aprs_beacon_deadline().unwrap();
        run_to(&mut t.e, first).await;
        assert_eq!(sent(&mut t.wire1).len(), 1);

        run_to(&mut t.e, first + 180_000).await;
        let changed = t.e.now_ms();
        apply(&mut t.e, |s| s.aprs.comment = "neu".into());
        assert!(sent(&mut t.wire1).is_empty(), "nicht sofort");
        assert_eq!(t.e.aprs_beacon_deadline(), Some(changed + 30_000));
        // Weitere Änderungen verschieben nicht.
        run_to(&mut t.e, changed + 10_000).await;
        apply(&mut t.e, |s| s.aprs.comment = "neuer".into());
        apply(&mut t.e, |s| s.aprs.path = "WIDE1-1,WIDE2-1".into());
        assert_eq!(t.e.aprs_beacon_deadline(), Some(changed + 30_000));
        run_to(&mut t.e, changed + 29_999).await;
        assert!(sent(&mut t.wire1).is_empty());
        run_to(&mut t.e, changed + 30_000).await;
        assert_eq!(
            sent(&mut t.wire1),
            ["OE2WAO>APHMTM,WIDE1-1,WIDE2-1:=4748.10N/01302.69E-neuer"]
        );
        assert_eq!(
            t.e.aprs_beacon_deadline(),
            Some(changed + 30_000 + 30 * 60_000)
        );

        // Andere Einstellungen (Aufbewahrung) ziehen nichts vor.
        apply(&mut t.e, |s| s.aprs.keep_hours = 48);
        assert_eq!(
            t.e.aprs_beacon_deadline(),
            Some(changed + 30_000 + 30 * 60_000)
        );

        // Liegt die reguläre Aussendung näher, bleibt sie.
        let regular = changed + 30_000 + 30 * 60_000;
        run_to(&mut t.e, regular - 10_000).await;
        apply(&mut t.e, |s| s.aprs.symbol = "/>".into());
        assert_eq!(t.e.aprs_beacon_deadline(), Some(regular));

        // Ungültiger Pfad (Handänderung): ohne Pfad gesendet.
        apply(&mut t.e, |s| s.aprs.path = "WIDE7-7".into());
        run_to(&mut t.e, regular).await;
        assert_eq!(
            sent(&mut t.wire1),
            ["OE2WAO>APHMTM:=4748.10N/01302.69E>neuer"]
        );
    }

    #[tokio::test(start_paused = true)]
    async fn shortened_interval_does_not_send_at_save() {
        let mut t = tx_engine();
        t.e.aprs_start();
        let first = t.e.aprs_beacon_deadline().unwrap();
        run_to(&mut t.e, first).await;
        assert_eq!(sent(&mut t.wire1).len(), 1);
        run_to(&mut t.e, first + 20 * 60_000).await;
        let saved = t.e.now_ms();
        // Kürzerer Abstand wäre längst fällig: trotzdem erst 30 s später.
        apply(&mut t.e, |s| s.aprs.interval_min = 10);
        assert_eq!(t.e.aprs_beacon_deadline(), Some(saved + 30_000));
        run_to(&mut t.e, saved).await;
        assert!(sent(&mut t.wire1).is_empty(), "nicht beim Speichern");
        run_to(&mut t.e, saved + 30_000).await;
        assert_eq!(sent(&mut t.wire1).len(), 1);
        // Längerer Abstand: ab der letzten Aussendung.
        apply(&mut t.e, |s| s.aprs.interval_min = 60);
        assert_eq!(
            t.e.aprs_beacon_deadline(),
            Some(saved + 30_000 + 60 * 60_000)
        );
    }

    #[tokio::test(start_paused = true)]
    async fn repeated_saves_keep_beacons_two_minutes_apart() {
        let mut t = tx_engine();
        t.e.aprs_start();
        let first = t.e.aprs_beacon_deadline().unwrap();
        run_to(&mut t.e, first).await;
        statuses(&mut t.ev);
        // Kommentar alle 31 s geändert, 15 Minuten lang.
        for i in 0..30 {
            apply(&mut t.e, |s| s.aprs.comment = format!("K{i}"));
            let until = t.e.now_ms() + 31_000;
            run_until(&mut t.e, until).await;
        }
        let mut times: Vec<i64> = statuses(&mut t.ev)
            .into_iter()
            .filter_map(|s| match s {
                AprsBeaconStatus::Running { last_ms, .. } => last_ms,
                _ => None,
            })
            .collect();
        times.dedup();
        assert!(times.len() >= 5, "{times:?}");
        assert!(
            times.windows(2).all(|w| w[1] - w[0] >= 120_000),
            "{times:?}"
        );
    }

    #[tokio::test(start_paused = true)]
    async fn beacon_now_while_restoring_reports_restoring() {
        let mut t = tx_engine();
        t.e.aprs_start();
        t.e.set_restoring(true).unwrap();
        assert_eq!(t.e.aprs_beacon_now(), Err(MSG_RESTORING.to_string()));
        assert!(sent(&mut t.wire1).is_empty());
    }

    #[tokio::test(start_paused = true)]
    async fn apply_settings_disabling_aprs_stops_beacon_and_queue() {
        let mut t = tx_engine();
        t.e.aprs_start();
        let row = match t.e.aprs_send("OE2ABC", "Hallo") {
            Ok(CommandReply::AprsMsg(r)) => r,
            other => panic!("unerwartet: {other:?}"),
        };
        apply(&mut t.e, |s| s.aprs.enabled = false);
        assert_eq!(last_status(&mut t.ev), AprsBeaconStatus::Off);
        assert_eq!(t.e.aprs_beacon_deadline(), None);
        assert_eq!(t.e.aprs_msgs_deadline(), None);
        run_until(&mut t.e, 3 * 3_600_000).await;
        assert!(sent(&mut t.wire1).is_empty(), "weder Bake noch Nachricht");
        let stored = t.fake.msgs.lock().unwrap()[0].clone();
        assert_eq!(stored.id, row.id);
        assert_eq!(stored.state, Some(hamterm_aprs::OutState::Queued));
        assert!(t.e.aprs_send("OE2ABC", "Noch was").is_err());
        assert!(t.e.aprs_beacon_now().is_err());

        // Wieder ein: Bake nach 10–60 s, Nachricht läuft weiter.
        apply(&mut t.e, |s| s.aprs.enabled = true);
        let now = t.e.now_ms();
        let due = t.e.aprs_beacon_deadline().unwrap();
        assert!((now + 10_000..=now + 60_000).contains(&due));
        run_to(&mut t.e, now).await;
        let out = sent(&mut t.wire1);
        assert_eq!(out.len(), 1);
        assert!(out[0].contains("::OE2ABC   :Hallo{"), "{out:?}");
    }

    #[tokio::test(start_paused = true)]
    async fn call_gone_and_back_keeps_interval_floor() {
        let mut t = tx_engine();
        t.e.aprs_start();
        let first = t.e.aprs_beacon_deadline().unwrap();
        run_to(&mut t.e, first).await;
        assert_eq!(sent(&mut t.wire1), [BEACON]);
        run_to(&mut t.e, first + 60_000).await;
        let profile = t.e.settings.aprs.profile;
        // Rufzeichen kurz nicht ermittelbar (A → keins → A) …
        apply(&mut t.e, |s| s.aprs.profile = 9999);
        assert_eq!(t.e.aprs_beacon_deadline(), None);
        apply(&mut t.e, |s| s.aprs.profile = profile);
        // … die nächste Bake bleibt einen Abstand nach der letzten.
        assert_eq!(t.e.aprs_beacon_deadline(), Some(first + 30 * 60_000));
        assert!(matches!(
            last_status(&mut t.ev),
            AprsBeaconStatus::Running {
                last_ms: Some(_),
                ..
            }
        ));
        // A → B → A ebenso.
        apply(&mut t.e, |s| s.aprs.ssid = 7);
        apply(&mut t.e, |s| s.aprs.ssid = 0);
        assert_eq!(t.e.aprs_beacon_deadline(), Some(first + 30 * 60_000));
    }

    const NET_BEACON: &str = "OE2WAO>APHMTM,TCPIP*:=4748.10N/01302.69E-hamterm\r\n";

    /// `tx_engine` mit NET an (Ersatz-Client), verbunden und bestätigt;
    /// die Anmeldebake ist schon abgeholt.
    fn net_tx_engine() -> (Tx, Spawned) {
        let mut t = tx_engine();
        t.e.settings.aprs.net_enabled = true;
        let spawned = fake_net(&mut t.e);
        t.e.aprs_start();
        net_up(&mut t.e, true);
        assert_eq!(net_lines(&spawned, 0), [NET_BEACON], "Anmeldebake");
        t.fake.frames.lock().unwrap().clear();
        (t, spawned)
    }

    #[tokio::test(start_paused = true)]
    async fn beacon_goes_rf_and_net() {
        let (mut t, spawned) = net_tx_engine();
        let due = t.e.aprs_beacon_deadline().unwrap();
        run_to(&mut t.e, due).await;
        assert_eq!(sent(&mut t.wire1), [BEACON]);
        assert_eq!(net_lines(&spawned, 0), [NET_BEACON]);
        // Einmal abgelegt (der Funk-Frame), eigene Station über Funk.
        {
            let f = t.fake.frames.lock().unwrap();
            assert_eq!(f.len(), 1);
            assert_eq!(f[0].port, P1.0);
        }
        assert_eq!(t.e.aprs.table.get("OE2WAO").unwrap().port, P1.0);
        assert_eq!(t.e.aprs_beacon_deadline(), Some(due + 30 * 60_000));
        // Funkport nicht bereit: nur NET, zählt als gesendet.
        t.e.ports.get_mut(&P1).unwrap().up = false;
        run_to(&mut t.e, due + 60_000).await;
        assert_eq!(t.e.aprs_beacon_now(), Ok(CommandReply::None));
        assert!(sent(&mut t.wire1).is_empty());
        assert_eq!(net_lines(&spawned, 0), [NET_BEACON]);
        assert_eq!(t.fake.frames.lock().unwrap()[1].port, NET_PORT);
    }

    #[tokio::test(start_paused = true)]
    async fn beacon_net_only_without_tx_port() {
        let mut t = tx_engine();
        t.e.settings.aprs.tx_ports.clear();
        t.e.settings.aprs.net_enabled = true;
        let spawned = fake_net(&mut t.e);
        t.e.aprs_start();
        assert!(matches!(
            last_status(&mut t.ev),
            AprsBeaconStatus::Running { ref ports, .. } if ports.is_empty()
        ));
        // Noch nicht angemeldet: die Ursache ist NET.
        assert_eq!(
            t.e.aprs_beacon_now(),
            Err("NET nicht bereit (nicht verbunden oder ohne Passcode)".to_string())
        );
        // Verbunden, aber ohne bestätigten Passcode: ebenso.
        net_up(&mut t.e, false);
        assert_eq!(
            t.e.aprs_beacon_now(),
            Err("NET nicht bereit (nicht verbunden oder ohne Passcode)".to_string())
        );
        net_up(&mut t.e, true);
        assert_eq!(net_lines(&spawned, 0), [NET_BEACON], "Anmeldebake");
        let due = t.e.aprs_beacon_deadline().unwrap();
        run_to(&mut t.e, due).await;
        assert_eq!(net_lines(&spawned, 0), [NET_BEACON]);
        assert!(sent(&mut t.wire1).is_empty());
        assert!(matches!(
            last_status(&mut t.ev),
            AprsBeaconStatus::Running {
                last_ms: Some(_),
                ..
            }
        ));
        // Ohne NET fehlt der Sendeport wieder.
        apply(&mut t.e, |s| s.aprs.net_enabled = false);
        assert_eq!(
            last_status(&mut t.ev),
            AprsBeaconStatus::Missing {
                what: vec!["tx_port".into()]
            }
        );
    }

    #[tokio::test(start_paused = true)]
    async fn beacon_now_net_ready_but_net_beacon_off() {
        let mut t = tx_engine();
        t.e.settings.aprs.net_enabled = true;
        t.e.settings.aprs.net_beacon = false;
        t.e.ports.get_mut(&P1).unwrap().up = false;
        let spawned = fake_net(&mut t.e);
        t.e.aprs_start();
        net_up(&mut t.e, true);
        net_lines(&spawned, 0);
        run_to(&mut t.e, 60_000).await;
        assert_eq!(
            t.e.aprs_beacon_now(),
            Err("Kein Port mit „APRS senden“ bereit (Bake über NET ist aus)".to_string())
        );
        assert!(net_lines(&spawned, 0).is_empty());
    }

    #[tokio::test(start_paused = true)]
    async fn apply_settings_new_call_uses_new_call() {
        let mut t = tx_engine();
        t.e.aprs_start();
        let first = t.e.aprs_beacon_deadline().unwrap();
        run_to(&mut t.e, first).await;
        assert_eq!(sent(&mut t.wire1), [BEACON]);
        // Nachricht des alten Rufzeichens bleibt bei ihm.
        t.e.aprs_send("OE2ABC", "alt").unwrap();

        apply(&mut t.e, |s| s.aprs.ssid = 7);
        let now = t.e.now_ms();
        let due = t.e.aprs_beacon_deadline().unwrap();
        assert!((now + 10_000..=now + 60_000).contains(&due));
        assert!(matches!(
            last_status(&mut t.ev),
            AprsBeaconStatus::Running { ref from, last_ms: None, .. } if from == "OE2WAO-7"
        ));
        run_to(&mut t.e, due).await;
        assert_eq!(
            sent(&mut t.wire1),
            ["OE2WAO-7>APHMTM,WIDE2-1:=4748.10N/01302.69E-hamterm"]
        );
        assert_eq!(
            t.e.aprs_msgs_deadline(),
            None,
            "Warteschlange von OE2WAO-7 leer"
        );
        let row = t.fake.msgs.lock().unwrap()[0].clone();
        assert_eq!(row.own_call, "OE2WAO");
        assert_eq!(row.tries, 0);
    }
}
