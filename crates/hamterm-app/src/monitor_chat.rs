//! Klartext gepackter hamterm-Chats (CHAT/1) für den Monitor.
//!
//! Die Kompression des hamterm-Modus ist keine Verschlüsselung: Wer die
//! Verbindung mithört, kann den Text mit dem öffentlichen Wörterbuch und den
//! festen Codetabellen wiederherstellen. Der Monitor tut genau das, für eigene
//! und fremde Verbindungen, aus den beobachteten Frames allein (ohne Wissen
//! der Engine): je Richtung `(Port, Quelle, Ziel)` ein Verlauf wie beim
//! Empfänger. I-Frames werden in Reihenfolge der Folgenummer N(S) übernommen,
//! Wiederholungen nur angezeigt. Verpasst der Monitor ein Frame und kommt es
//! nicht mehr, gilt der Verlauf als verloren: lieber kein Klartext als falscher. Ab Linkaufbau oder Modusannahme beginnt der
//! Verlauf beim Wörterbuch; wer mitten in einer Verbindung einsteigt, liest ab
//! dem nächsten Block mit „neu vorladen“ (RESET) mit.

use std::collections::HashMap;

use hamterm_ax25::{Control, Frame};
use hamterm_transport::PortId;

use crate::hmode::frame::{BlockDecoder, Piece, CH_CHAT};
use crate::hmode::zchat::ChatUnz;
use crate::peer::{parse_control, ControlLine};
use crate::text;

/// Art „gepackter Text“ auf dem Chat-Kanal.
const KIND_TEXT_Z: u8 = 1;
/// Länge des Prüfzeichens ab Version 3 (am Ende der Nutzdaten).
const TAG_LEN: usize = 8;
/// Ergebnis für einen Frame.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Plain {
    /// Entpackter Text der in diesem Frame abgeschlossenen CHAT/1-Blöcke.
    Text(String),
    /// Gepackter Chat, aber der Verlauf fehlt (Einstieg mitten in der
    /// Verbindung oder Frame verpasst): lesbar ab dem nächsten RESET.
    Missing,
}

/// Ein gehörtes I-Frame und was es ergab (für Wiederholungen und Kopien).
#[derive(Clone)]
struct Seen {
    info: Vec<u8>,
    out: Option<Plain>,
}

struct Dir {
    /// Nächste erwartete Folgenummer.
    expect: Option<u8>,
    /// Zuletzt gehörte Bestätigung der Gegenseite (N(R)).
    acked: Option<u8>,
    /// So viele Frames in Folge verfolgt (höchstens 7).
    known: u8,
    dec: BlockDecoder,
    unz: ChatUnz,
    /// Letztes Frame je N(S).
    seen: [Option<Seen>; 8],
    /// Vor dem erwarteten gehörte Frames, je N(S): Kommt das fehlende noch,
    /// geht es mit ihnen weiter.
    held: [Option<Vec<u8>>; 8],
}

impl Dir {
    /// Frisch ab Linkaufbau (Verlauf = Wörterbuch).
    fn fresh() -> Dir {
        Dir {
            expect: Some(0),
            acked: Some(0),
            known: 7,
            dec: BlockDecoder::new(),
            unz: ChatUnz::new(),
            seen: Default::default(),
            held: Default::default(),
        }
    }

    /// Mitten in der Verbindung: Verlauf unbekannt.
    fn joined() -> Dir {
        let mut d = Dir::fresh();
        (d.expect, d.acked, d.known) = (None, None, 0);
        d.unz.lock();
        d
    }

    /// Modus beginnt: ab dem Wörterbuch, die Folge bleibt.
    fn restart(&mut self) {
        self.dec = BlockDecoder::new();
        self.unz = ChatUnz::new();
    }

    /// Verlauf passt nicht mehr: lesbar erst ab dem nächsten RESET.
    fn lose(&mut self) {
        self.dec = BlockDecoder::new();
        self.unz.lock();
    }

