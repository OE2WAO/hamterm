//! Automatische Antworten auf APRS-Anfragen (`hamterm_aprs::query`).
//!
//! Gerichtete Anfragen (Nachricht an genau unser Rufzeichen) beantwortet
//! hamterm sofort auf dem Empfangsweg, wenn der Schalter „Anfragen
//! beantworten“ an ist und dort gesendet werden darf (wie beim ack);
//! beantwortbare Anfragen erscheinen nicht im Verlauf, alle anderen bleiben
//! gewöhnliche Nachrichten. Antworten tragen keine Nummer und werden nicht
//! wiederholt. Die allgemeine Anfrage `?APRS?` gilt nur über Funk; die Bake
//! folgt nach 3–15 s Zufallswartezeit, damit nicht alle gleichzeitig senden.
//! Eine angehaltene Bake gilt auch hier: Dann nennt hamterm die Position
//! nicht. Bremse: dieselbe gerichtete Anfrage derselben Station höchstens
//! alle zehn Sekunden (`?APRS?` an alle einmal je Minute), insgesamt
//! höchstens zehn Antworten in einer Minute.

use std::collections::{BTreeMap, HashMap, VecDeque};

use hamterm_aprs::query::{self, Area, Query};
use hamterm_aprs::stations::{StationKind, Via, NET_PORT};
use hamterm_aprs::{encode, tnc2, Body, Packet};
use hamterm_transport::PortId;

use super::aprs::{wall_now, AprsTx};
use super::state::Engine;

/// Mindestabstand derselben gerichteten Anfrage derselben Station (ms).
/// Wortgleiche Pakete hält davor schon der Dupe-Filter 30 s lang auf.
const SAME_GAP_MS: u64 = 10_000;
/// Dasselbe für `?APRS?` an alle über Funk (ms).
const GENERAL_GAP_MS: u64 = 60_000;
/// Höchstens so viele Antworten …
const ANSWERS_MAX: usize = 10;
/// … in dieser Zeit (ms).
const ANSWERS_WINDOW_MS: u64 = 60_000;
/// Wartezeit vor der Antwort auf `?APRS?` (ms).
const GENERAL_MIN_MS: u64 = 3_000;
const GENERAL_MAX_MS: u64 = 15_000;
/// Längster Text einer Nachricht.
const TEXT_MAX: usize = 67;

/// Laufzeitzustand der Antworten.
#[derive(Default)]
pub(super) struct AprsQueryRun {
    /// Letzte Antwort je Station und Anfrage (`None` = `?APRS?`), Engine-Zeit.
    last: HashMap<(String, Option<Query>), u64>,
    /// Zeitpunkte der letzten Antworten, älteste zuerst.
    answers: VecDeque<u64>,
    /// Geplante Antworten auf `?APRS?` je Funkport.
    pending: BTreeMap<u32, u64>,
}

impl AprsQueryRun {
    /// Darf diese Anfrage jetzt beantwortet werden? Zählt sie dann mit.
    fn allow(&mut self, now: u64, src: &str, query: Option<&Query>) -> bool {
        self.last.retain(|(_, q), t| {
            let gap = if q.is_some() {
                SAME_GAP_MS
            } else {
                GENERAL_GAP_MS
            };
            now < *t + gap
        });
        while self
            .answers
            .front()
            .is_some_and(|t| now >= *t + ANSWERS_WINDOW_MS)
        {
            self.answers.pop_front();
        }
        let key = (src.to_string(), query.cloned());
        if self.answers.len() >= ANSWERS_MAX || self.last.contains_key(&key) {
            return false;
        }
        self.last.insert(key, now);
        self.answers.push_back(now);
        true
    }
}

/// Alter in Minuten, ab zwei Stunden in Stunden.
fn age(now_ms: i64, then_ms: i64) -> String {
    let min = (now_ms - then_ms).max(0) / 60_000;
    if min < 120 {
        format!("{min} min ago")
    } else {
        format!("{} h ago", min / 60)
    }
}

