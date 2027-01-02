//! Notfallmeldungen über APRS (Erkennung in `hamterm_aprs::emergency`).
//!
//! Der erste Empfang eines Notfallkennzeichens je Station bzw. Objekt meldet
//! `Event::AprsEmergency` mit `first = true` (Warnmeldung und Logbuch),
//! ebenso ein geänderter Text; weitere gleiche Aussendungen nur `first = false` (Text und
//! Position nachführen). Wird aus einer Probe ein Notfall, gilt das wieder
//! als neu. Sendet die Station auf demselben Weg (Position oder Status) kein
//! Kennzeichen mehr, folgt `Event::AprsEmergencyEnded`.
//!
//! Über Funk zählt jede Meldung, über NET nur im eingestellten Umkreis.
//! Eine Kennung in einer persönlichen Nachricht an uns gilt immer, und jede
//! neue Nachricht meldet sich neu.
//!
//! Im Zweifel bleibt der Notfall stehen: Ein über Funk gehörter endet nur
//! über Funk (NET kann verspätet oder gefälscht sein), ein Objekt nur durch
//! die Station, die es gemeldet hat, und eine Probe ersetzt keinen Notfall.
//! Der Wiederaufbau aus der Ablage beim Start löst nichts aus.

use std::collections::HashMap;

use serde::{Deserialize, Serialize};

use hamterm_aprs::geo::distance_km;
use hamterm_aprs::stations::{NET_PORT, OBJECT_KEY_PREFIX};
use hamterm_aprs::{detect_text, Body, EmergencyKind, EmergencySign, Packet, Position, Symbol};
use hamterm_transport::PortId;

use super::aprs::position_ok;
use super::state::Engine;
use super::Event;

/// So lange nach der letzten Notfallbake gilt eine weitere als neuer Notfall.
const FORGET_MS: u64 = 6 * 3_600_000;

/// Eine Notfallmeldung.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct AprsEmergency {
    /// Schlüssel in der Stationstabelle (Objekte mit Vorsatz).
    pub key: String,
    /// Angezeigter Name (Rufzeichen bzw. Objektname).
    pub name: String,
    /// Absender des Pakets.
    pub from: String,
    pub kind: EmergencyKind,
    pub sign: EmergencySign,
    /// Kommentar bzw. Statustext, wie empfangen.
    pub text: String,
    /// Position aus dem Paket, sonst die letzte bekannte.
    pub pos: Option<Position>,
    pub symbol: Option<Symbol>,
    pub port: u32,
    /// Name des Ports, bei NET `NET`.
    pub port_name: String,
    /// Letzter Digipeater, über den die Meldung kam (nur Funk).
    pub via: Option<String>,
    /// Eigenes APRS-Rufzeichen (fürs Logbuch), sonst leer.
    pub local: String,
    pub time_ms: i64,
    /// Neuer Notfall (sonst weitere Aussendung eines gemeldeten).
    pub first: bool,
}

/// Laufender Notfall einer Station, getrennt nach dem Weg der Kennzeichnung:
/// Ein Statustext hebt den Notfall in der Position nicht auf und umgekehrt.
#[derive(Default)]
struct Active {
    position: Option<EmergencyKind>,
    status: Option<EmergencyKind>,
    /// Zuletzt gemeldeter Text je Weg (siehe `text_key`).
    position_text: String,
    status_text: String,
    /// Mindestens einmal über Funk gehört.
    radio: bool,
    /// Station, die die laufende Stufe zuerst gemeldet hat (bei Objekten der Absender).
    from: String,
    /// Letztes Kennzeichen (Engine-Zeit).
    last: u64,
}

impl Active {
    fn level(&self) -> Option<EmergencyKind> {
        self.position.max(self.status)
    }
}

#[derive(Default)]
pub(super) struct AprsEmergencyRun {
    active: HashMap<String, Active>,
}