    /// Ein I-Frame. Liefert Klartext und ob es den Modus annimmt.
    ///
    /// N(S) läuft nur von 0 bis 7. Ein verpasstes Frame darf deshalb nie mit
    /// dem acht Nummern später verwechselt werden: Es entstünde falscher Text.
    fn on_i(&mut self, ns: u8, info: &[u8]) -> (Option<Plain>, bool) {
        let e = self.expect.unwrap_or(ns);
        let ahead = ns.wrapping_sub(e) & 7;
        if ahead == 0 {
            return self.advance(ns, info.to_vec());
        }
        let slot = usize::from(ns);
        if let Some(s) = &self.seen[slot] {
            if s.info == info {
                // Wiederholung oder Kopie über einen Digipeater.
                return (s.out.clone(), false);
            }
        }
        if ahead > 4 && 8 - ahead > self.known {
            // Eher ein älteres Frame von vor dem Einstieg, das wiederholt wird.
            return (missing(info), false);
        }
        // Neues Frame vor dem erwarteten: Dazwischen fehlt etwas.
        let wrapped = self.held[slot].is_some();
        if wrapped || ahead == 7 {
            // Bei höchstens 7 unbestätigten Frames ist das fehlende bestätigt
            // und kommt nicht mehr.
            self.skip_to(ns);
            return self.advance(ns, info.to_vec());
        }
        self.held[slot] = Some(info.to_vec());
        let out = missing(info);
        self.seen[slot] = Some(Seen {
            info: info.to_vec(),
            out: out.clone(),
        });
        (out, false)
    }

    /// Das erwartete Frame, danach die lückenlos wartenden dahinter.
    fn advance(&mut self, ns: u8, info: Vec<u8>) -> (Option<Plain>, bool) {
        let (mut out, mut accept) = self.play(ns, info);
        while let Some(next) = self.expect {
            let Some(info) = self.held[usize::from(next)].take() else {
                break;
            };
            let (o, a) = self.play(next, info);
            out = join(out, o);
            accept |= a;
        }
        (out, accept)
    }

    /// Die Frames von `expect` bis vor `to` sind verpasst. Wartende davon
    /// trotzdem ansehen: Eines kann neu vorladen (RESET).
    fn skip_to(&mut self, to: u8) {
        let Some(mut ns) = self.expect else { return };
        self.lose();
        while ns != to {
            match self.held[usize::from(ns)].take() {
                Some(info) => {
                    self.play(ns, info);
                }
                None => self.lose(),
            }
            ns = (ns + 1) & 7;
        }
        self.expect = Some(to);
    }

    /// Bestätigung der Gegenseite: Alles vor `nr` ist angekommen. Haben wir
    /// davon etwas nicht gehört, kommt es nicht mehr.
    fn on_ack(&mut self, nr: u8) {
        let nr = nr & 7;
        let Some(e) = self.expect else { return };
        let Some(acked) = self.acked else {
            self.acked = Some(nr);
            return;
        };
        let dist = |from: u8, to: u8| to.wrapping_sub(from) & 7;
        if dist(acked, nr) <= dist(acked, e) {
            self.acked = Some(nr);
            return;
        }
        // Außerhalb: verspätete Kopie einer alten Bestätigung oder verpasst?
        let (ahead, behind) = (dist(e, nr), dist(nr, acked));
        let waiting = (1..7)
            .filter(|d| self.held[usize::from((e + d) & 7)].is_some())
            .max()
            .map_or(0, |d| d + 1);
        if ahead >= behind && ahead > waiting {
            return;
        }
        self.skip_to(nr);
        self.acked = Some(nr);
        // Wartende ab hier schließen lückenlos an.
        if let Some(info) = self.held[usize::from(nr)].take() {
            self.advance(nr, info);
        }
    }

    /// Übernimmt ein Frame in den Verlauf.
    fn play(&mut self, ns: u8, info: Vec<u8>) -> (Option<Plain>, bool) {
        self.expect = Some((ns + 1) & 7);
        self.known = (self.known + 1).min(7);
        self.held[usize::from(ns)] = None;
        let mut out: Option<Plain> = None;
        let mut accept = false;
        for piece in self.dec.push(&info, 0) {
            match piece {
                Piece::Text(t) => {
                    accept |= String::from_utf8_lossy(&t).split(['\r', '\n']).any(|l| {
                        matches!(
                            parse_control(l.trim()),
                            Some(ControlLine::ModeAccept { .. })
                        )
                    });
                }
                Piece::Block(b) if (b.channel, b.kind) == (CH_CHAT, KIND_TEXT_Z) => {
                    let r = match unpack(&mut self.unz, &b.payload) {
                        Some(p) => Plain::Text(text::decode_rx(&p)),
                        None => Plain::Missing,
                    };
                    out = join(out, Some(r));
                }
                Piece::Block(_) => {}
            }
        }
        self.seen[usize::from(ns)] = Some(Seen {
            info,
            out: out.clone(),
        });
        (out, accept)
    }
}