impl Engine {
    /// Einrichtung, wenn auf dem Weg `from` jetzt geantwortet werden darf:
    /// Schalter an, NET bereit bzw. Funkport mit „APRS senden“ und bereit.
    fn aprs_query_tx(&self, from: u32) -> Option<AprsTx> {
        let a = &self.settings.aprs;
        if !a.enabled || !a.answer_queries || self.restoring {
            return None;
        }
        let tx = self.aprs_setup().ok()?;
        let port = PortId(from);
        let ready = if from == NET_PORT {
            self.aprs_net_ready()
        } else {
            tx.ports.contains(&port) && self.port_ready(port).is_ok()
        };
        ready.then_some(tx)
    }

    /// Text einer Nachricht an uns als Anfrage, die sich auf dem Weg `from`
    /// beantworten lässt; sonst bleibt sie eine gewöhnliche Nachricht.
    pub(super) fn aprs_query_of(&self, from: u32, text: &str) -> Option<Query> {
        let q = query::directed(text)?;
        self.aprs_query_tx(from)?;
        (q != Query::Position || !self.aprs_beacon_paused()).then_some(q)
    }

    /// Gerichtete Anfrage aus `pkt` beantworten (außer die Bremse greift).
    pub(super) fn aprs_query_answer(&mut self, from: u32, pkt: &Packet, q: &Query) {
        let Some(tx) = self.aprs_query_tx(from) else {
            return;
        };
        let to = pkt.src.to_ascii_uppercase();
        let now = self.now_ms();
        if !self.aprs.queries.allow(now, &to, Some(q)) {
            return;
        }
        let text = match q {
            Query::Position => {
                // Die Bake sieht der Fragende nur auf der Karte, und über NET nur,
                // wenn sie zu seinem Filter passt: dazu eine Nachricht an ihn.
                if let Some((tx, info)) = self.aprs_beacon_info() {
                    self.aprs_query_send(&tx, from, &info);
                }
                let Some(pos) = self.settings.aprs.position() else {
                    return;
                };
                encode::position_text(pos)
            }
            Query::Status => {
                // Wie bei der Position: Status für alle und Nachricht an ihn.
                let comment = self.aprs_comment(&tx);
                let status = format!("hamterm {} {comment}", env!("CARGO_PKG_VERSION"));
                let status = status.trim_end();
                self.aprs_query_send(&tx, from, &format!(">{status}"));
                status.to_string()
            }
            Query::Messages => match self.aprs_msgs_due_peer(&to) {
                (0, 0) => "No messages".to_string(),
                // Nicht „keine“ behaupten, wenn noch etwas liegt.
                (0, held) => format!("Messages on hold: {held}"),
                // Die Nachrichten selbst sind die Antwort.
                _ => return,
            },
            Query::Path => {
                let way = tnc2(&pkt.src, &pkt.dest, &pkt.path, b"");
                format!("PATH= {}", way.trim_end_matches(':'))
            }
            Query::Directs => self.aprs_directs(&tx),
            Query::Heard(call) => self.aprs_heard(call),
            Query::Objects => self.aprs_objects_answer(),
            Query::Version => format!("hamterm {}", env!("CARGO_PKG_VERSION")),
            Query::Weather => "No weather service active".to_string(),
            Query::Igate => "No IGate service active".to_string(),
        };
        self.aprs_query_send(&tx, from, &encode::message(&to, &text, None, None));
    }

    fn aprs_query_send(&mut self, tx: &AprsTx, from: u32, info: &str) {
        if from == NET_PORT {
            self.aprs_transmit_net(tx, info);
        } else {
            self.aprs_transmit(tx, &[PortId(from)], info);
        }
    }

    /// Kürzlich direkt über Funk gehörte Stationen, neueste zuerst, nur
    /// ganze Rufzeichen.
    fn aprs_directs(&self, tx: &AprsTx) -> String {
        let (now, own) = (wall_now(), tx.from.to_string());
        let table = &self.aprs.table;
        let mut calls: Vec<(i64, &str)> = table
            .all()
            .filter(|s| {
                s.kind == StationKind::Station
                    && s.via == Via::Direct
                    && s.key != own
                    && table.rf_recent(&s.key, now)
            })
            .filter_map(|s| Some((s.last_rf_ms?, s.key.as_str())))
            .collect();
        calls.sort_by_key(|(ms, _)| std::cmp::Reverse(*ms));
        let mut out = "Directs=".to_string();
        if calls.is_empty() {
            out.push_str(" none");
        }
        for (_, c) in calls {
            if out.len() + 1 + c.len() > TEXT_MAX {
                break;
            }
            out.push(' ');
            out.push_str(c);
        }
        out
    }

