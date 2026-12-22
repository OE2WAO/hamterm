//! TRACE: fremde Verbindungen aus dem Funkverkehr als Unterhaltung lesen.
//!
//! Der Kern kennt keine I/O: Er bekommt jeden Frame (gesendet und empfangen)
//! und setzt je beobachtetem Stationspaar den Text der I-Frames in Reihenfolge
//! der Folgenummer N(S) zusammen. Wiederholungen (Go-back-N nach REJ) werden
//! verworfen, Frames außer der Reihe aufgehoben, bis die Lücke davor gefüllt
//! ist. Bestätigt die Gegenstation (N(R)) einen Frame, der hier nie ankam,
//! wird er nicht mehr wiederholt: Die Spur meldet die Lücke und liest weiter. Im hamterm-Modus zählen nur Textstücke und Chat-Blöcke (deren
//! Klartext liefert `monitor_chat`); andere Blöcke werden übersprungen, auch
//! wenn sie über mehrere Frames reichen. Ein Nachlauf der letzten Frames
//! erlaubt, eine Spur nachträglich zu starten und den bisherigen Verlauf zu
//! sehen.

use std::collections::{HashMap, VecDeque};

use hamterm_ax25::{Control, Frame};
use hamterm_transport::PortId;
use serde::{Deserialize, Serialize};

use crate::hmode::frame::{BlockDecoder, Piece, CH_CHAT};
use crate::monitor_chat::Plain;
use crate::text;