/// Fügt zwei Ergebnisse zusammen; Text hat Vorrang vor „fehlt“.
fn join(a: Option<Plain>, b: Option<Plain>) -> Option<Plain> {
    match (a, b) {
        (Some(Plain::Text(a)), Some(Plain::Text(b))) => Some(Plain::Text(a + &b)),
        (Some(Plain::Text(a)), _) | (_, Some(Plain::Text(a))) => Some(Plain::Text(a)),
        (a, b) => a.or(b),
    }
}

/// `Missing`, wenn das Frame gepackten Chat enthält (noch nicht lesbar).
fn missing(info: &[u8]) -> Option<Plain> {
    BlockDecoder::new()
        .push(info, 0)
        .iter()
        .any(|p| matches!(p, Piece::Block(b) if (b.channel, b.kind) == (CH_CHAT, KIND_TEXT_Z)))
        .then_some(Plain::Missing)
}

type Key = (PortId, String, String);

/// Zustand aller beobachteten Richtungen.
#[derive(Default)]
pub struct ChatWatch {
    dirs: HashMap<Key, Dir>,
}

impl ChatWatch {
    pub fn new() -> Self {
        Self::default()
    }

    /// Frame beobachten (gesendet oder empfangen). Liefert den Klartext,
    /// wenn der Frame gepackten Chat abschließt.
    pub fn observe(&mut self, port: PortId, frame: &Frame) -> Option<Plain> {
        let src = frame.addr.src.to_string();
        let dst = frame.addr.dest.to_string();
        match frame.control {
            Control::SABM { .. }
            | Control::SABME { .. }
            | Control::UA { .. }
            | Control::DISC { .. }
            | Control::DM { .. } => {
                // Linkaufbau oder -ende: beide Richtungen beginnen neu.
                self.dirs
                    .insert((port, src.clone(), dst.clone()), Dir::fresh());
                self.dirs.insert((port, dst, src), Dir::fresh());
                None
            }
            Control::RR { nr, .. } | Control::RNR { nr, .. } | Control::REJ { nr, .. } => {
                if let Some(d) = self.dirs.get_mut(&(port, dst, src)) {
                    d.on_ack(nr);
                }
                None
            }
            Control::I { ns, nr, .. } => {
                let back = (port, dst.clone(), src.clone());
                if let Some(d) = self.dirs.get_mut(&back) {
                    d.on_ack(nr);
                }
                let key = (port, src, dst);
                let d = self.dirs.entry(key).or_insert_with(Dir::joined);
                let (out, accept) = d.on_i(ns & 7, &frame.info);
                if accept {
                    // Modus beginnt: beide Richtungen ab dem Wörterbuch.
                    d.restart();
                    if let Some(d) = self.dirs.get_mut(&back) {
                        d.restart();
                    }
                }
                out
            }
            _ => None,
        }
    }
}