    fn aprs_heard(&self, call: &str) -> String {
        let now = wall_now();
        let ways: Vec<String> = self
            .aprs
            .table
            .get(call)
            .map(|s| [("RF", s.last_rf_ms), ("NET", s.last_net_ms)])
            .into_iter()
            .flatten()
            .filter_map(|(way, ms)| Some(format!("{way} {}", age(now, ms?))))
            .collect();
        if ways.is_empty() {
            format!("{call} not heard")
        } else {
            format!("{call} heard: {}", ways.join(", "))
        }
    }

    /// Allgemeine Anfrage `?APRS?` über Funk: Bake nach zufälliger
    /// Wartezeit, wenn wir im angefragten Gebiet liegen. Über NET fragt sie
    /// niemand sinnvoll (die Position liegt am Server).
    pub(super) fn aprs_query_general(&mut self, from: u32, pkt: &Packet) {
        use rand::Rng;
        let Body::Other { raw } = &pkt.body else {
            return;
        };
        let Some(area) = query::general(raw) else {
            return;
        };
        if from == NET_PORT || pkt.third_party || !self.aprs_general_ok(from, Some(area)) {
            return;
        }
        let now = self.now_ms();
        if self.aprs.queries.pending.contains_key(&from)
            || !self.aprs.queries.allow(now, &pkt.src, None)
        {
            return;
        }
        let wait = rand::thread_rng().gen_range(GENERAL_MIN_MS..=GENERAL_MAX_MS);
        self.aprs.queries.pending.insert(from, now + wait);
    }

    /// Darf `?APRS?` auf Port `from` (noch) beantwortet werden?
    fn aprs_general_ok(&self, from: u32, area: Option<Area>) -> bool {
        self.aprs_query_tx(from).is_some()
            && !self.aprs_beacon_paused()
            && self
                .settings
                .aprs
                .position()
                .is_some_and(|p| area.is_none_or(|a| a.contains(p)))
    }

    pub(super) fn aprs_queries_deadline(&self) -> Option<u64> {
        self.aprs.queries.pending.values().copied().min()
    }