/// Text zum Vergleichen: ohne Telemetrie (`|…|`), Ziffern und Leerraum.
/// Sonst meldete ein Tracker, der Spannung oder Zähler mitsendet, mit jeder
/// Bake einen neuen Notfall.
fn text_key(text: &str) -> String {
    let text = match (text.find('|'), text.rfind('|')) {
        (Some(a), Some(b)) if a < b => format!("{}{}", &text[..a], &text[b + 1..]),
        _ => text.to_string(),
    };
    text.chars()
        .filter(|c| !c.is_ascii_digit() && !c.is_whitespace())
        .flat_map(char::to_lowercase)
        .collect()
}

/// Letzter Digipeater, über den das Paket kam (nur Funk).
fn last_digi(port: u32, pkt: &Packet) -> Option<String> {
    if port == NET_PORT {
        return None;
    }
    let hop = pkt.path.iter().rev().find(|h| h.repeated)?;
    Some(hop.call.clone())
}

impl Engine {
    /// Paket (Funk oder NET) auf Notfallkennzeichen prüfen.
    pub(super) fn aprs_emergency_rx(&mut self, port: u32, pkt: &Packet) {
        let own = self.aprs_own_call().unwrap_or_default();
        if !own.is_empty() && pkt.src == own {
            return;
        }
        let (key, name, text, report, in_status) = match &pkt.body {
            Body::Position(r) | Body::Weather { pos: Some(r), .. } => {
                (pkt.src.clone(), &pkt.src, &r.comment, Some(r), false)
            }
            Body::Object { name, report, .. } | Body::Item { name, report, .. } => (
                format!("{OBJECT_KEY_PREFIX}{name}"),
                name,
                &report.comment,
                Some(report),
                false,
            ),
            Body::Status { text } => (pkt.src.clone(), &pkt.src, text, None, true),
            _ => return,
        };
        let now = self.now_ms();
        self.aprs
            .emergency
            .active
            .retain(|_, a| now.saturating_sub(a.last) < FORGET_MS);
        let Some(em) = pkt.emergency else {
            self.aprs_emergency_clear(port, &pkt.src, &key, in_status);
            return;
        };
        let known = self.aprs.table.get(&key);
        let pos = report.map(|r| r.pos).or_else(|| known.and_then(|s| s.pos));
        let symbol = report
            .map(|r| r.symbol)
            .or_else(|| known.and_then(|s| s.symbol));
        if port == NET_PORT && !self.aprs_in_net_radius(pos) {
            return;
        }
        let a = self.aprs.emergency.active.entry(key.clone()).or_default();
        let before = a.level();
        if Some(em.kind) < before {
            // Probe bei laufendem Notfall: Er bleibt, bis die Station ihn beendet.
            return;
        }
        // Wer den Notfall meldet, beendet ihn, nicht wer vorher eine Probe sandte.
        if Some(em.kind) > before {
            a.from.clone_from(&pkt.src);
        }
        a.radio |= port != NET_PORT;
        let (slot, last_text) = if in_status {
            (&mut a.status, &mut a.status_text)
        } else {
            (&mut a.position, &mut a.position_text)
        };
        *slot = Some(em.kind);
        // Bake ohne Text (manche Geräte senden ihn nicht jedes Mal): nichts Neues.
        let key_text = text_key(text);
        let changed = !key_text.is_empty() && key_text != *last_text;
        if changed {
            *last_text = key_text;
        }
        a.last = now;
        let raised = a.level() > before;
        let first = raised || changed;
        let port_name = self.aprs_port_name(port);
        let alert = AprsEmergency {
            key,
            name: name.clone(),
            from: pkt.src.clone(),
            kind: em.kind,
            sign: em.sign,
            text: text.trim().to_string(),
            pos,
            symbol,
            port,
            port_name,
            via: last_digi(port, pkt),
            local: own,
            time_ms: self.aprs_clock(),
            first,
        };
        self.emit(Event::AprsEmergency { alert });
    }

