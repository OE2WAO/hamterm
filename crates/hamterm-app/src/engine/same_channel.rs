//! Mehrere Ports am selben Kanal.
//!
//! Hören zwei Ports dieselbe Frequenz (etwa Soundkarte und Handfunkgerät),
//! kommt jeder Frame zweimal an, eine Verbindung läuft aber nur über einen
//! Port. Der andere darf nicht dazwischenreden: Sein DM auf ein DISC ginge
//! gleichzeitig mit dem UA des richtigen Ports hinaus, und die Gegenstelle
//! hörte keines von beiden. Auf einen Anruf darf auch nur ein Port antworten.
//!
//! Gilt nur für Frames ohne laufende Sitzung am Port, auf den sie treffen.
//! Im Zweifel antwortet ein Port lieber: Schweigen könnte eine Station
//! aussperren, die auf einen zweiten Weg ausweicht.

use std::collections::{HashMap, VecDeque};

use hamterm_ax25::{Callsign, Control, Frame, LinkState};
use hamterm_transport::PortId;

use super::state::Engine;
use crate::settings::IncomingMatch;

/// So kurz nacheinander kommt dieselbe Aussendung an zwei Ports an. Kürzer als
/// jede Wiederholung einer Gegenstelle in Bezug auf denselben Port.
const COPY_MS: u64 = 2_000;
/// So lange nach dem letzten Frame gehört eine Gegenstelle noch zu ihrem Port
/// (Wiederholungen des DISC nach dem Ende).
const LINK_MS: u64 = 10 * 60 * 1000;
/// So lange nach der letzten Kopie gelten zwei Ports als am selben Kanal.
const PAIR_MS: u64 = 30 * 60 * 1000;
/// So viele Frames in Folge darf der zuständige Port überhören; dann gelten die
/// Ports nicht mehr als am selben Kanal, und der andere antwortet.
const MAX_MISSED: u8 = 2;
/// Obergrenze der gemerkten Frames.
const MAX_SEEN: usize = 256;

struct Seen {
    ms: u64,
    port: PortId,
    raw: Vec<u8>,
    /// Der Port hat den Frame selbst behandelt (nicht einem anderen überlassen).
    handled: bool,
}

/// Frames, die ein Port einem anderen überlassen hat.
#[derive(Default)]
struct Left {
    /// Letzter solcher Frame, den der andere Port noch nicht gehört hat, und
    /// seit wann er fehlt.
    waiting: Option<(Vec<u8>, u64)>,
    /// In Folge vom anderen Port überhört.
    missed: u8,
}

#[derive(Default)]
pub(super) struct SameChannel {
    seen: VecDeque<Seen>,
    /// Zwei Ports (kleinere Nummer zuerst) und Zeit der letzten Kopie.
    pairs: HashMap<(PortId, PortId), u64>,
    /// Port, über den zuletzt eine Verbindung lief: (eigenes, fremdes Rufzeichen).
    links: HashMap<(Callsign, Callsign), (PortId, u64)>,
    /// (schweigender Port, zuständiger Port).
    left: HashMap<(PortId, PortId), Left>,
}

fn pair(a: PortId, b: PortId) -> (PortId, PortId) {
    if a.0 < b.0 {
        (a, b)
    } else {
        (b, a)
    }
}

impl SameChannel {
    /// Jeder empfangene Frame: erkennt Ports, die dasselbe hören. UI-Frames
    /// (`ui`) beweisen das nicht: Knoten senden dieselbe Bake auf allen Wegen.
    pub fn heard(&mut self, port: PortId, raw: &[u8], ui: bool, now: u64) {
        for ((_, other), l) in &mut self.left {
            if *other == port && l.waiting.as_ref().is_some_and(|(w, _)| w == raw) {
                *l = Left::default();
            }
        }
        while self
            .seen
            .front()
            .is_some_and(|s| s.ms + COPY_MS < now || self.seen.len() >= MAX_SEEN)
        {
            self.seen.pop_front();
        }
        let copies = self.seen.iter().filter(|s| s.port != port && s.raw == raw);
        for s in copies.filter(|_| !ui) {
            self.pairs.insert(pair(port, s.port), now);
        }
        self.seen.push_back(Seen {
            ms: now,
            port,
            raw: raw.to_vec(),
            handled: true,
        });
    }

