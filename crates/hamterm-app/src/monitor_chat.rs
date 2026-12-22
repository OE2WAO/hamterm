//! Klartext gepackter hamterm-Chats (CHAT/1) für den Monitor.
//!
//! Die Kompression des hamterm-Modus ist keine Verschlüsselung: Wer die
//! Verbindung mithört, kann den Text mit dem öffentlichen Wörterbuch und den
//! festen Codetabellen wiederherstellen. Der Monitor tut genau das, für eigene
//! und fremde Verbindungen, aus den beobachteten Frames allein (ohne Wissen
//! der Engine): je Richtung `(Port, Quelle, Ziel)` ein Verlauf wie beim
//! Empfänger. I-Frames werden in Reihenfolge der Folgenummer N(S) übernommen,
//! Wiederholungen nur angezeigt. Ab Linkaufbau oder Modusannahme beginnt der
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
/// So viele Frames außer der Reihe, dann gilt die Folge als verloren.
const RESYNC_AFTER: u32 = 8;

/// Ergebnis für einen Frame.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Plain {
    /// Entpackter Text der in diesem Frame abgeschlossenen CHAT/1-Blöcke.
    Text(String),
    /// Gepackter Chat, aber der Verlauf fehlt (Einstieg mitten in der
    /// Verbindung oder Frame verpasst): lesbar ab dem nächsten RESET.
    Missing,
}

struct Dir {
    expect: Option<u8>,
    off_seq: u32,
    dec: BlockDecoder,
    unz: ChatUnz,
    /// Ergebnis je N(S), für Wiederholungen.
    seen: [Option<Option<Plain>>; 8],
}

impl Dir {
    /// Frisch ab Linkaufbau bzw. Modusannahme (Verlauf = Wörterbuch).
    fn fresh(expect: Option<u8>) -> Dir {
        Dir {
            expect,
            off_seq: 0,
            dec: BlockDecoder::new(),
            unz: ChatUnz::new(),
            seen: Default::default(),
        }
    }

    /// Mitten in der Verbindung: Verlauf unbekannt.
    fn joined() -> Dir {
        let mut d = Dir::fresh(None);
        d.unz.lock();
        d
    }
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
                    .insert((port, src.clone(), dst.clone()), Dir::fresh(Some(0)));
                self.dirs.insert((port, dst, src), Dir::fresh(Some(0)));
                None
            }
            Control::I { ns, .. } => self.on_i(port, src, dst, ns, &frame.info),
            _ => None,
        }
    }

    fn on_i(
        &mut self,
        port: PortId,
        src: String,
        dst: String,
        ns: u8,
        info: &[u8],
    ) -> Option<Plain> {
        let key = (port, src.clone(), dst.clone());
        let d = self.dirs.entry(key.clone()).or_insert_with(Dir::joined);
        let ns = ns & 7;
        match d.expect {
            Some(e) if e != ns => {
                d.off_seq += 1;
                if d.off_seq <= RESYNC_AFTER {
                    // Wiederholung (bzw. vorgezogen): nicht in den Verlauf.
                    return d.seen[usize::from(ns)].clone().flatten();
                }
                // Folge verloren: neu aufsetzen, Verlauf erst ab RESET.
                d.unz.lock();
                d.dec = BlockDecoder::new();
            }
            _ => {}
        }
        d.expect = Some((ns + 1) & 7);
        d.off_seq = 0;
        let mut out: Option<Plain> = None;
        let mut accept = false;
        for piece in d.dec.push(info, 0) {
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
                    let r = match unpack(&mut d.unz, &b.payload) {
                        Some(p) => Plain::Text(text::decode_rx(&p)),
                        None => Plain::Missing,
                    };
                    out = Some(match (out, r) {
                        (Some(Plain::Text(a)), Plain::Text(b)) => Plain::Text(a + &b),
                        (Some(Plain::Text(a)), Plain::Missing)
                        | (Some(Plain::Missing), Plain::Text(a)) => Plain::Text(a),
                        (_, r) => r,
                    });
                }
                Piece::Block(_) => {}
            }
        }
        d.seen[usize::from(ns)] = Some(out.clone());
        if accept {
            // Modus beginnt: beide Richtungen ab dem Wörterbuch, Folge bleibt.
            for k in [key, (port, dst, src)] {
                let e = self.dirs.get(&k).and_then(|x| x.expect);
                let mut n = Dir::fresh(e);
                if let Some(old) = self.dirs.get(&k) {
                    n.seen = old.seen.clone();
                }
                self.dirs.insert(k, n);
            }
        }
        out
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
}