pub type TraceId = u32;
/// So viele Frames bleiben im Nachlauf, ältere fallen heraus.
pub const TRACE_HISTORY: usize = 5000;
/// So viele Frames außer der Reihe, dann gilt die Folge als verloren.
const RESYNC_AFTER: u32 = 8;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TraceSys {
    Start,
    Connect,
    Disconnect,
    Gap,
    PackedMissing,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum TraceItem {
    Text {
        time_ms: u64,
        from: String,
        text: String,
    },
    Sys {
        time_ms: u64,
        sys: TraceSys,
        from: Option<String>,
    },
}

/// Ein Frame im Nachlauf.
struct Hist {
    time_ms: u64,
    port: PortId,
    src: String,
    dst: String,
    control: Control,
    info: Vec<u8>,
    plain: Option<Plain>,
}

/// Ein Frame außer der Reihe, aufgehoben bis die Lücke davor gefüllt ist.
struct Held {
    time_ms: u64,
    info: Vec<u8>,
    plain: Option<Plain>,
}

/// Zustand einer Richtung.
#[derive(Default)]
struct Dir {
    expect: Option<u8>,
    /// Zuletzt von der Gegenstation bestätigt (N(R)): alles davor kam dort an.
    acked: Option<u8>,
    off_seq: u32,
    /// Frames außer der Reihe je N(S).
    held: [Option<Held>; 8],
    /// Zerlegt den Datenstrom in Text und hamterm-Blöcke (nur Frames in Folge).
    dec: BlockDecoder,
    /// Übernommene Nutzdaten je N(S): gleiche Wiederholungen (Digipeater)
    /// zählen nicht als „außer der Reihe“.
    seen: [Option<Vec<u8>>; 8],
    /// „Gepackt, Verlauf fehlt“ schon gemeldet.
    missing_reported: bool,
}

struct Trace {
    port: PortId,
    a: String,
    b: String,
    /// Richtung `a -> b` und `b -> a`.
    dirs: [Dir; 2],
    /// Letzter Eintrag, wenn er `Connect`/`Disconnect` war (gegen Wiederholungen).
    last_sys: Option<(TraceSys, Option<String>)>,
}

impl Trace {
    fn new(port: PortId, a: &str, b: &str) -> Trace {
        Trace {
            port,
            a: a.to_string(),
            b: b.to_string(),
            dirs: Default::default(),
            last_sys: None,
        }
    }

    fn matches(&self, port: PortId, src: &str, dst: &str) -> bool {
        self.port == port && ((self.a == src && self.b == dst) || (self.a == dst && self.b == src))
    }

    fn push_sys(
        &mut self,
        out: &mut Vec<TraceItem>,
        time_ms: u64,
        sys: TraceSys,
        from: Option<String>,
        dedupe: bool,
    ) {
        if dedupe && self.last_sys == Some((sys, from.clone())) {
            return;
        }
        self.last_sys = dedupe.then(|| (sys, from.clone()));
        out.push(TraceItem::Sys { time_ms, sys, from });
    }

    fn feed(
        &mut self,
        time_ms: u64,
        src: &str,
        control: Control,
        info: &[u8],
        plain: Option<&Plain>,
    ) -> Vec<TraceItem> {
        let mut out = Vec::new();
        let d = usize::from(self.a != src);
        match control {
            Control::SABM { .. } | Control::SABME { .. } => {
                self.reset_dirs();
                self.push_sys(
                    &mut out,
                    time_ms,
                    TraceSys::Connect,
                    Some(src.to_string()),
                    true,
                );
            }
            Control::UA { .. } | Control::DM { .. } => self.reset_dirs(),
            Control::DISC { .. } => {
                self.reset_dirs();
                self.push_sys(
                    &mut out,
                    time_ms,
                    TraceSys::Disconnect,
                    Some(src.to_string()),
                    true,
                );
            }
            Control::I { ns, nr, .. } => {
                self.ack(&mut out, time_ms, d, nr);
                // hamterm_ax25 kennt nur einbytige Steuerfelder: immer Modulo 8.
                let ns = ns & 7;
                let dir = &mut self.dirs[d];
                if let Some(e) = dir.expect {
                    if e != ns {
                        if dir.seen[usize::from(ns)].as_deref() == Some(info) {
                            // Gleiche Wiederholung (z. B. über Digipeater): verwerfen.
                            return out;
                        }
                        dir.off_seq += 1;
                        dir.held[usize::from(ns)] = Some(Held {
                            time_ms,
                            info: info.to_vec(),
                            plain: plain.cloned(),
                        });
                        if dir.off_seq > RESYNC_AFTER {
                            // Ohne Bestätigung der Gegenstation: Folge gilt als verloren.
                            self.skip_gap(&mut out, time_ms, d, ns);
                        }
                        return out;
                    }
                }
                self.take(&mut out, time_ms, d, ns, info, plain);
                self.drain(&mut out, d);
            }
            Control::RR { nr, .. } | Control::RNR { nr, .. } | Control::REJ { nr, .. } => {
                self.ack(&mut out, time_ms, d, nr);
            }
            _ => {}
        }
        out
    }

    /// Frame in Folge übernehmen: Folgenummer weiter, Text ausgeben.
    fn take(
        &mut self,
        out: &mut Vec<TraceItem>,
        time_ms: u64,
        d: usize,
        ns: u8,
        info: &[u8],
        plain: Option<&Plain>,
    ) {
        let dir = &mut self.dirs[d];
        dir.expect = Some((ns + 1) & 7);
        dir.off_seq = 0;
        dir.seen[usize::from(ns)] = Some(info.to_vec());
        dir.held[usize::from(ns)] = None;
        let pieces = dir.dec.push(info, 0);
        let from = if d == 0 {
            self.a.clone()
        } else {
            self.b.clone()
        };
        let chat = match plain {
            Some(Plain::Text(t)) => {
                self.dirs[d].missing_reported = false;
                Some(t.as_str())
            }
            Some(Plain::Missing) => {
                if !self.dirs[d].missing_reported {
                    self.dirs[d].missing_reported = true;
                    self.push_sys(
                        out,
                        time_ms,
                        TraceSys::PackedMissing,
                        Some(from.clone()),
                        false,
                    );
                }
                None
            }
            None => None,
        };
        // Textstücke in Reihenfolge, der Chat-Klartext (von
        // `monitor_chat`) an der Stelle des ersten gepackten
        // Chat-Blocks; andere Blöcke fallen weg.
        let mut text = String::new();
        let mut chat = chat;
        for piece in pieces {
            match piece {
                Piece::Text(t) => text.push_str(&text::decode_rx(&t)),
                // Ungepackter Chat-Text (Art 0).
                Piece::Block(b) if (b.channel, b.kind) == (CH_CHAT, 0) => {
                    text.push_str(&text::decode_rx(&b.payload));
                }
                Piece::Block(b) if b.channel == CH_CHAT => {
                    if let Some(c) = chat.take() {
                        text.push_str(c);
                    }
                }
                Piece::Block(_) => {}
            }
        }
        if let Some(c) = chat {
            text.push_str(c);
        }
        if !text.is_empty() {
            self.last_sys = None;
            out.push(TraceItem::Text {
                time_ms,
                from,
                text,
            });
        }
    }

    /// Aufgehobene Frames übernehmen, solange sie an der Reihe sind.
    fn drain(&mut self, out: &mut Vec<TraceItem>, d: usize) {
        while let Some(e) = self.dirs[d].expect {
            let Some(h) = self.dirs[d].held[usize::from(e)].take() else {
                break;
            };
            self.take(out, h.time_ms, d, e, &h.info, h.plain.as_ref());
        }
    }

    /// Lücke melden und beim ersten aufgehobenen Frame danach weiterlesen
    /// (spätestens bei `limit`).
    fn skip_gap(&mut self, out: &mut Vec<TraceItem>, time_ms: u64, d: usize, limit: u8) {
        let dir = &mut self.dirs[d];
        let Some(e) = dir.expect else {
            return;
        };
        let mut start = limit & 7;
        for k in 1..8u8 {
            let s = (e + k) & 7;
            if s == start || dir.held[usize::from(s)].is_some() {
                start = s;
                break;
            }
        }
        dir.expect = Some(start);
        dir.off_seq = 0;
        dir.dec = BlockDecoder::new();
        dir.seen = Default::default();
        self.push_sys(out, time_ms, TraceSys::Gap, None, false);
        self.drain(out, d);
    }

    /// N(R) von Station `d`: bestätigt die Frames der Gegenrichtung. Liegt
    /// ein dort bestätigter Frame noch vor der erwarteten Folgenummer, kam er
    /// hier nie an und wird auch nicht wiederholt: Lücke.
    fn ack(&mut self, out: &mut Vec<TraceItem>, time_ms: u64, d: usize, nr: u8) {
        let o = 1 - d;
        let nr = nr & 7;
        let dir = &mut self.dirs[o];
        let (Some(e), Some(last)) = (dir.expect, dir.acked) else {
            dir.acked = Some(nr);
            return;
        };
        let seen = e.wrapping_sub(last) & 7;
        let k = nr.wrapping_sub(last) & 7;
        if k <= seen {
            dir.acked = Some(nr);
            return;
        }
        // Weiter als gesendet sein kann (alte Wiederholung über Digipeater): übergehen.
        let mut reach = seen + 1;
        for (s, h) in dir.held.iter().enumerate() {
            if h.is_some() {
                reach = reach.max(((s as u8).wrapping_sub(last) & 7) + 1);
            }
        }
        if k > reach {
            return;
        }
        dir.acked = Some(nr);
        self.skip_gap(out, time_ms, o, nr);
    }

    fn reset_dirs(&mut self) {
        for d in &mut self.dirs {
            *d = Dir {
                expect: Some(0),
                acked: Some(0),
                ..Dir::default()
            };
        }
    }
}

/// Alle Spuren und der Nachlauf.
pub struct TraceWatch {
    history: VecDeque<Hist>,
    traces: HashMap<TraceId, Trace>,
    next_id: TraceId,
}

impl Default for TraceWatch {
    fn default() -> Self {
        Self::new()
    }
}

impl TraceWatch {
    pub fn new() -> Self {
        TraceWatch {
            history: VecDeque::new(),
            traces: HashMap::new(),
            next_id: 1,
        }
    }

    /// Jeden Frame (Tx und Rx) melden; liefert neue Einträge je betroffener Spur.
    pub fn observe(
        &mut self,
        time_ms: u64,
        port: PortId,
        frame: &Frame,
        plain: Option<&Plain>,
    ) -> Vec<(TraceId, Vec<TraceItem>)> {
        let src = frame.addr.src.to_string();
        let dst = frame.addr.dest.to_string();
        if matches!(
            frame.control,
            Control::I { .. }
                | Control::RR { .. }
                | Control::RNR { .. }
                | Control::REJ { .. }
                | Control::SABM { .. }
                | Control::SABME { .. }
                | Control::UA { .. }
                | Control::DISC { .. }
                | Control::DM { .. }
        ) {
            if self.history.len() >= TRACE_HISTORY {
                self.history.pop_front();
            }
            self.history.push_back(Hist {
                time_ms,
                port,
                src: src.clone(),
                dst: dst.clone(),
                control: frame.control,
                info: frame.info.clone(),
                plain: plain.cloned(),
            });
        }
        let mut ids: Vec<TraceId> = self
            .traces
            .iter()
            .filter(|(_, t)| t.matches(port, &src, &dst))
            .map(|(id, _)| *id)
            .collect();
        ids.sort_unstable();
        let mut res = Vec::new();
        for id in ids {
            if let Some(t) = self.traces.get_mut(&id) {
                let items = t.feed(time_ms, &src, frame.control, &frame.info, plain);
                if !items.is_empty() {
                    res.push((id, items));
                }
            }
        }
        res
    }

    /// Neue Spur für (port, {a, b}); liefert Kennung und den Nachlauf als Einträge.
    pub fn start(
        &mut self,
        now_ms: u64,
        port: PortId,
        a: &str,
        b: &str,
    ) -> (TraceId, Vec<TraceItem>) {
        let mut t = Trace::new(port, a, b);
        let pair: Vec<&Hist> = self
            .history
            .iter()
            .filter(|h| t.matches(h.port, &h.src, &h.dst))
            .collect();
        let first_ms = pair.first().map_or(now_ms, |h| h.time_ms);
        let caller = pair
            .iter()
            .rev()
            .find(|h| matches!(h.control, Control::SABM { .. } | Control::SABME { .. }))
            .map_or(a, |h| h.src.as_str())
            .to_string();
        let mut items = vec![TraceItem::Sys {
            time_ms: first_ms,
            sys: TraceSys::Start,
            from: Some(caller),
        }];
        for h in pair {
            items.extend(t.feed(h.time_ms, &h.src, h.control, &h.info, h.plain.as_ref()));
        }
        let id = self.next_id;
        self.next_id += 1;
        self.traces.insert(id, t);
        (id, items)
    }

    /// Spur entfernen; false, wenn unbekannt.
    pub fn stop(&mut self, id: TraceId) -> bool {
        self.traces.remove(&id).is_some()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hmode::frame::{encode, Block, CH_FILE};
    use crate::hmode::zchat::{ChatZ, Packed};
    use crate::monitor_chat::ChatWatch;
    use hamterm_ax25::{Address, Callsign};

    const P1: PortId = PortId(1);
    const P2: PortId = PortId(2);
    const A: &str = "OE1ABC";
    const B: &str = "OE3XYZ";

    fn fr(src: &str, dst: &str, control: Control, info: &[u8]) -> Frame {
        Frame {
            addr: Address {
                dest: Callsign::parse(dst).unwrap(),
                src: Callsign::parse(src).unwrap(),
                digis: Vec::new(),
                command: true,
            },
            control,
            pid: Some(0xF0),
            info: info.to_vec(),
        }
    }
    fn i(ns: u8) -> Control {
        Control::I {
            ns,
            nr: 0,
            p: false,
        }
    }
    fn sabm() -> Control {
        Control::SABM { p: true }
    }
    fn feed(w: &mut TraceWatch, t: u64, src: &str, dst: &str, c: Control, info: &[u8]) {
        w.observe(t, P1, &fr(src, dst, c, info), None);
    }
    fn text(time_ms: u64, from: &str, t: &str) -> TraceItem {
        TraceItem::Text {
            time_ms,
            from: from.into(),
            text: t.into(),
        }
    }
    fn sys(time_ms: u64, sys: TraceSys, from: Option<&str>) -> TraceItem {
        TraceItem::Sys {
            time_ms,
            sys,
            from: from.map(Into::into),
        }
    }
    /// Spur vorab starten, Frames melden, alle Einträge einsammeln.
    fn collect(frames: &[(&str, &str, Control, &str)]) -> Vec<TraceItem> {
        let mut w = TraceWatch::new();
        let (id, mut all) = w.start(0, P1, A, B);
        for (n, (s, d, c, info)) in frames.iter().enumerate() {
            for (tid, items) in w.observe(n as u64 + 1, P1, &fr(s, d, *c, info.as_bytes()), None) {
                assert_eq!(tid, id);
                all.extend(items);
            }
        }
        all.remove(0);
        all
    }
    fn texts(items: &[TraceItem]) -> Vec<&str> {
        items
            .iter()
            .filter_map(|i| match i {
                TraceItem::Text { text, .. } => Some(text.as_str()),
                _ => None,
            })
            .collect()
    }

    fn gaps(items: &[TraceItem]) -> usize {
        items
            .iter()
            .filter(|i| {
                matches!(
                    i,
                    TraceItem::Sys {
                        sys: TraceSys::Gap,
                        ..
                    }
                )
            })
            .count()
    }

    /// Wie in der Engine: zuerst `monitor_chat`, dann die Spur.
    fn collect_hm(frames: &[(&str, &str, Control, Vec<u8>)]) -> Vec<TraceItem> {
        let mut cw = ChatWatch::new();
        let mut w = TraceWatch::new();
        let (_, mut all) = w.start(0, P1, A, B);
        for (n, (s, d, c, info)) in frames.iter().enumerate() {
            let f = fr(s, d, *c, info);
            let plain = cw.observe(P1, &f);
            for (_, items) in w.observe(n as u64 + 1, P1, &f, plain.as_ref()) {
                all.extend(items);
            }
        }
        all.remove(0);
        all
    }

    fn packed_chat(t: &str) -> Vec<u8> {
        let Packed::Z(payload) = ChatZ::new().pack(t.as_bytes()) else {
            panic!("nicht gepackt: {t}");
        };
        encode(&Block {
            channel: CH_CHAT,
            kind: 1,
            payload,
        })
        .unwrap()
    }

    #[test]
    fn non_chat_block_over_three_frames_gives_no_text() {
        let blk = encode(&Block {
            channel: CH_FILE,
            kind: 3,
            payload: vec![b'A'; 240],
        })
        .unwrap();
        let mut frames = vec![(A, B, sabm(), Vec::new())];
        for (n, part) in blk.chunks(blk.len().div_ceil(3)).enumerate() {
            frames.push((A, B, i(n as u8), part.to_vec()));
        }
        assert_eq!(frames.len(), 4);
        frames.push((A, B, i(3), b"ok\r".to_vec()));
        let items = collect_hm(&frames);
        assert_eq!(texts(&items), ["ok\n"]);
    }

    #[test]
    fn packed_chat_over_frames_gives_one_text() {
        let line = "Hallo Rudi, wie geht es dir heute? Das Wetter in Salzburg ist schön.\r";
        let blk = packed_chat(line);
        let mut frames = vec![(A, B, sabm(), Vec::new())];
        for (n, part) in blk.chunks(blk.len().div_ceil(3)).enumerate() {
            frames.push((A, B, i(n as u8), part.to_vec()));
        }
        assert_eq!(frames.len(), 4);
        let items = collect_hm(&frames);
        assert_eq!(
            texts(&items),
            ["Hallo Rudi, wie geht es dir heute? Das Wetter in Salzburg ist schön.\n"]
        );
    }

    #[test]
    fn plain_text_before_block_is_kept() {
        let mut info = b"Hallo\r".to_vec();
        info.extend(packed_chat("Gruss aus Salzburg\r"));
        let items = collect_hm(&[(A, B, sabm(), Vec::new()), (A, B, i(0), info)]);
        assert_eq!(texts(&items), ["Hallo\nGruss aus Salzburg\n"]);
    }

    #[test]
    fn unpacked_chat_block_is_text() {
        let blk = encode(&Block {
            channel: CH_CHAT,
            kind: 0,
            payload: b"73 de OE1ABC\r".to_vec(),
        })
        .unwrap();
        let items = collect_hm(&[(A, B, sabm(), Vec::new()), (A, B, i(0), blk)]);
        assert_eq!(texts(&items), ["73 de OE1ABC\n"]);
    }

    #[test]
    fn sabme_uses_modulus_8() {
        let mut frames = vec![(A, B, Control::SABME { p: true }, "")];
        frames.extend(
            [0u8, 1, 2, 3, 4, 5, 6, 7, 0, 1]
                .iter()
                .map(|n| (A, B, i(*n), "x")),
        );
        let items = collect(&frames);
        assert_eq!(texts(&items).len(), 10);
        assert_eq!(gaps(&items), 0);
    }

    #[test]
    fn digipeated_duplicates_do_not_force_resync() {
        let mut frames: Vec<_> = (0..4u8)
            .map(|n| (A, B, i(n), ["0", "1", "2", "3"][usize::from(n)]))
            .collect();
        for k in 0..12 {
            frames.push(if k % 2 == 0 {
                (A, B, i(2), "2")
            } else {
                (A, B, i(3), "3")
            });
        }
        frames.push((A, B, i(4), "4"));
        let items = collect(&frames);
        assert_eq!(gaps(&items), 0);
        assert_eq!(texts(&items), ["0", "1", "2", "3", "4"]);
    }

    #[test]
    fn start_without_history_gives_only_start() {
        let mut w = TraceWatch::new();
        let (_, items) = w.start(100, P1, A, B);
        assert_eq!(items, vec![sys(100, TraceSys::Start, Some(A))]);
    }

    #[test]
    fn backfill_both_directions_in_order() {
        let mut w = TraceWatch::new();
        feed(&mut w, 10, A, B, sabm(), b"");
        feed(&mut w, 11, B, A, Control::UA { f: true }, b"");
        feed(&mut w, 12, A, B, i(0), b"Hallo\r");
        feed(&mut w, 13, B, A, Control::RR { nr: 1, pf: false }, b"");
        feed(&mut w, 14, B, A, i(0), b"Hi\r");
        let (_, items) = w.start(99, P1, A, B);
        assert_eq!(
            items,
            vec![
                sys(10, TraceSys::Start, Some(A)),
                sys(10, TraceSys::Connect, Some(A)),
                // decode_rx macht aus CR einen Zeilenumbruch.
                text(12, A, "Hallo\n"),
                text(14, B, "Hi\n"),
            ]
        );
    }

    #[test]
    fn retransmission_dropped() {
        let items = collect(&[
            (A, B, i(0), "a"),
            (A, B, i(1), "b"),
            (A, B, i(1), "b"),
            (A, B, i(2), "c"),
        ]);
        assert_eq!(texts(&items), ["a", "b", "c"]);
    }

    #[test]
    fn go_back_n_after_rej_no_duplicates() {
        let items = collect(&[
            (A, B, i(3), "3"),
            (A, B, i(4), "4"),
            (A, B, i(5), "5"),
            (A, B, i(4), "4"),
            (A, B, i(5), "5"),
            (A, B, i(6), "6"),
        ]);
        assert_eq!(texts(&items), ["3", "4", "5", "6"]);
    }

    #[test]
    fn wraparound_mod8() {
        let frames: Vec<_> = [0u8, 1, 2, 3, 4, 5, 6, 7, 0, 1]
            .iter()
            .map(|n| (A, B, i(*n), "x"))
            .collect();
        let items = collect(&frames);
        assert_eq!(texts(&items).len(), 10);
        assert!(!items.iter().any(|i| matches!(
            i,
            TraceItem::Sys {
                sys: TraceSys::Gap,
                ..
            }
        )));
    }

    #[test]
    fn gap_after_lost_sequence() {
        let mut frames = vec![(A, B, i(0), "0"), (A, B, i(1), "1")];
        frames.extend((0..9).map(|k| (A, B, i(5), if k == 8 { "last" } else { "x" })));
        let items = collect(&frames);
        let gaps = items
            .iter()
            .filter(|i| {
                matches!(
                    i,
                    TraceItem::Sys {
                        sys: TraceSys::Gap,
                        ..
                    }
                )
            })
            .count();
        assert_eq!(gaps, 1);
        assert_eq!(texts(&items), ["0", "1", "last"]);
    }

    fn ii(ns: u8, nr: u8) -> Control {
        Control::I { ns, nr, p: false }
    }
    fn rr(nr: u8) -> Control {
        Control::RR { nr, pf: false }
    }
    fn connected(rest: &[(&'static str, &'static str, Control, &'static str)]) -> Vec<TraceItem> {
        let mut frames = vec![(A, B, sabm(), ""), (B, A, Control::UA { f: true }, "")];
        frames.extend_from_slice(rest);
        let mut items = collect(&frames);
        items.remove(0); // Connect
        items
    }

    #[test]
    fn ack_past_missing_frame_marks_gap_at_once() {
        // Frame 1 nicht gehört, B bestätigt bis 2: Lücke, dann 2 und 3.
        let items = connected(&[
            (A, B, ii(0, 0), "a"),
            (A, B, ii(2, 0), "c"),
            (B, A, rr(3), ""),
            (A, B, ii(3, 0), "d"),
        ]);
        assert_eq!(
            items,
            vec![
                text(3, A, "a"),
                sys(5, TraceSys::Gap, None),
                text(4, A, "c"),
                text(6, A, "d"),
            ]
        );
    }

    #[test]
    fn missing_last_frame_marks_gap_on_ack() {
        let items = connected(&[
            (A, B, ii(0, 0), "a"),
            (B, A, rr(2), ""),
            (A, B, ii(2, 0), "c"),
        ]);
        assert_eq!(gaps(&items), 1);
        assert_eq!(texts(&items), ["a", "c"]);
    }

    #[test]
    fn retransmission_fills_hole_without_gap() {
        // REJ: B hat 1 auch nicht, A wiederholt ab 1.
        let items = connected(&[
            (A, B, ii(0, 0), "a"),
            (A, B, ii(2, 0), "c"),
            (B, A, Control::REJ { nr: 1, pf: false }, ""),
            (A, B, ii(1, 0), "b"),
            (A, B, ii(2, 0), "c"),
            (B, A, rr(3), ""),
        ]);
        assert_eq!(gaps(&items), 0);
        assert_eq!(texts(&items), ["a", "b", "c"]);
    }

    #[test]
    fn old_repeated_ack_is_ignored() {
        let items = connected(&[
            (A, B, ii(0, 0), "a"),
            (A, B, ii(1, 0), "b"),
            (A, B, ii(2, 0), "c"),
            (B, A, rr(3), ""),
            (B, A, rr(1), ""),
            (B, A, ii(0, 1), "x"),
            (A, B, ii(3, 1), "d"),
        ]);
        assert_eq!(gaps(&items), 0);
        assert_eq!(texts(&items), ["a", "b", "c", "x", "d"]);
    }

    #[test]
    fn gap_in_backfill_from_history() {
        let mut w = TraceWatch::new();
        feed(&mut w, 1, A, B, sabm(), b"");
        feed(&mut w, 2, B, A, Control::UA { f: true }, b"");
        feed(&mut w, 3, A, B, ii(0, 0), b"a");
        feed(&mut w, 4, A, B, ii(2, 0), b"c");
        feed(&mut w, 5, B, A, rr(3), b"");
        let (_, items) = w.start(9, P1, A, B);
        assert_eq!(gaps(&items), 1);
        assert_eq!(texts(&items), ["a", "c"]);
    }

    #[test]
    fn pairs_are_separate() {
        let mut w = TraceWatch::new();
        let (id, _) = w.start(0, P1, A, B);
        assert!(w
            .observe(1, P1, &fr("OE1ABC-1", B, i(0), b"x"), None)
            .is_empty());
        assert!(w.observe(2, P2, &fr(A, B, i(0), b"x"), None).is_empty());
        let r = w.observe(3, P1, &fr(B, A, i(0), b"y"), None);
        assert_eq!(r, vec![(id, vec![text(3, B, "y")])]);
    }

    #[test]
    fn sabm_retries_one_connect_line() {
        let items = collect(&[
            (A, B, sabm(), ""),
            (A, B, sabm(), ""),
            (A, B, sabm(), ""),
            (B, A, Control::UA { f: true }, ""),
        ]);
        assert_eq!(items, vec![sys(1, TraceSys::Connect, Some(A))]);
    }

    #[test]
    fn packed_chat_plain_and_missing() {
        let mut w = TraceWatch::new();
        let (id, _) = w.start(0, P1, A, B);
        let blk = encode(&Block {
            channel: CH_CHAT,
            kind: 1,
            payload: b"...".to_vec(),
        })
        .unwrap();
        let f = |ns| fr(A, B, i(ns), &blk);
        let r = w.observe(1, P1, &f(0), Some(&Plain::Text("Hallo".into())));
        assert_eq!(r, vec![(id, vec![text(1, A, "Hallo")])]);
        let r = w.observe(2, P1, &f(1), Some(&Plain::Missing));
        assert_eq!(
            r,
            vec![(id, vec![sys(2, TraceSys::PackedMissing, Some(A))])]
        );
        assert!(w.observe(3, P1, &f(2), Some(&Plain::Missing)).is_empty());
        assert!(w.observe(4, P1, &f(3), None).is_empty());
    }

    #[test]
    fn history_capped() {
        let mut w = TraceWatch::new();
        for n in 0..=TRACE_HISTORY {
            let info = format!("{n}");
            feed(&mut w, n as u64, A, B, i((n % 8) as u8), info.as_bytes());
        }
        let (_, items) = w.start(0, P1, A, B);
        // Start, dann der zweite Frame (der erste fiel heraus).
        assert_eq!(items.len(), 1 + TRACE_HISTORY);
        assert_eq!(items[1], text(1, A, "1"));
    }

    #[test]
    fn stop_removes() {
        let mut w = TraceWatch::new();
        let (id, _) = w.start(0, P1, A, B);
        assert!(w.stop(id));
        assert!(w.observe(1, P1, &fr(A, B, i(0), b"x"), None).is_empty());
        assert!(!w.stop(id));
    }

    #[test]
    fn json_shape() {
        let it = sys(1, TraceSys::Connect, Some("A"));
        assert_eq!(
            serde_json::to_string(&it).unwrap(),
            r#"{"kind":"sys","time_ms":1,"sys":"connect","from":"A"}"#
        );
        assert_eq!(
            serde_json::to_string(&text(1, "OE1ABC", "Hallo\r")).unwrap(),
            r#"{"kind":"text","time_ms":1,"from":"OE1ABC","text":"Hallo\r"}"#
        );
    }
}