    /// Frame einer laufenden Verbindung.
    pub fn linked(&mut self, local: &Callsign, remote: &Callsign, port: PortId, now: u64) {
        self.links.retain(|_, (_, ms)| *ms + LINK_MS >= now);
        self.links
            .insert((local.clone(), remote.clone()), (port, now));
    }

    /// `port` überlässt den zuletzt gehörten Frame `raw` dem Port `other`.
    /// `false`: `other` hört offenbar nichts mehr, `port` soll selbst antworten.
    fn leave_to(&mut self, port: PortId, other: PortId, raw: &[u8], now: u64) -> bool {
        let heard = self
            .seen
            .iter()
            .any(|s| s.port == other && s.raw == raw && s.ms + COPY_MS >= now);
        let l = self.left.entry((port, other)).or_default();
        if heard {
            *l = Left::default();
        } else {
            let mut since = now;
            if let Some((_, ms)) = l.waiting.take() {
                if ms + COPY_MS < now {
                    l.missed += 1;
                } else {
                    since = ms;
                }
            }
            if l.missed >= MAX_MISSED {
                self.left.remove(&(port, other));
                self.pairs.remove(&pair(port, other));
                return false;
            }
            l.waiting = Some((raw.to_vec(), since));
        }
        if let Some(s) = self.seen.back_mut() {
            s.handled = false;
        }
        true
    }

    fn shares(&self, a: PortId, b: PortId, now: u64) -> bool {
        self.pairs
            .get(&pair(a, b))
            .is_some_and(|ms| ms + PAIR_MS >= now)
    }
}

impl Engine {
    /// Frame ohne Sitzung an `port`: ein anderer Port, der ihn beantwortet
    /// (dann schweigt `port`). `None`: `port` ist selbst zuständig.
    pub(super) fn other_port_answers(
        &mut self,
        port: PortId,
        frame: &Frame,
        raw: &[u8],
        now: u64,
    ) -> Option<PortId> {
        let (local, remote) = (&frame.addr.dest, &frame.addr.src);
        let call = matches!(frame.control, Control::SABM { .. });
        let up = |p: PortId| p != port && self.ports.get(&p).is_some_and(|x| x.up);
        let answers = |p: PortId| {
            up(p)
                && matches!(
                    self.settings.match_incoming(local, p),
                    IncomingMatch::Ours { .. }
                )
        };
        // Nur Ports, die nachweislich dasselbe hören: Auf einem getrennten
        // Weg (HAMNET und Funk) meint die Station wirklich diesen Port.
        let twin = |p: PortId| up(p) && self.same_channel.shares(port, p, now);
        // Verbindung läuft an einem anderen Port.
        let live = self
            .sessions
            .values()
            .filter(|s| {
                s.link.state() != LinkState::Disconnected
                    && s.link.local() == local
                    && s.link.remote() == remote
            })
            .map(|s| s.port)
            .find(|p| twin(*p));
        // Verbindung lief zuletzt an einem anderen Port (wiederholtes DISC).
        let last = || {
            let (p, ms) = self
                .same_channel
                .links
                .get(&(local.clone(), remote.clone()))?;
            (!call && twin(*p) && *ms + LINK_MS >= now).then_some(*p)
        };
        // Dieselbe Aussendung hat ein anderer Port gerade schon behandelt.
        let copy = || {
            self.same_channel
                .seen
                .iter()
                .find(|s| s.handled && s.raw == raw && s.ms + COPY_MS >= now && answers(s.port))
                .map(|s| s.port)
        };
        let other = live.or_else(last).or_else(copy)?;
        self.same_channel
            .leave_to(port, other, raw, now)
            .then_some(other)
    }
}