    /// Neue Nachricht von `from` an uns auf Notfallkennungen prüfen. Der
    /// Absender meint uns, der Umkreis spielt deshalb auch über NET keine Rolle.
    pub(super) fn aprs_emergency_msg(&mut self, port: u32, pkt: &Packet, text: &str) {
        let Some(kind) = detect_text(text) else {
            return;
        };
        let known = self.aprs.table.get(&pkt.src);
        let alert = AprsEmergency {
            key: pkt.src.clone(),
            name: pkt.src.clone(),
            from: pkt.src.clone(),
            kind,
            sign: EmergencySign::Message,
            text: text.trim().to_string(),
            pos: known.and_then(|s| s.pos),
            symbol: known.and_then(|s| s.symbol),
            port,
            port_name: self.aprs_port_name(port),
            via: last_digi(port, pkt),
            local: self.aprs_own_call().unwrap_or_default(),
            time_ms: self.aprs_clock(),
            first: true,
        };
        self.emit(Event::AprsEmergency { alert });
    }

    fn aprs_port_name(&self, port: u32) -> String {
        if port == NET_PORT {
            return "NET".into();
        }
        self.ports
            .get(&PortId(port))
            .map(|p| p.cfg.name.clone())
            .unwrap_or_default()
    }

    /// Paket ohne Kennzeichen: beendet den Notfall, den die Station auf
    /// demselben Weg gemeldet hat.
    fn aprs_emergency_clear(&mut self, port: u32, from: &str, key: &str, in_status: bool) {
        let Some(a) = self.aprs.emergency.active.get_mut(key) else {
            return;
        };
        if a.from != from || (a.radio && port == NET_PORT) {
            return;
        }
        if in_status {
            a.status = None;
        } else {
            a.position = None;
        }
        if a.level().is_none() {
            self.aprs.emergency.active.remove(key);
            self.emit(Event::AprsEmergencyEnded { key: key.into() });
        }
    }

    /// Laufende Notfälle ignorierter Absender beenden.
    pub(super) fn aprs_emergency_drop_ignored(&mut self) {
        let keys: Vec<String> = (self.aprs.emergency.active.iter())
            .filter(|(_, a)| self.aprs_ignores(&a.from))
            .map(|(k, _)| k.clone())
            .collect();
        for key in keys {
            self.aprs.emergency.active.remove(&key);
            self.emit(Event::AprsEmergencyEnded { key });
        }
    }