    /// Fällige Antworten auf `?APRS?` senden (wenn es noch erlaubt ist).
    pub(super) fn aprs_queries_tick(&mut self, now: u64) {
        let due: Vec<u32> = self
            .aprs
            .queries
            .pending
            .iter()
            .filter(|(_, at)| **at <= now)
            .map(|(p, _)| *p)
            .collect();
        for port in due {
            self.aprs.queries.pending.remove(&port);
            if !self.aprs_general_ok(port, None) {
                continue;
            }
            if let Some((tx, info)) = self.aprs_beacon_info() {
                self.aprs_query_send(&tx, port, &info);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use tokio::sync::broadcast;

    use hamterm_aprs::stations::NET_PORT;
    use hamterm_aprs::{parse, PathHop};

    use super::super::aprs::testkit::*;
    use super::super::state::Engine;
    use super::super::Event;
    use crate::aprs_is::NetEvent;

    const POS: &str = "=4748.10N/01302.69E-hamterm";

    /// Anfrage von OE2ABC an uns über Funk (Port 1).
    fn ask(e: &mut Engine, text: &str) {
        rx(
            e,
            P1,
            &aprs_frame(
                "OE2ABC",
                &["OE2XZR-10*", "WIDE2-1"],
                &format!(":OE2WAO   :{text}"),
            ),
        );
    }

    /// Infofelder der gesendeten Frames (alle von uns mit Pfad).
    fn infos(wire: &mut tokio::sync::mpsc::Receiver<Vec<u8>>) -> Vec<String> {
        sent(wire)
            .iter()
            .map(|s| {
                s.strip_prefix("OE2WAO>APHMTM,WIDE2-1:")
                    .unwrap()
                    .to_string()
            })
            .collect()
    }

    fn to_abc(text: &str) -> String {
        format!(":OE2ABC   :{text}")
    }

    /// Gespeicherte und gemeldete Nachrichten.
    fn shown(t: &mut Tx) -> (usize, usize) {
        let ev = events(&mut t.ev);
        (t.fake.msgs.lock().unwrap().len(), ev)
    }

    fn events(ev: &mut broadcast::Receiver<Event>) -> usize {
        std::iter::from_fn(|| ev.try_recv().ok())
            .filter(|e| matches!(e, Event::AprsMessage { .. }))
            .count()
    }

    /// Station vor `ago_min` Minuten gehört.
    fn heard(e: &mut Engine, call: &str, digi: Option<&str>, port: u32, ago_min: i64) {
        let path: Vec<PathHop> = digi
            .iter()
            .map(|d| PathHop {
                call: d.to_string(),
                repeated: true,
            })
            .collect();
        let pkt = parse(call, "APRS", &path, pos_info("48.10").as_bytes());
        let now = chrono::Utc::now().timestamp_millis();
        e.aprs
            .table
            .apply(&pkt, port, now - ago_min * 60_000 - 1_000);
    }

    #[tokio::test(start_paused = true)]
    async fn position_query_acked_answered_and_hidden() {
        let mut t = tx_engine();
        ask(&mut t.e, "?APRSP{7");
        // Position als Bake für alle, dazu als Nachricht an den Fragenden.
        assert_eq!(
            infos(&mut t.wire1),
            [
                to_abc("ack7"),
                POS.to_string(),
                to_abc("4748.10N/01302.69E")
            ]
        );
        assert!(sent(&mut t.wire2).is_empty());
        assert_eq!(shown(&mut t), (0, 0));
    }

    #[tokio::test(start_paused = true)]
    async fn status_path_and_objects() {
        let mut t = tx_engine();
        ask(&mut t.e, "?APRSS");
        ask(&mut t.e, "?APRST");
        ask(&mut t.e, "?APRSO");
        let version = env!("CARGO_PKG_VERSION");
        assert_eq!(
            infos(&mut t.wire1),
            [
                // Status für alle, dazu als Nachricht an den Fragenden.
                format!(">hamterm {version} hamterm"),
                to_abc(&format!("hamterm {version} hamterm")),
                to_abc("PATH= OE2ABC>APRS,OE2XZR-10*,WIDE2-1"),
                to_abc("No objects"),
            ]
        );
        assert_eq!(shown(&mut t), (0, 0));
    }

    #[tokio::test(start_paused = true)]
    async fn version_query_answered_as_message() {
        let mut t = tx_engine();
        ask(&mut t.e, "?VER{6r}");
        let version = env!("CARGO_PKG_VERSION");
        assert_eq!(
            infos(&mut t.wire1),
            [to_abc("ack6r"), to_abc(&format!("hamterm {version}"))]
        );
        assert_eq!(shown(&mut t), (0, 0));
        // Andere Schreibweise, dieselbe Anfrage: Bremse greift.
        ask(&mut t.e, "?APRSV");
        assert!(infos(&mut t.wire1).is_empty());
    }

    #[tokio::test(start_paused = true)]
    async fn directs_lists_only_recent_direct_rf_stations() {
        let mut t = tx_engine();
        ask(&mut t.e, "?APRSD");
        assert_eq!(infos(&mut t.wire1), [to_abc("Directs= none")]);
        heard(&mut t.e, "OE5AAA", None, P1.0, 20);
        heard(&mut t.e, "OE5BBB-9", None, P1.0, 5);
        heard(&mut t.e, "OE5DIG", Some("OE2XZR-10"), P1.0, 1);
        heard(&mut t.e, "OE5NET", None, NET_PORT, 1);
        heard(&mut t.e, "OE5OLD", None, P1.0, 40);
        heard(&mut t.e, "OE2WAO", None, P1.0, 1);
        run_in(&mut t.e, 61_000).await;
        ask(&mut t.e, "?APRSD");
        assert_eq!(infos(&mut t.wire1), [to_abc("Directs= OE5BBB-9 OE5AAA")]);
    }

    #[tokio::test(start_paused = true)]
    async fn directs_never_cut_a_callsign() {
        let mut t = tx_engine();
        for i in 0..20 {
            heard(
                &mut t.e,
                &format!("OE5A{}{}-10", char::from(b'A' + i), "B"),
                None,
                P1.0,
                1,
            );
        }
        ask(&mut t.e, "?APRSD");
        let got = infos(&mut t.wire1).remove(0);
        let list = got.strip_prefix(":OE2ABC   :Directs= ").unwrap();
        assert!(got.len() - 11 <= 67, "{got}");
        // 8 + 5 · 10 = 58 Zeichen; ein sechstes passt nicht mehr.
        assert_eq!(list.split(' ').count(), 5);
        assert!(
            list.split(' ').all(|c| c.len() == 9 && c.ends_with("-10")),
            "{got}"
        );
    }

    #[tokio::test(start_paused = true)]
    async fn heard_query_names_way_and_age() {
        let mut t = tx_engine();
        heard(&mut t.e, "OE5XYZ-9", None, P1.0, 12);
        heard(&mut t.e, "OE5XYZ-9", None, NET_PORT, 3);
        heard(&mut t.e, "OE5NET", None, NET_PORT, 180);
        ask(&mut t.e, "?APRSH oe5xyz-9");
        ask(&mut t.e, "?APRSH OE5NET");
        ask(&mut t.e, "?APRSH OE9ZZZ");
        assert_eq!(
            infos(&mut t.wire1),
            [
                to_abc("OE5XYZ-9 heard: RF 12 min ago, NET 3 min ago"),
                to_abc("OE5NET heard: NET 3 h ago"),
                to_abc("OE9ZZZ not heard"),
            ]
        );
    }

    #[tokio::test(start_paused = true)]
    async fn messages_query_repeats_only_open_ones_to_asker() {
        let mut t = tx_engine();
        t.e.aprs_start();
        t.e.aprs_beacon_pause(true);
        t.e.aprs_send("OE2ABC", "offen").unwrap();
        t.e.aprs_send("OE5XYZ", "andere").unwrap();
        // Nach vier Versuchen steht der nächste erst nach 225 s an.
        for _ in 0..26 {
            run_in(&mut t.e, 5_000).await;
        }
        assert_eq!(infos(&mut t.wire1).len(), 8);
        ask(&mut t.e, "Hallo");
        run_in(&mut t.e, 5_000).await;
        assert!(infos(&mut t.wire1).is_empty());
        ask(&mut t.e, "?APRSM");
        run_in(&mut t.e, 5_000).await;
        let got = infos(&mut t.wire1);
        assert_eq!(got.len(), 1, "{got:?}");
        assert!(got[0].starts_with(":OE2ABC   :offen{"), "{got:?}");
    }

    #[tokio::test(start_paused = true)]
    async fn messages_query_without_open_ones_says_so() {
        let mut t = tx_engine();
        t.e.aprs_start();
        t.e.aprs_beacon_pause(true);
        // Eine Nachricht an jemand anderen geht den Fragenden nichts an.
        t.e.aprs_send("OE5XYZ", "andere").unwrap();
        run_in(&mut t.e, 1_000).await;
        infos(&mut t.wire1);
        ask(&mut t.e, "?APRSM{4");
        assert_eq!(infos(&mut t.wire1), [to_abc("ack4"), to_abc("No messages")]);
        assert_eq!(shown(&mut t).0, 1, "Anfrage nicht im Verlauf");
        // Angehalten: nicht senden, aber auch nicht „keine“ behaupten.
        t.e.aprs_send("OE2ABC", "offen").unwrap();
        let id = t.fake.msgs.lock().unwrap().last().unwrap().id;
        t.e.aprs_msg_action(id, super::super::aprs_msg::AprsMsgAction::Pause)
            .unwrap();
        run_in(&mut t.e, 11_000).await;
        infos(&mut t.wire1);
        ask(&mut t.e, "?APRSM{5");
        assert_eq!(
            infos(&mut t.wire1),
            [to_abc("ack5"), to_abc("Messages on hold: 1")]
        );
    }

    #[tokio::test(start_paused = true)]
    async fn weather_and_igate_queries_answered_as_not_active() {
        let mut t = tx_engine();
        ask(&mut t.e, "?WX?{1");
        ask(&mut t.e, "?igate?{2");
        assert_eq!(
            infos(&mut t.wire1),
            [
                to_abc("ack1"),
                to_abc("No weather service active"),
                to_abc("ack2"),
                to_abc("No IGate service active"),
            ]
        );
        assert_eq!(shown(&mut t), (0, 0));
        // Andere Schreibweise, dieselbe Anfrage: Bremse greift.
        ask(&mut t.e, "?WX");
        ask(&mut t.e, "?IGATE");
        assert!(infos(&mut t.wire1).is_empty());
        // An alle gerichtet: niemand antwortet mit „nicht aktiv“.
        rx(&mut t.e, P1, &aprs_frame("OE2ABC", &[], "?WX?"));
        rx(&mut t.e, P1, &aprs_frame("OE2ABC", &[], "?IGATE?"));
        run_in(&mut t.e, 20_000).await;
        assert!(infos(&mut t.wire1).is_empty());
    }

    #[tokio::test(start_paused = true)]
    async fn same_query_every_ten_seconds_but_always_acked() {
        let mut t = tx_engine();
        ask(&mut t.e, "?APRSO{1");
        ask(&mut t.e, "?APRSO{2");
        assert_eq!(
            infos(&mut t.wire1),
            [to_abc("ack1"), to_abc("No objects"), to_abc("ack2")]
        );
        assert_eq!(shown(&mut t), (0, 0), "auch gebremst nicht im Verlauf");
        run_in(&mut t.e, 9_900).await;
        ask(&mut t.e, "?APRSO{8");
        assert_eq!(infos(&mut t.wire1), [to_abc("ack8")]);
        run_in(&mut t.e, 100).await;
        ask(&mut t.e, "?APRSO{3");
        assert_eq!(infos(&mut t.wire1), [to_abc("ack3"), to_abc("No objects")]);
    }

    #[tokio::test(start_paused = true)]
    async fn at_most_ten_answers_a_minute() {
        let mut t = tx_engine();
        for i in 0..12 {
            ask(&mut t.e, &format!("?APRSH OE5A{}", char::from(b'A' + i)));
        }
        assert_eq!(infos(&mut t.wire1).len(), 10);
        run_in(&mut t.e, 60_000).await;
        ask(&mut t.e, "?APRSO");
        assert_eq!(infos(&mut t.wire1).len(), 1);
    }

    #[tokio::test(start_paused = true)]
    async fn stays_message_when_not_answerable() {
        // Schalter aus.
        let mut t = tx_engine();
        t.e.settings.aprs.answer_queries = false;
        ask(&mut t.e, "?APRSP");
        assert!(sent(&mut t.wire1).is_empty());
        assert_eq!(shown(&mut t), (1, 1));
        // Port ohne „APRS senden“.
        let mut t = tx_engine();
        rx(
            &mut t.e,
            P2,
            &aprs_frame("OE2ABC", &[], ":OE2WAO   :?APRSP"),
        );
        assert!(sent(&mut t.wire1).is_empty() && sent(&mut t.wire2).is_empty());
        assert_eq!(shown(&mut t), (1, 1));
        // Bake angehalten: keine Position, anderes schon.
        let mut t = tx_engine();
        t.e.aprs_beacon_pause(true);
        ask(&mut t.e, "?APRSP");
        ask(&mut t.e, "?APRSO");
        assert_eq!(infos(&mut t.wire1), [to_abc("No objects")]);
        assert_eq!(shown(&mut t), (1, 1));
        // Unbekannte Anfrage und andere SSID.
        let mut t = tx_engine();
        ask(&mut t.e, "?CPU");
        rx(
            &mut t.e,
            P1,
            &aprs_frame("OE2ABC", &[], ":OE2WAO-7 :?APRSP"),
        );
        assert!(sent(&mut t.wire1).is_empty());
        assert_eq!(shown(&mut t), (2, 2));
    }

    #[tokio::test(start_paused = true)]
    async fn net_query_answered_over_net_only() {
        for verified in [true, false] {
            let mut t = tx_engine();
            t.e.settings.aprs.net_enabled = true;
            let spawned = fake_net(&mut t.e);
            t.e.aprs_start();
            net_up(&mut t.e, verified);
            net_lines(&spawned, 0);
            let line = b"OE2ABC>APRS,TCPIP*,qAC,T2TEST::OE2WAO   :?APRST".to_vec();
            feed(&mut t.e, NetEvent::Line(line));
            assert!(sent(&mut t.wire1).is_empty());
            let got = net_lines(&spawned, 0);
            if verified {
                assert_eq!(got.len(), 1);
                assert!(
                    got[0].contains("::OE2ABC   :PATH= OE2ABC>APRS,TCPIP*,qAC,T2TEST"),
                    "{got:?}"
                );
                assert_eq!(shown(&mut t), (0, 0));
            } else {
                assert!(got.is_empty());
                assert_eq!(shown(&mut t), (1, 1));
            }
        }
    }

    #[tokio::test(start_paused = true)]
    async fn general_query_answered_after_random_wait() {
        let mut t = tx_engine();
        rx(&mut t.e, P1, &aprs_frame("OE2ABC", &[], "?APRS?"));
        run_in(&mut t.e, 2_900).await;
        assert!(sent(&mut t.wire1).is_empty());
        let due = t.e.aprs_deadline().expect("Antwort geplant");
        run_to(&mut t.e, due).await;
        assert_eq!(infos(&mut t.wire1), [POS]);
        run_in(&mut t.e, 30_000).await;
        assert!(sent(&mut t.wire1).is_empty(), "nur einmal");
        // An alle über Funk: weiter höchstens einmal je Minute und Station.
        rx(&mut t.e, P1, &aprs_frame("OE2ABC", &[], "?APRS? "));
        assert_eq!(t.e.aprs_queries_deadline(), None);
        run_in(&mut t.e, 30_000).await;
        rx(&mut t.e, P1, &aprs_frame("OE2ABC", &[], "?APRS?"));
        assert!(t.e.aprs_queries_deadline().is_some());
    }

    #[tokio::test(start_paused = true)]
    async fn general_query_only_in_area_over_rf_and_allowed() {
        let mut t = tx_engine();
        rx(
            &mut t.e,
            P1,
            &aprs_frame("OE2ABC", &[], "?APRS? 48.20,16.37,0050"),
        );
        rx(
            &mut t.e,
            P2,
            &aprs_frame("OE2ABC", &[], "?APRS? 47.80,13.04,0060"),
        );
        run_in(&mut t.e, 20_000).await;
        assert!(sent(&mut t.wire1).is_empty() && sent(&mut t.wire2).is_empty());
        rx(
            &mut t.e,
            P1,
            &aprs_frame("OE2ABC", &[], "?APRS? 47.80,13.04,0050"),
        );
        run_in(&mut t.e, 20_000).await;
        assert_eq!(infos(&mut t.wire1), [POS]);
        // Während der Wartezeit abgeschaltet: nichts mehr senden.
        let mut t = tx_engine();
        rx(&mut t.e, P1, &aprs_frame("OE2ABC", &[], "?APRS?"));
        t.e.settings.aprs.answer_queries = false;
        run_in(&mut t.e, 20_000).await;
        assert!(sent(&mut t.wire1).is_empty());
        // Über NET nie.
        let mut t = tx_engine();
        t.e.settings.aprs.net_enabled = true;
        let _spawned = fake_net(&mut t.e);
        t.e.aprs_start();
        net_up(&mut t.e, true);
        feed(
            &mut t.e,
            NetEvent::Line(b"OE2ABC>APRS,TCPIP*:?APRS?".to_vec()),
        );
        assert_eq!(t.e.aprs_queries_deadline(), None);
    }
}
