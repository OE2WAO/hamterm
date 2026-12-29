//! Warteschlange für ausgehende APRS-Nachrichten mit Wiederholungen bis zur Quittung.
//!
//! Nachbau des Verfahrens aus aprsmap/aprsdecode (dxlAPRS, Christian Rabler OE5DXL),
//! GPL-2.0-or-later.

use crate::encode::msg_number;
use serde::{Deserialize, Serialize};

/// Wartezeit nach dem ersten Versuch in Sekunden.
pub const RETRY_FIRST_S: i64 = 15;
/// Größte Wartezeit zwischen zwei Versuchen in Sekunden.
pub const RETRY_MAX_S: i64 = 3600;
/// Höchstzahl der Versuche.
pub const MAX_TRIES: u8 = 20;
/// Mindestabstand zwischen zwei Aussendungen in Sekunden.
pub const MIN_GAP_S: i64 = 10;

/// Letzte gültige Nachrichtennummer ("zz").
const NUMBER_MAX: u32 = 3843;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OutState {
    Queued,
    Waiting,
    Acked,
    Rejected,
    GaveUp,
    Paused,
    /// Ohne Nummer gesendet (Anfrage): keine Quittung zu erwarten
    Sent,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct OutMsg {
    pub id: i64,
    pub to: String,
    pub text: String,
    /// `None`: Anfrage, geht einmal ohne Quittung hinaus.
    pub number: Option<String>,
    pub tries: u8,
    pub last_tx_ms: Option<i64>,
    pub state: OutState,
    pub heard: bool,
}

/// Auftrag zum Senden eines Versuchs.
#[derive(Clone, Debug, PartialEq)]
pub struct SendOrder {
    pub id: i64,
    pub to: String,
    pub text: String,
    pub number: Option<String>,
}

#[derive(Debug)]
pub struct MessageQueue {
    msgs: Vec<OutMsg>,
    next: u32,
    last_send_ms: Option<i64>,
}

/// Wartezeit nach Versuch `tries` in Millisekunden: `min(15·2^(n−1), 3600)` s.
fn wait_ms(tries: u8) -> i64 {
    let shift = u32::from(tries.max(1) - 1).min(10);
    (RETRY_FIRST_S << shift).min(RETRY_MAX_S) * 1000
}

fn is_open(m: &OutMsg) -> bool {
    matches!(m.state, OutState::Queued | OutState::Waiting)
}

impl MessageQueue {
    /// `first_number` wird auf 1..=3843 begrenzt.
    pub fn new(first_number: u32) -> Self {
        Self {
            msgs: Vec::new(),
            next: first_number.clamp(1, NUMBER_MAX),
            last_send_ms: None,
        }
    }

    /// Nächste Nachrichtennummer; nach "zz" folgt "01", nie "00".
    pub fn next_number(&mut self) -> String {
        let n = self.next;
        self.next = if n >= NUMBER_MAX { 1 } else { n + 1 };
        msg_number(n)
    }

    /// Nachricht einreihen; `false`, wenn die `id` schon vorhanden ist (dann ignoriert).
    pub fn push(&mut self, m: OutMsg) -> bool {
        if self.msgs.iter().any(|x| x.id == m.id) {
            return false;
        }
        self.msgs.push(m);
        true
    }

    /// Zeitpunkt, ab dem die Nachricht (ohne Mindestabstand) wieder fällig ist.
    fn due_at(m: &OutMsg) -> i64 {
        match (m.state, m.last_tx_ms) {
            (OutState::Waiting, Some(t)) => t + wait_ms(m.tries),
            _ => 0,
        }
    }

    /// Indizes der laufenden Nachrichten: je Gegenstation nur die älteste
    /// offene; Anfragen (ohne Nummer) warten nicht auf fremde Quittungen.
    fn candidates(&self) -> Vec<usize> {
        let mut peers: Vec<String> = Vec::new();
        let mut out = Vec::new();
        for (i, m) in self.msgs.iter().enumerate() {
            if !is_open(m) {
                continue;
            }
            if m.number.is_none() {
                out.push(i);
                continue;
            }
            let peer = m.to.to_ascii_uppercase();
            if peers.contains(&peer) {
                continue;
            }
            peers.push(peer);
            out.push(i);
        }
        out
    }

    /// Eine fällige Aussendung (höchstens eine); setzt `tries`, `last_tx_ms`, `state`.
    pub fn due(&mut self, now_ms: i64) -> Option<SendOrder> {
        self.due_if(now_ms, |_| true)
    }

    /// Wie `due`, aber nur an Gegenstationen, für die `can_send(to)` gilt;
    /// die übrigen bleiben unverändert (kein Versuch verbraucht).
    pub fn due_if(
        &mut self,
        now_ms: i64,
        mut can_send: impl FnMut(&str) -> bool,
    ) -> Option<SendOrder> {
        for m in &mut self.msgs {
            if m.state == OutState::Queued && m.tries >= MAX_TRIES {
                // Versuchsgrenze erreicht: nie automatisch weitersenden
                m.state = if m.last_tx_ms.is_some() {
                    OutState::Waiting
                } else {
                    OutState::GaveUp
                };
            }
            if m.state == OutState::Waiting && m.tries >= MAX_TRIES && now_ms >= Self::due_at(m) {
                m.state = OutState::GaveUp;
            }
        }
        if let Some(t) = self.last_send_ms {
            if now_ms < t + MIN_GAP_S * 1000 {
                return None;
            }
        }
        let idx = self.candidates().into_iter().find(|&i| {
            let m = &self.msgs[i];
            m.tries < MAX_TRIES && now_ms >= Self::due_at(m) && can_send(&m.to)
        })?;
        let m = &mut self.msgs[idx];
        m.tries = m.tries.saturating_add(1);
        m.last_tx_ms = Some(now_ms);
        m.state = if m.number.is_some() {
            OutState::Waiting
        } else {
            OutState::Sent
        };
        self.last_send_ms = Some(now_ms);
        Some(SendOrder {
            id: m.id,
            to: m.to.clone(),
            text: m.text.clone(),
            number: m.number.clone(),
        })
    }

    /// Nächster Zeitpunkt, zu dem `due` etwas tun könnte (Aussendung oder Aufgeben).
    pub fn next_deadline(&self) -> Option<i64> {
        let gap = self.last_send_ms.map(|t| t + MIN_GAP_S * 1000);
        let mut best: Option<i64> = None;
        let mut consider = |t: i64| best = Some(best.map_or(t, |b| b.min(t)));
        for m in &self.msgs {
            if is_open(m) && m.tries >= MAX_TRIES {
                consider(if m.last_tx_ms.is_some() {
                    Self::due_at(m)
                } else {
                    0
                });
            }
        }
        for i in self.candidates() {
            let m = &self.msgs[i];
            if m.tries >= MAX_TRIES {
                continue;
            }
            let t = Self::due_at(m);
            consider(gap.map_or(t, |g| t.max(g)));
        }
        best
    }

    /// Quittung (`rejected` = Ablehnung) einer Gegenstation; liefert die geänderte `id`.
    pub fn on_ack(&mut self, from: &str, number: &str, rejected: bool) -> Option<i64> {
        let m = self.msgs.iter_mut().find(|m| {
            m.number.as_deref() == Some(number)
                && m.to.eq_ignore_ascii_case(from)
                && matches!(
                    m.state,
                    OutState::Queued | OutState::Waiting | OutState::Paused
                )
        })?;
        m.state = if rejected {
            OutState::Rejected
        } else {
            OutState::Acked
        };
        Some(m.id)
    }

    /// Gegenstation wurde gehört: der zweite Versuch wird einmalig sofort fällig.
    pub fn on_heard(&mut self, from: &str) {
        for m in &mut self.msgs {
            if m.to.eq_ignore_ascii_case(from)
                && m.state == OutState::Waiting
                && m.tries == 1
                && !m.heard
            {
                m.heard = true;
                m.state = OutState::Queued;
            }
        }
    }

    pub fn pause(&mut self, id: i64) {
        if let Some(m) = self.msgs.iter_mut().find(|m| m.id == id && is_open(m)) {
            m.state = OutState::Paused;
        }
    }

    /// Pausierte Nachricht fortsetzen: ohne bisherigen Versuch sofort fällig (`Queued`),
    /// sonst zurück in `Waiting` mit dem normalen Zeitplan ab `last_tx_ms`.
    pub fn resume(&mut self, id: i64) {
        if let Some(m) = self
            .msgs
            .iter_mut()
            .find(|m| m.id == id && m.state == OutState::Paused)
        {
            m.state = if m.tries == 0 || m.last_tx_ms.is_none() {
                OutState::Queued
            } else {
                OutState::Waiting
            };
        }
    }

    /// "Jetzt erneut": sofort fällig. Bei aufgegebenen Nachrichten oder erreichter
    /// Versuchsgrenze beginnt ein neuer Zyklus (`tries = 0`); nur durch diese Nutzeraktion.
    pub fn kick(&mut self, id: i64) {
        if let Some(m) = self.msgs.iter_mut().find(|m| m.id == id) {
            match m.state {
                OutState::Queued | OutState::Waiting | OutState::Paused | OutState::GaveUp => {
                    if m.state == OutState::GaveUp || m.tries >= MAX_TRIES {
                        m.tries = 0;
                    }
                    m.state = OutState::Queued;
                }
                OutState::Acked | OutState::Rejected | OutState::Sent => {}
            }
        }
    }

    /// Anfrage `?APRSM` der Gegenstation: wartende Nachrichten an sie sofort
    /// fällig. Anders als `kick` zählt das als gewöhnlicher Versuch: eine
    /// fremde Station kann die Versuchsgrenze nicht aufheben, und
    /// angehaltene oder aufgegebene Nachrichten bleiben liegen.
    pub fn make_due(&mut self, peer: &str) {
        for m in &mut self.msgs {
            if m.state == OutState::Waiting
                && m.tries < MAX_TRIES
                && m.to.eq_ignore_ascii_case(peer)
            {
                m.state = OutState::Queued;
            }
        }
    }

    /// Unquittierte Nachrichten an `peer`: (gehen noch von selbst hinaus,
    /// liegen angehalten oder nach allen Versuchen). Eigene Anfragen zählen
    /// nicht.
    pub fn pending(&self, peer: &str) -> (usize, usize) {
        let (mut open, mut held) = (0, 0);
        for m in &self.msgs {
            if m.number.is_none() || !m.to.eq_ignore_ascii_case(peer) {
                continue;
            }
            match m.state {
                OutState::Queued | OutState::Waiting if m.tries < MAX_TRIES => open += 1,
                OutState::Queued | OutState::Waiting | OutState::Paused | OutState::GaveUp => {
                    held += 1;
                }
                OutState::Acked | OutState::Rejected | OutState::Sent => {}
            }
        }
        (open, held)
    }

    pub fn discard(&mut self, id: i64) {
        self.msgs.retain(|m| m.id != id);
    }

    pub fn get(&self, id: i64) -> Option<&OutMsg> {
        self.msgs.iter().find(|m| m.id == id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn msg(id: i64, to: &str, number: &str) -> OutMsg {
        OutMsg {
            id,
            to: to.to_string(),
            text: "Hallo".to_string(),
            number: Some(number.to_string()),
            tries: 0,
            last_tx_ms: None,
            state: OutState::Queued,
            heard: false,
        }
    }

    fn s(sec: i64) -> i64 {
        sec * 1000
    }

    #[test]
    fn due_if_skips_blocked_peer_without_using_a_try() {
        let mut q = MessageQueue::new(1);
        q.push(msg(1, "OE5XYZ-9", "01"));
        q.push(msg(2, "OE2ABC", "02"));
        let mut asked = Vec::new();
        let o = q
            .due_if(0, |to| {
                asked.push(to.to_string());
                to != "OE5XYZ-9"
            })
            .expect("fällig");
        assert_eq!(o.id, 2);
        assert_eq!(asked, ["OE5XYZ-9", "OE2ABC"]);
        let m = q.get(1).unwrap();
        assert_eq!(
            (m.tries, m.state, m.last_tx_ms),
            (0, OutState::Queued, None)
        );
        // Niemand darf: nichts fällig, nichts verändert.
        assert!(q.due_if(s(20), |_| false).is_none());
        assert_eq!(q.get(1).unwrap().tries, 0);
        assert_eq!(q.due(s(20)).map(|o| o.id), Some(1));
    }

    #[test]
    fn make_due_never_lifts_try_limit() {
        let mut q = MessageQueue::new(1);
        q.push(msg(1, "OE2ABC", "01"));
        q.push(msg(2, "OE5XYZ", "02"));
        q.push(msg(3, "OE2ABC", "03"));
        q.pause(3);
        assert_eq!(q.pending("oe2abc"), (1, 1));
        assert_eq!(q.pending("OE9ZZZ"), (0, 0));
        let mut t = 0;
        let mut sent = 0;
        for _ in 0..40 {
            q.make_due("oe2abc");
            if q.due_if(s(t), |to| to == "OE2ABC").is_some() {
                sent += 1;
            }
            t += 60;
        }
        assert_eq!(sent, i32::from(MAX_TRIES));
        assert_eq!(q.get(1).unwrap().tries, MAX_TRIES);
        assert_eq!(q.get(3).unwrap().state, OutState::Paused);
        assert_eq!(q.get(2).unwrap().tries, 0);
        assert_eq!(q.pending("OE2ABC"), (0, 2));
        // Nach der letzten Wartezeit gilt die Nachricht als aufgegeben.
        t += RETRY_MAX_S;
        q.make_due("OE2ABC");
        assert!(q.due_if(s(t), |to| to == "OE2ABC").is_none());
        assert_eq!(q.get(1).unwrap().state, OutState::GaveUp);
        q.make_due("OE2ABC");
        assert_eq!(q.get(1).unwrap().state, OutState::GaveUp);
    }

    #[test]
    fn queue_retry_schedule() {
        let mut q = MessageQueue::new(1);
        q.push(msg(1, "OE2ABC-7", "01"));
        let times = [0, 15, 45, 105, 225, 465, 945, 1905, 3825, 7425];
        for (n, &t) in times.iter().enumerate() {
            assert_eq!(q.next_deadline(), Some(s(t)));
            if n > 0 {
                assert!(q.due(s(t) - 1000).is_none(), "zu früh bei {t}");
            }
            let o = q.due(s(t)).expect("fällig");
            assert_eq!(o.id, 1);
            assert_eq!(q.get(1).unwrap().tries as usize, n + 1);
        }
        let mut t = 7425;
        for n in 11..=20u8 {
            t += 3600;
            assert!(q.due(s(t) - 1000).is_none());
            assert!(q.due(s(t)).is_some());
            assert_eq!(q.get(1).unwrap().tries, n);
        }
        assert_eq!(t, 43_425);
        assert_eq!(q.next_deadline(), Some(s(47_025)));
        assert!(q.due(s(47_024)).is_none());
        assert_eq!(q.get(1).unwrap().state, OutState::Waiting);
        assert!(q.due(s(47_025)).is_none());
        assert_eq!(q.get(1).unwrap().state, OutState::GaveUp);
        assert!(q.due(s(100_000)).is_none());
        assert_eq!(q.get(1).unwrap().tries, 20);
        assert_eq!(q.next_deadline(), None);
    }

    #[test]
    fn queue_one_open_per_peer() {
        let mut q = MessageQueue::new(1);
        q.push(msg(1, "OE2ABC-7", "01"));
        q.push(msg(2, "OE2ABC-7", "02"));
        q.push(msg(3, "OE2XYZ", "03"));
        assert_eq!(q.due(0).unwrap().id, 1);
        assert!(q.due(s(5)).is_none());
        assert_eq!(q.due(s(10)).unwrap().id, 3);
        assert!(q.due(s(12)).is_none());
        assert_eq!(q.on_ack("OE2ABC-7", "01", false), Some(1));
        assert_eq!(q.due(s(20)).unwrap().id, 2);
    }

    #[test]
    fn queue_ack_rej() {
        let mut q = MessageQueue::new(1);
        q.push(msg(1, "OE2ABC-7", "01"));
        q.push(msg(2, "OE2XYZ", "02"));
        q.due(0);
        assert_eq!(q.on_ack("OE2ABC-7", "99", false), None);
        assert_eq!(q.on_ack("OE2ABC-7", "01", false), Some(1));
        assert_eq!(q.get(1).unwrap().state, OutState::Acked);
        assert_eq!(q.on_ack("OE2XYZ", "02", true), Some(2));
        assert_eq!(q.get(2).unwrap().state, OutState::Rejected);
        assert_eq!(q.on_ack("OE2XYZ", "02", true), None);
    }

    #[test]
    fn queue_heard_kicks_once() {
        let mut q = MessageQueue::new(1);
        q.push(msg(1, "OE2ABC-7", "01"));
        q.due(0).unwrap();
        q.on_heard("OE2ABC-7");
        assert!(q.due(s(5)).is_none());
        assert!(q.due(s(10)).is_some());
        assert_eq!(q.get(1).unwrap().tries, 2);
        q.on_heard("OE2ABC-7");
        assert!(q.due(s(39)).is_none());
        assert!(q.due(s(40)).is_some());
        assert_eq!(q.get(1).unwrap().tries, 3);
    }

    #[test]
    fn queue_pause_resume_kick_discard() {
        let mut q = MessageQueue::new(1);
        q.push(msg(1, "OE2ABC-7", "01"));
        q.push(msg(2, "OE2ABC-7", "02"));
        q.pause(1);
        assert_eq!(q.get(1).unwrap().state, OutState::Paused);
        assert_eq!(q.due(0).unwrap().id, 2);
        q.resume(1);
        assert_eq!(q.get(1).unwrap().state, OutState::Queued);
        assert_eq!(q.due(s(10)).unwrap().id, 1);
        assert!(q.due(s(11)).is_none());
        q.kick(1);
        assert_eq!(q.due(s(20)).unwrap().id, 1);
        q.discard(1);
        assert!(q.get(1).is_none());
        assert_eq!(q.get(2).unwrap().id, 2);
    }

    #[test]
    fn kick_at_max_tries_starts_new_cycle() {
        let mut q = MessageQueue::new(1);
        q.push(msg(1, "OE2ABC-7", "01"));
        let mut t = 0;
        for _ in 0..MAX_TRIES {
            assert!(q.due(s(t)).is_some());
            t += 3600;
        }
        assert_eq!(q.get(1).unwrap().tries, MAX_TRIES);
        q.kick(1);
        assert_eq!(q.get(1).unwrap().tries, 0);
        assert!(q.due(s(t)).is_some());
        assert_eq!(q.get(1).unwrap().tries, 1);
    }

    #[test]
    fn no_21st_try_without_kick() {
        let mut q = MessageQueue::new(1);
        let mut m = msg(1, "OE2ABC-7", "01");
        m.tries = MAX_TRIES;
        m.last_tx_ms = Some(0);
        m.state = OutState::Queued;
        q.push(m);
        assert!(q.due(s(100_000)).is_none());
        assert_eq!(q.get(1).unwrap().tries, MAX_TRIES);
        assert_eq!(q.get(1).unwrap().state, OutState::GaveUp);
    }

    #[test]
    fn resume_with_tries_follows_schedule() {
        let mut q = MessageQueue::new(1);
        q.push(msg(1, "OE2ABC-7", "01"));
        let mut t = 0;
        for _ in 0..5 {
            assert!(q.due(s(t)).is_some());
            t = q.next_deadline().unwrap() / 1000;
        }
        // 5 Versuche, letzter bei 225 s, nächster bei 465 s
        q.pause(1);
        q.resume(1);
        assert_eq!(q.get(1).unwrap().state, OutState::Waiting);
        assert!(q.due(s(464)).is_none());
        assert!(q.due(s(465)).is_some());
    }

    #[test]
    fn many_kicks_never_overflow() {
        let mut q = MessageQueue::new(1);
        q.push(msg(1, "OE2ABC-7", "01"));
        let mut sends_since_kick = 0;
        for i in 0..300i64 {
            q.kick(1);
            sends_since_kick = 0;
            for j in 0..40i64 {
                if q.due(s(i * 1_000_000 + j * 3600)).is_some() {
                    sends_since_kick += 1;
                }
            }
            assert!(sends_since_kick <= MAX_TRIES as i32);
            assert!(q.get(1).unwrap().tries <= MAX_TRIES);
        }
        assert_eq!(sends_since_kick, MAX_TRIES as i32);
    }

    #[test]
    fn push_duplicate_id_rejected() {
        let mut q = MessageQueue::new(1);
        assert!(q.push(msg(1, "A", "01")));
        assert!(!q.push(msg(1, "B", "02")));
        assert_eq!(q.get(1).unwrap().to, "A");
    }

    #[test]
    fn number_sequence() {
        let mut q = MessageQueue::new(61);
        assert_eq!(q.next_number(), "0z");
        assert_eq!(q.next_number(), "10");
        let mut q = MessageQueue::new(3843);
        assert_eq!(q.next_number(), "zz");
        assert_eq!(q.next_number(), "01");
        let mut q = MessageQueue::new(0);
        assert_eq!(q.next_number(), "01");
    }
}