/// Entpackt einen CHAT/1-Block: zuerst wie Version 2 (ganze Nutzdaten),
/// sonst wie Version 3 (ohne die letzten 8 Byte Prüfzeichen; hzc1 lehnt
/// Daten nach dem Nachrichtenende ab, die Fälle sind eindeutig).
fn unpack(unz: &mut ChatUnz, payload: &[u8]) -> Option<Vec<u8>> {
    if unz.probe(payload).is_ok() {
        return unz.unpack(payload).ok();
    }
    if payload.len() > TAG_LEN + 1 {
        let short = &payload[..payload.len() - TAG_LEN];
        if unz.probe(short).is_ok() {
            return unz.unpack(short).ok();
        }
    }
    // Nicht lesbar: sperrt bis zum nächsten RESET (wie beim Empfänger).
    unz.lock();
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hmode::frame::{encode, Block};
    use crate::hmode::zchat::{ChatZ, Packed};
    use hamterm_ax25::{Address, Callsign};

    fn fr(src: &str, dst: &str, control: Control, info: Vec<u8>) -> Frame {
        Frame {
            addr: Address {
                dest: Callsign::parse(dst).unwrap(),
                src: Callsign::parse(src).unwrap(),
                digis: Vec::new(),
                command: true,
            },
            control,
            pid: Some(0xF0),
            info,
        }
    }
    fn i(ns: u8) -> Control {
        Control::I {
            ns,
            nr: 0,
            p: false,
        }
    }
    fn z(p: &mut ChatZ, t: &str) -> Vec<u8> {
        let Packed::Z(payload) = p.pack(t.as_bytes()) else {
            panic!("nicht gepackt: {t}");
        };
        encode(&Block {
            channel: CH_CHAT,
            kind: KIND_TEXT_Z,
            payload,
        })
        .unwrap()
    }
    const P: PortId = PortId(1);

    #[test]
    fn reads_packed_chat_from_link_start_and_skips_repeats() {
        let mut w = ChatWatch::new();
        let mut zp = ChatZ::new();
        w.observe(
            P,
            &fr("OE2WAO", "OE5DXL", Control::SABM { p: true }, vec![]),
        );
        let a = z(&mut zp, "Hallo Rudi, wie geht es dir heute?\r");
        let b = z(&mut zp, "Hallo Rudi, das Wetter ist schön heute.\r");
        let f0 = fr("OE2WAO", "OE5DXL", i(0), a);
        let f1 = fr("OE2WAO", "OE5DXL", i(1), b);
        assert_eq!(
            w.observe(P, &f0),
            Some(Plain::Text("Hallo Rudi, wie geht es dir heute?\n".into()))
        );
        // Wiederholung von 0: gleicher Text, Verlauf unverändert.
        assert_eq!(
            w.observe(P, &f0),
            Some(Plain::Text("Hallo Rudi, wie geht es dir heute?\n".into()))
        );
        assert_eq!(
            w.observe(P, &f1),
            Some(Plain::Text(
                "Hallo Rudi, das Wetter ist schön heute.\n".into()
            ))
        );
        // Andere Richtung unabhängig, Klartext-Frame ohne Ergebnis.
        assert_eq!(
            w.observe(P, &fr("OE5DXL", "OE2WAO", i(0), b"73\r".to_vec())),
            None
        );
    }

    #[test]
    fn version3_tag_is_stripped() {
        let mut w = ChatWatch::new();
        let mut zp = ChatZ::new();
        w.observe(
            P,
            &fr("OE2WAO", "OE5DXL", Control::SABM { p: true }, vec![]),
        );
        let Packed::Z(mut payload) = zp.pack(b"Gruss aus Salzburg\r") else {
            panic!()
        };
        payload.extend_from_slice(&[0xA5; 8]);
        let info = encode(&Block {
            channel: CH_CHAT,
            kind: KIND_TEXT_Z,
            payload,
        })
        .unwrap();
        assert_eq!(
            w.observe(P, &fr("OE2WAO", "OE5DXL", i(0), info)),
            Some(Plain::Text("Gruss aus Salzburg\n".into()))
        );
    }

    #[test]
    fn joined_mid_link_waits_for_reset() {
        let mut w = ChatWatch::new();
        let mut zp = ChatZ::new();
        // Erster Block verpasst: Verlauf des Monitors fehlt.
        let _missed = z(&mut zp, "erste Zeile die keiner hört\r");
        let b = z(&mut zp, "zweite Zeile die keiner hört\r");
        assert_eq!(
            w.observe(P, &fr("OE2WAO", "OE5DXL", i(3), b)),
            Some(Plain::Missing)
        );
        // Neuvorladen (RESET): ab hier lesbar.
        let mut zr = ChatZ::new();
        let Packed::Z(mut payload) = zr.pack(b"neu vorgeladen\r") else {
            panic!()
        };
        payload[0] |= crate::hmode::zchat::FLAG_RESET;
        let info = encode(&Block {
            channel: CH_CHAT,
            kind: KIND_TEXT_Z,
            payload,
        })
        .unwrap();
        assert_eq!(
            w.observe(P, &fr("OE2WAO", "OE5DXL", i(4), info)),
            Some(Plain::Text("neu vorgeladen\n".into()))
        );
    }

    #[test]
    fn mode_accept_restarts_dictionary() {
        let mut w = ChatWatch::new();
        w.observe(
            P,
            &fr("OE2WAO", "OE5DXL", Control::SABM { p: true }, vec![]),
        );
        // Erster Modus, dann neuer Modusbeginn auf demselben Link.
        let mut z1 = ChatZ::new();
        let a = z(&mut z1, "Text im ersten Modus, der lange genug ist\r");
        assert!(matches!(
            w.observe(P, &fr("OE2WAO", "OE5DXL", i(0), a)),
            Some(Plain::Text(_))
        ));
        let accept = format!("{}2]\r", crate::peer::MODE_ACCEPT_PREFIX);
        w.observe(P, &fr("OE5DXL", "OE2WAO", i(0), accept.into_bytes()));
        let mut z2 = ChatZ::new();
        let b = z(&mut z2, "Text im zweiten Modus, wieder ab Wörterbuch\r");
        assert_eq!(
            w.observe(P, &fr("OE2WAO", "OE5DXL", i(1), b)),
            Some(Plain::Text(
                "Text im zweiten Modus, wieder ab Wörterbuch\n".into()
            ))
        );
    }

    fn nr(nr: u8) -> Control {
        Control::RR { nr, pf: false }
    }

    /// `n` verschiedene Nachrichten, gepackt mit einem Verlauf, dazu der Text.
    fn talk(n: usize) -> Vec<(Vec<u8>, String)> {
        let mut zp = ChatZ::new();
        (0..n)
            .map(|k| {
                let t = format!("Nachricht Nummer {k} an Rudi, das Wetter ist {k} mal schön");
                (z(&mut zp, &format!("{t}\r")), format!("{t}\n"))
            })
            .collect()
    }

    fn link_up() -> ChatWatch {
        let mut w = ChatWatch::new();
        w.observe(
            P,
            &fr("OE2WAO", "OE5DXL", Control::SABM { p: true }, vec![]),
        );
        w
    }

    /// Ein Frame verpasst, danach läuft N(S) einmal um: nie falscher Text.
    /// Mit und ohne Bestätigungen der Gegenseite im Ohr.
    #[test]
    fn missed_frame_never_yields_wrong_text() {
        for acks in [false, true] {
            for lost in 0..8 {
                let mut w = link_up();
                for (k, (info, text)) in talk(40).into_iter().enumerate() {
                    if k == lost {
                        continue;
                    }
                    let ns = (k % 8) as u8;
                    let got = w.observe(P, &fr("OE2WAO", "OE5DXL", i(ns), info));
                    let want = if k < lost {
                        Plain::Text(text)
                    } else {
                        Plain::Missing
                    };
                    assert_eq!(got, Some(want), "verpasst {lost}, Frame {k}");
                    if acks {
                        w.observe(P, &fr("OE5DXL", "OE2WAO", nr((ns + 1) & 7), vec![]));
                    }
                }
            }
        }
    }

    /// Das fehlende Frame kommt als Einziges nach (die Gegenstelle sammelt):
    /// Sein Text und der der wartenden erscheinen, danach geht es weiter.
    #[test]
    fn late_frame_fills_the_gap() {
        let t = talk(6);
        let mut w = link_up();
        let mut at = |k: usize| w.observe(P, &fr("OE2WAO", "OE5DXL", i(k as u8), t[k].0.clone()));
        let text = |k: usize| Some(Plain::Text(t[k].1.clone()));
        assert_eq!(at(0), text(0));
        assert_eq!(at(2), Some(Plain::Missing));
        assert_eq!(at(3), Some(Plain::Missing));
        let all = [1, 2, 3].map(|k| t[k].1.as_str()).concat();
        assert_eq!(at(1), Some(Plain::Text(all)));
        // Kopien über Digipeater: jetzt mit Text, ohne den Verlauf zu ändern.
        assert_eq!(at(2), text(2));
        assert_eq!(at(4), text(4));
        assert_eq!(at(3), text(3));
        assert_eq!(at(5), text(5));
    }

    /// Mehrere Frames unterwegs und verspätete Bestätigungen: nichts gilt
    /// fälschlich als verpasst.
    #[test]
    fn late_acks_do_not_break_reading() {
        let mut w = link_up();
        for (k, (info, text)) in talk(60).into_iter().enumerate() {
            let ns = (k % 8) as u8;
            assert_eq!(
                w.observe(P, &fr("OE2WAO", "OE5DXL", i(ns), info)),
                Some(Plain::Text(text)),
                "Frame {k}"
            );
            // Je vier Frames eine Bestätigung, danach eine Kopie der vorigen.
            if k % 4 == 3 {
                w.observe(P, &fr("OE5DXL", "OE2WAO", nr((ns + 1) & 7), vec![]));
                w.observe(P, &fr("OE5DXL", "OE2WAO", nr((ns + 5) & 7), vec![]));
            }
        }
    }

    /// Ein ganzer Umlauf verpasst: Die Bestätigung verrät es.
    #[test]
    fn ack_beyond_heard_frames_reveals_loss() {
        let t = talk(12);
        let mut w = link_up();
        let got = w.observe(P, &fr("OE2WAO", "OE5DXL", i(0), t[0].0.clone()));
        assert!(matches!(got, Some(Plain::Text(_))));
        w.observe(P, &fr("OE5DXL", "OE2WAO", nr(1), vec![]));
        // 1 bis 8 nicht gehört, aber die Bestätigung von 1 und 2.
        w.observe(P, &fr("OE5DXL", "OE2WAO", nr(3), vec![]));
        let got = w.observe(P, &fr("OE2WAO", "OE5DXL", i(1), t[9].0.clone()));
        assert_eq!(got, Some(Plain::Missing));
    }

    /// Strecke mit Verlusten: Der Empfänger verpasst Frames (Wiederholung ab
    /// dem fehlenden), der Monitor hört unabhängig davon `miss` % aller Frames
    /// nicht, manches doppelt. Liefert (richtig, unlesbar, falsch).
    fn noisy_link(seed: u32, miss: u32, window: usize, total: usize) -> (usize, usize, usize) {
        let mut x = seed | 1;
        let mut chance = |percent: u32| {
            x ^= x << 13;
            x ^= x >> 17;
            x ^= x << 5;
            x % 100 < percent
        };
        let t = talk(total);
        let mut w = link_up();
        let (mut ok, mut missing, mut wrong) = (0, 0, 0);
        let mut acked = 0;
        while acked < total {
            let mut got = acked;
            for (k, (info, text)) in t.iter().enumerate().skip(acked).take(window) {
                let f = fr("OE2WAO", "OE5DXL", i((k % 8) as u8), info.clone());
                for copy in 0..2 {
                    if (copy == 1 && !chance(30)) || chance(miss) {
                        continue;
                    }
                    match w.observe(P, &f) {
                        // Beim Füllen einer Lücke stehen mehrere Texte da.
                        Some(Plain::Text(p)) if p.contains(text.as_str()) => ok += 1,
                        Some(Plain::Text(_)) => wrong += 1,
                        _ => missing += 1,
                    }
                }
                if got == k && !chance(10) {
                    got += 1;
                }
            }
            acked = got;
            if !chance(miss) {
                w.observe(P, &fr("OE5DXL", "OE2WAO", nr((acked % 8) as u8), vec![]));
            }
        }
        (ok, missing, wrong)
    }

    #[test]
    fn noisy_link_hardly_ever_shows_wrong_text() {
        for miss in [0, 3, 25] {
            let mut sum = (0, 0, 0);
            for seed in 1..=14u32 {
                let r = noisy_link(seed * 7919, miss, 1 + (seed % 7) as usize, 40);
                sum = (sum.0 + r.0, sum.1 + r.1, sum.2 + r.2);
            }
            // Fehlen ein ganzer Umlauf von N(S) und alle Bestätigungen dazu,
            // lässt es sich nicht erkennen: bei vielen Verlusten sehr selten.
            let allowed = if miss > 3 { sum.1 / 100 } else { 0 };
            assert!(sum.2 <= allowed, "verpasst {miss} %: {sum:?}");
            assert!(miss > 0 || sum.1 == 0, "ohne Verlust alles lesbar: {sum:?}");
        }
    }
}