    /// Liegt `pos` im Umkreis, aus dem NET empfangen wird? Ohne eine der
    /// beiden Positionen gilt: nein.
    fn aprs_in_net_radius(&self, pos: Option<Position>) -> bool {
        let a = &self.settings.aprs;
        match (pos, a.position().filter(|_| position_ok(a))) {
            (Some(p), Some(own)) => distance_km(own, p) <= f64::from(a.net_radius_km),
            _ => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use hamterm_aprs::stations::NET_PORT;
    use tokio::sync::broadcast;

    use super::super::aprs::testkit::*;
    use super::*;
    use crate::aprs_is::NetEvent;

    const EMG: &str = "!4751.00N/01309.60E>Fuss gebrochen !EMERGENCY!";
    const OK: &str = "!4751.00N/01309.60E>alles gut";
    const TEST: &str = "!4751.00N/01309.60E>!TESTALARM! Probe";

    /// Gemeldete Notfälle: (Schlüssel, Art, neu) bzw. `None` = Ende.
    fn seen(ev: &mut broadcast::Receiver<Event>) -> Vec<Option<AprsEmergency>> {
        std::iter::from_fn(|| ev.try_recv().ok())
            .filter_map(|e| match e {
                Event::AprsEmergency { alert } => Some(Some(alert)),
                Event::AprsEmergencyEnded { .. } => Some(None),
                _ => None,
            })
            .collect()
    }

    /// Kurzform: `!` neu, `.` weitere Aussendung, `t`/`T` Probe, `x` Ende.
    fn short(ev: &mut broadcast::Receiver<Event>) -> String {
        seen(ev)
            .iter()
            .map(|a| match a {
                None => 'x',
                Some(a) => match (a.kind, a.first) {
                    (EmergencyKind::Emergency, true) => '!',
                    (EmergencyKind::Emergency, false) => '.',
                    (EmergencyKind::Test, true) => 'T',
                    (EmergencyKind::Test, false) => 't',
                },
            })
            .collect()
    }

    async fn hear(t: &mut Tx, src: &str, info: &str) {
        // Über die Sperre des Dupe-Filters hinaus.
        run_in(&mut t.e, 60_000).await;
        rx(&mut t.e, P1, &aprs_frame(src, &["OE0XBB-10*"], info));
    }

    #[tokio::test(start_paused = true)]
    async fn first_reception_carries_everything_repeats_only_update() {
        let mut t = tx_engine();
        hear(&mut t, "OE0BBB-9", EMG).await;
        let got = seen(&mut t.ev);
        assert_eq!(got.len(), 1);
        let a = got[0].clone().unwrap();
        assert_eq!((a.key.as_str(), a.name.as_str()), ("OE0BBB-9", "OE0BBB-9"));
        assert_eq!(a.kind, EmergencyKind::Emergency);
        assert_eq!(a.sign, EmergencySign::Keyword);
        assert_eq!(a.text, "Fuss gebrochen !EMERGENCY!");
        assert!((a.pos.unwrap().lat - 47.85).abs() < 1e-6);
        assert_eq!((a.port, a.port_name.as_str()), (1, "Funk 1"));
        assert_eq!(a.via.as_deref(), Some("OE0XBB-10"));
        assert_eq!(a.local, "OE2WAO");
        assert!(a.first);
        hear(&mut t, "OE0BBB-9", EMG).await;
        assert_eq!(short(&mut t.ev), ".");
        hear(&mut t, "OE0BBB-9", OK).await;
        assert_eq!(short(&mut t.ev), "x");
        hear(&mut t, "OE0BBB-9", OK).await;
        assert_eq!(short(&mut t.ev), "");
        hear(&mut t, "OE0BBB-9", EMG).await;
        assert_eq!(short(&mut t.ev), "!");
    }

    #[tokio::test(start_paused = true)]
    async fn ignored_sender_neither_alarms_nor_keeps_one_running() {
        let mut t = tx_engine();
        hear(&mut t, "OE0BBB-9", EMG).await;
        assert_eq!(short(&mut t.ev), "!");
        ignore(&mut t.e, &["OE0BBB"]);
        assert_eq!(short(&mut t.ev), "x");
        hear(&mut t, "OE0BBB-9", EMG).await;
        hear(&mut t, "OE0BBB", ":OE2WAO   :Hilfe !EMERGENCY!").await;
        assert_eq!(short(&mut t.ev), "");
        ignore(&mut t.e, &[]);
        hear(&mut t, "OE0BBB-9", EMG).await;
        assert_eq!(short(&mut t.ev), "!");
    }

    #[tokio::test(start_paused = true)]
    async fn status_and_position_do_not_cancel_each_other() {
        let mut t = tx_engine();
        hear(&mut t, "OE0BBB-9", OK).await;
        hear(&mut t, "OE0BBB-9", ">!EMERGENCY! Hilfe").await;
        let a = seen(&mut t.ev).remove(0).unwrap();
        assert!(a.pos.is_some(), "letzte bekannte Position");
        hear(&mut t, "OE0BBB-9", OK).await;
        assert_eq!(short(&mut t.ev), "", "Position hebt den Status nicht auf");
        hear(&mut t, "OE0BBB-9", ">wieder da").await;
        assert_eq!(short(&mut t.ev), "x");
    }

    #[tokio::test(start_paused = true)]
    async fn test_alarm_can_turn_into_emergency() {
        let mut t = tx_engine();
        hear(&mut t, "OE0BBB-9", TEST).await;
        hear(&mut t, "OE0BBB-9", TEST).await;
        hear(&mut t, "OE0BBB-9", EMG).await;
        hear(&mut t, "OE0BBB-9", ">!TESTALARM! alter Status").await;
        assert_eq!(short(&mut t.ev), "Tt!");
    }

    #[tokio::test(start_paused = true)]
    async fn test_alarm_never_replaces_a_running_emergency() {
        let mut t = tx_engine();
        hear(&mut t, "OE0BBB-9", EMG).await;
        hear(&mut t, "OE0BBB-9", TEST).await;
        assert_eq!(short(&mut t.ev), "!", "Probe auf demselben Weg");
        hear(&mut t, "OE0BBB-9", EMG).await;
        assert_eq!(short(&mut t.ev), ".", "läuft unverändert weiter");
        hear(&mut t, "OE0BBB-9", OK).await;
        hear(&mut t, "OE0BBB-9", TEST).await;
        assert_eq!(short(&mut t.ev), "xT", "nach dem Ende zählt die Probe");
    }

    #[tokio::test(start_paused = true)]
    async fn net_cannot_end_an_emergency_heard_on_radio() {
        let mut t = tx_engine();
        t.e.settings.aprs.net_enabled = true;
        t.e.settings.aprs.net_radius_km = 50;
        let _net = fake_net(&mut t.e);
        t.e.aprs_start();
        net_up(&mut t.e, true);
        let line = |src: &str, info: &str| {
            NetEvent::Line(format!("{src}>APRS,TCPIP*:{info}").into_bytes())
        };
        hear(&mut t, "OE0BBB-9", EMG).await;
        feed(&mut t.e, line("OE0BBB-9", OK));
        assert_eq!(short(&mut t.ev), "!");
        hear(&mut t, "OE0BBB-9", OK).await;
        assert_eq!(short(&mut t.ev), "x", "Funk beendet");
        // Zuerst über NET, dann auch über Funk gehört: zählt als Funk.
        feed(&mut t.e, line("OE0CCC-9", EMG));
        hear(&mut t, "OE0CCC-9", EMG).await;
        feed(&mut t.e, line("OE0CCC-9", OK));
        assert_eq!(short(&mut t.ev), "!.");
        // Nur über NET gemeldet: NET beendet.
        feed(&mut t.e, line("OE0DDD-9", EMG));
        feed(&mut t.e, line("OE0DDD-9", OK));
        assert_eq!(short(&mut t.ev), "!x");
    }

    #[tokio::test(start_paused = true)]
    async fn only_the_reporting_station_ends_an_object() {
        let mut t = tx_engine();
        let gone = ";UNFALL A1_092345z4748.10N\\01302.69E!Pkw";
        let live = ";UNFALL A1*092345z4748.10N\\01302.69E!Pkw";
        hear(&mut t, "OE0AAA", live).await;
        // Wiederholt eine andere Station das Objekt, gehört es ihr damit nicht.
        hear(&mut t, "OE0CCC", live).await;
        hear(&mut t, "OE0CCC", gone).await;
        assert_eq!(short(&mut t.ev), "!.");
        hear(&mut t, "OE0AAA", gone).await;
        assert_eq!(short(&mut t.ev), "x");
        // Probe von einer, Notfall von einer anderen Station: Die Probe gibt
        // kein Recht, den Notfall zu beenden.
        let probe = ";UNFALL A1*092345z4748.10N/01302.69E>!TESTALARM!";
        hear(&mut t, "OE0CCC", probe).await;
        hear(&mut t, "OE0AAA", live).await;
        hear(&mut t, "OE0CCC", gone).await;
        assert_eq!(short(&mut t.ev), "T!");
        hear(&mut t, "OE0AAA", gone).await;
        assert_eq!(short(&mut t.ev), "x");
    }

    #[tokio::test(start_paused = true)]
    async fn stations_are_independent_and_objects_named() {
        let mut t = tx_engine();
        hear(&mut t, "OE0BBB-9", EMG).await;
        hear(
            &mut t,
            "OE0AAA",
            ";UNFALL A1*092345z4748.10N\\01302.69E!Pkw",
        )
        .await;
        let got = seen(&mut t.ev);
        let o = got[1].clone().unwrap();
        assert!(o.first);
        assert_eq!(
            (o.key.as_str(), o.name.as_str()),
            ("obj:UNFALL A1", "UNFALL A1")
        );
        assert_eq!(o.from, "OE0AAA");
        assert_eq!(o.sign, EmergencySign::Symbol);
        hear(
            &mut t,
            "OE0AAA",
            ";UNFALL A1_092345z4748.10N\\01302.69E!Pkw",
        )
        .await;
        assert_eq!(short(&mut t.ev), "x", "gelöschtes Objekt");
    }

    #[tokio::test(start_paused = true)]
    async fn after_six_silent_hours_it_is_a_new_emergency() {
        let mut t = tx_engine();
        hear(&mut t, "OE0BBB-9", EMG).await;
        run_in(&mut t.e, FORGET_MS - 120_000).await;
        hear(&mut t, "OE0BBB-9", EMG).await;
        run_in(&mut t.e, FORGET_MS).await;
        hear(&mut t, "OE0BBB-9", EMG).await;
        assert_eq!(short(&mut t.ev), "!.!");
    }

    #[tokio::test(start_paused = true)]
    async fn own_station_never_alarms() {
        let mut t = tx_engine();
        hear(&mut t, "OE2WAO", EMG).await;
        assert_eq!(short(&mut t.ev), "");
    }

    #[tokio::test(start_paused = true)]
    async fn net_only_inside_radius_but_radio_copy_always() {
        let mut t = tx_engine();
        t.e.settings.aprs.net_enabled = true;
        t.e.settings.aprs.net_radius_km = 50;
        let _net = fake_net(&mut t.e);
        t.e.aprs_start();
        net_up(&mut t.e, true);
        let far = "!4851.00N/01609.60E>!EMERGENCY! weit weg";
        let line = |src: &str, info: &str| {
            NetEvent::Line(format!("{src}>APRS,TCPIP*:{info}").into_bytes())
        };
        feed(&mut t.e, line("OE0AAA", far));
        feed(&mut t.e, line("OE0AAA", ">!EMERGENCY! Status"));
        feed(&mut t.e, line("OE0XBB", ">!EMERGENCY! ohne Position"));
        assert_eq!(short(&mut t.ev), "");
        feed(&mut t.e, line("OE0BBB-9", EMG));
        let a = seen(&mut t.ev).remove(0).unwrap();
        assert_eq!((a.port, a.port_name.as_str()), (NET_PORT, "NET"));
        assert_eq!(a.via, None);
        // Dieselbe Bake gleich danach über Funk: Dupe, aber trotzdem gewarnt.
        rx(&mut t.e, P1, &aprs_frame("OE0AAA", &[], far));
        assert_eq!(short(&mut t.ev), "!");
        // Ohne eigene Position lässt sich der Umkreis nicht prüfen.
        t.e.settings.aprs.lat = None;
        feed(&mut t.e, line("OE0CCC", EMG));
        assert_eq!(short(&mut t.ev), "");
    }

    #[tokio::test(start_paused = true)]
    async fn changed_text_alarms_again_but_numbers_and_gaps_do_not() {
        let mut t = tx_engine();
        let b = |c: &str| format!("!4751.00N/01309.60E>{c}");
        for (comment, want) in [
            ("!TESTALARM!", "T"),
            ("!TESTALARM!", "t"),
            ("!TESTALARM! Das ist eine Probe", "T"),
            ("!TESTALARM! Das ist eine Probe", "t"),
            ("!TESTALARM!", "T"),
            ("!TESTALARM! 13.8V", "T"),
            ("!TESTALARM! 13.6V", "t"),
            ("!TESTALARM! 13.6V|!!\"\"##|", "t"),
        ] {
            hear(&mut t, "OE0BBB-9", &b(comment)).await;
            assert_eq!(short(&mut t.ev), want, "{comment}");
        }
        // Notfallsymbol: nicht jede Bake trägt den Kommentar.
        let s = |c: &str| format!("!4751.00N\\01309.60E!{c}");
        for (comment, want) in [("Hilfe", "!"), ("", "."), ("Hilfe", "."), ("Bein", "!")] {
            hear(&mut t, "OE0AAA", &s(comment)).await;
            assert_eq!(short(&mut t.ev), want, "{comment}");
        }
    }

    #[tokio::test(start_paused = true)]
    async fn each_new_message_to_us_alarms_once() {
        let mut t = tx_engine();
        hear(&mut t, "OE0BBB-9", OK).await;
        hear(&mut t, "OE0BBB-9", ":OE2WAO   :!testalarm! Probe{6t}85").await;
        let a = seen(&mut t.ev).remove(0).unwrap();
        assert_eq!(
            (a.key.as_str(), a.kind, a.sign, a.first),
            (
                "OE0BBB-9",
                EmergencyKind::Test,
                EmergencySign::Message,
                true
            )
        );
        assert_eq!(a.text, "!testalarm! Probe");
        assert!(a.pos.is_some(), "letzte bekannte Position");
        assert_eq!(a.via.as_deref(), Some("OE0XBB-10"));
        hear(&mut t, "OE0BBB-9", ":OE2WAO   :!testalarm! Probe{6t}85").await;
        assert_eq!(short(&mut t.ev), "", "Wiederholung derselben Nachricht");
        hear(&mut t, "OE0BBB-9", ":OE2WAO   :!EM! Hilfe{6u}85").await;
        assert_eq!(short(&mut t.ev), "!");
        hear(&mut t, "OE0BBB-9", ":OE2WAO-7 :!EM! andere SSID{6v").await;
        assert_eq!(short(&mut t.ev), "!");
        // An andere, als Bulletin oder ohne Kennung: nichts.
        hear(&mut t, "OE0BBB-9", ":OE0AAA   :!EM! Hilfe{6w").await;
        hear(&mut t, "OE0BBB-9", ":BLN1     :!EM! Hilfe").await;
        hear(&mut t, "OE0BBB-9", ":OE2WAO   :alles gut{6x").await;
        hear(&mut t, "OE0BBB-9", OK).await;
        assert_eq!(short(&mut t.ev), "", "Bake hebt die Nachricht nicht auf");
    }

    #[tokio::test(start_paused = true)]
    async fn message_over_net_counts_without_position() {
        let mut t = tx_engine();
        t.e.settings.aprs.net_enabled = true;
        let _net = fake_net(&mut t.e);
        t.e.aprs_start();
        net_up(&mut t.e, true);
        feed(
            &mut t.e,
            NetEvent::Line(b"OE0CCC>APRS,TCPIP*::OE2WAO   :!TESTALARM!{1".to_vec()),
        );
        let a = seen(&mut t.ev).remove(0).unwrap();
        assert_eq!((a.port_name.as_str(), a.via, a.pos), ("NET", None, None));
    }

    #[tokio::test(start_paused = true)]
    async fn rebuild_from_storage_is_silent() {
        let mut t = tx_engine();
        hear(&mut t, "OE0BBB-9", EMG).await;
        let fake = t.fake.clone();
        let mut n = tx_engine();
        n.e.aprs.store = Some(Box::new(fake));
        n.e.aprs_start();
        assert!(n.e.aprs.table.get("OE0BBB-9").is_some());
        assert_eq!(short(&mut n.ev), "");
    }
}
