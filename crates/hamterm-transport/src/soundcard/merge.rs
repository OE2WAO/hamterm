//! Sendewarteschlange der Soundkarte: Rückmeldungen zusammenfassen und die
//! Empfangsfolgenummer wartender I-Frames auffrischen.
//!
//! Solange der Kanal belegt ist (DCD), warten Frames im Port. Sendet die
//! Gegenstation mehrere I-Frames in einem Durchgang, gibt der AX.25-Kern für
//! jeden eine Rückmeldung ab; hinaus soll aber nur die letzte. Beim Einreihen
//! eines Frames (Modulo 8, ohne FCS) gilt deshalb je Verbindung (gleiches
//! Ziel, gleiche Quelle, gleicher Weg):
//!
//! - Eine neue Rückmeldung (RR/RNR/REJ ohne P/F) ersetzt eine wartende
//!   (ebenfalls ohne P/F) an deren Platz. Ausnahme: Ein wartendes REJ bleibt
//!   vor einem RR mit gleicher N(R) stehen (das RR entfällt), vor einem RNR
//!   mit gleicher N(R) werden beide gesendet.
//! - Trägt der neue Frame eine N(R) (I, RR, RNR, REJ), bekommen wartende
//!   I-Frames, RR und RNR (auch mit P/F) diese N(R): Sie bestätigen damit
//!   alles, was bis zum Senden angekommen ist. REJ behält seine N(R).
//! - Wartet ein RR mit P/F, entfällt ein neues RR ohne P/F (gleiche N(R)).
//! - Eine neue Abfrage (RR/RNR-Kommando mit P) ersetzt eine noch wartende
//!   Abfrage an ihrem Platz; wartende RR/RNR ohne P/F entfallen. Läuft T1 ab,
//!   während die Gegenstelle noch sendet, geht so nur eine Abfrage hinaus.
//! - Antworten mit F werden sonst nicht ersetzt.
//! - Ein wartender U-Frame (SABM, DISC, UA, DM, FRMR) trennt: Davor wird
//!   nichts geändert (neue Verbindung, neue Zählung).
//!
//! Frames, die sich nicht lesen lassen, werden unverändert angehängt.

use std::collections::VecDeque;

use hamterm_ax25::callsign::{Address, Callsign};
use hamterm_ax25::frame::Control;

/// Verbindung eines Frames: Ziel, Quelle, Weg (ohne C- und H-Bits).
type LinkKey = (Callsign, Callsign, Vec<Callsign>);

/// Gelesener Kopf eines wartenden Frames.
struct Head {
    key: LinkKey,
    /// Stelle des Steuerfelds im Frame.
    at: usize,
    control: Control,
    /// Kommando (sonst Antwort).
    command: bool,
}

fn head(frame: &[u8]) -> Option<Head> {
    let (addr, at): (Address, usize) = Address::decode(frame).ok()?;
    let control = Control::from_byte(*frame.get(at)?);
    let command = addr.command;
    let key = (
        addr.dest,
        addr.src,
        addr.digis.into_iter().map(|d| d.call).collect(),
    );
    Some(Head {
        key,
        at,
        control,
        command,
    })
}

/// N(R) einer Rückmeldung ohne P/F (RR, RNR, REJ).
fn plain_ack(c: Control) -> Option<u8> {
    match c {
        Control::RR { nr, pf: false }
        | Control::RNR { nr, pf: false }
        | Control::REJ { nr, pf: false } => Some(nr),
        _ => None,
    }
}

fn nr_of(c: Control) -> Option<u8> {
    match c {
        Control::I { nr, .. }
        | Control::RR { nr, .. }
        | Control::RNR { nr, .. }
        | Control::REJ { nr, .. } => Some(nr),
        _ => None,
    }
}

/// Beginnt eine neue Zählung (Verbindungsauf- oder -abbau, Fehler)?
fn is_barrier(c: Control) -> bool {
    matches!(
        c,
        Control::SABM { .. }
            | Control::SABME { .. }
            | Control::DISC { .. }
            | Control::UA { .. }
            | Control::DM { .. }
            | Control::FRMR { .. }
    )
}

/// Abfrage: RR/RNR-Kommando mit P.
fn is_poll(h: &Head) -> bool {
    h.command
        && matches!(
            h.control,
            Control::RR { pf: true, .. } | Control::RNR { pf: true, .. }
        )
}

/// Stellen der wartenden Frames derselben Verbindung, von hinten bis zum
/// letzten trennenden U-Frame (dieser nicht mitgezählt).
fn same_link(pending: &VecDeque<Vec<u8>>, key: &LinkKey) -> Vec<(usize, Head)> {
    let mut l = Vec::new();
    for (i, f) in pending.iter().enumerate().rev() {
        let Some(h) = head(f) else { continue };
        if &h.key != key {
            continue;
        }
        if is_barrier(h.control) {
            break;
        }
        l.push((i, h));
    }
    l
}

/// Reiht `frame` in `pending` ein (siehe Modulbeschreibung).
pub(super) fn enqueue(pending: &mut VecDeque<Vec<u8>>, frame: Vec<u8>) {
    let Some(new) = head(&frame) else {
        pending.push_back(frame);
        return;
    };
    if let Some(nr) = nr_of(new.control) {
        refresh_nr(pending, &new.key, nr);
    }
    if is_poll(&new) {
        enqueue_poll(pending, frame, &new);
        return;
    }
    let Some(nr) = plain_ack(new.control) else {
        pending.push_back(frame);
        return;
    };
    let link = same_link(pending, &new.key);
    // Ein wartendes RR mit P/F trägt jetzt dieselbe N(R): das neue RR entfällt.
    if matches!(new.control, Control::RR { .. })
        && link
            .iter()
            .any(|(_, h)| matches!(h.control, Control::RR { pf: true, .. }))
    {
        return;
    }
    // Letzte wartende Rückmeldung derselben Verbindung.
    let found = link.iter().find(|(_, h)| {
        matches!(
            h.control,
            Control::RR { .. } | Control::RNR { .. } | Control::REJ { .. }
        )
    });
    let Some(&(i, Head { control: old, .. })) = found else {
        pending.push_back(frame);
        return;
    };
    match (old, new.control) {
        // Mit P/F: nicht ersetzen.
        (old, _) if plain_ack(old).is_none() => pending.push_back(frame),
        // Die Aufforderung zum Wiederholen bleibt; das gleichlautende RR entfällt.
        (Control::REJ { nr: old_nr, .. }, Control::RR { .. }) if old_nr == nr => {}
        (Control::REJ { nr: old_nr, .. }, Control::RNR { .. }) if old_nr == nr => {
            pending.push_back(frame)
        }
        _ => pending[i] = frame,
    }
}

/// Neue Abfrage: Wartende RR/RNR ohne P/F derselben Verbindung entfallen (die
/// Abfrage trägt die neueste N(R)); wartet noch eine Abfrage, ersetzt die neue
/// sie an ihrem Platz, sonst wird sie angehängt. REJ bleibt stehen.
fn enqueue_poll(pending: &mut VecDeque<Vec<u8>>, frame: Vec<u8>, new: &Head) {
    let link = same_link(pending, &new.key);
    let old_poll = link.iter().find(|(_, h)| is_poll(h)).map(|(i, _)| *i);
    let mut drop: Vec<usize> = link
        .iter()
        .filter(|(_, h)| {
            matches!(
                h.control,
                Control::RR { pf: false, .. } | Control::RNR { pf: false, .. }
            )
        })
        .map(|(i, _)| *i)
        .collect();
    match old_poll {
        Some(i) => pending[i] = frame,
        None => pending.push_back(frame),
    }
    // Von hinten entfernen, damit die Stellen davor gültig bleiben.
    drop.sort_unstable_by(|a, b| b.cmp(a));
    for i in drop {
        pending.remove(i);
    }
}

/// Setzt die N(R) wartender I-Frames, RR und RNR (auch mit P/F) der
/// Verbindung auf `nr`, rückwärts bis zum letzten trennenden U-Frame. REJ
/// behält seine N(R): Sie nennt den fehlenden Frame.
fn refresh_nr(pending: &mut VecDeque<Vec<u8>>, key: &LinkKey, nr: u8) {
    for f in pending.iter_mut().rev() {
        let Some(h) = head(f) else { continue };
        if &h.key != key {
            continue;
        }
        if is_barrier(h.control) {
            break;
        }
        if let Control::I { .. } | Control::RR { .. } | Control::RNR { .. } = h.control {
            f[h.at] = (f[h.at] & 0x1F) | ((nr & 7) << 5);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use hamterm_ax25::callsign::Digi;
    use hamterm_ax25::frame::Frame;

    fn frame_to(dest: &str, via: &[&str], control: Control) -> Vec<u8> {
        let info = if matches!(control, Control::I { .. }) {
            b"hallo".to_vec()
        } else {
            Vec::new()
        };
        Frame {
            addr: Address {
                dest: Callsign::parse(dest).unwrap(),
                src: Callsign::parse("OE2WAO").unwrap(),
                digis: via
                    .iter()
                    .map(|d| Digi {
                        call: Callsign::parse(d).unwrap(),
                        repeated: false,
                    })
                    .collect(),
                command: !matches!(
                    control,
                    Control::RR { .. } | Control::RNR { .. } | Control::REJ { .. }
                ),
            },
            control,
            pid: matches!(control, Control::I { .. }).then_some(0xF0),
            info,
        }
        .encode()
    }

    fn f(control: Control) -> Vec<u8> {
        frame_to("OE2XZR-8", &[], control)
    }

    fn controls(q: &VecDeque<Vec<u8>>) -> Vec<Control> {
        q.iter().map(|x| head(x).unwrap().control).collect()
    }

    fn run(frames: Vec<Vec<u8>>) -> VecDeque<Vec<u8>> {
        let mut q = VecDeque::new();
        for x in frames {
            enqueue(&mut q, x);
        }
        q
    }

    const fn rr(nr: u8) -> Control {
        Control::RR { nr, pf: false }
    }
    const fn rej(nr: u8) -> Control {
        Control::REJ { nr, pf: false }
    }
    const fn rnr(nr: u8) -> Control {
        Control::RNR { nr, pf: false }
    }
    const fn i(ns: u8, nr: u8) -> Control {
        Control::I { ns, nr, p: false }
    }

    #[test]
    fn rrs_merge_into_last() {
        let q = run(vec![f(rr(2)), f(rr(3)), f(rr(4))]);
        assert_eq!(controls(&q), vec![rr(4)]);
    }

    #[test]
    fn rej_stays_before_rr_with_same_nr() {
        let q = run(vec![f(rr(4)), f(rej(5)), f(rr(5))]);
        assert_eq!(controls(&q), vec![rej(5)]);
    }

    #[test]
    fn rr_with_newer_nr_replaces_rej() {
        // Lücke inzwischen gefüllt: die Aufforderung ist überholt.
        let q = run(vec![f(rej(5)), f(rr(7))]);
        assert_eq!(controls(&q), vec![rr(7)]);
    }

    #[test]
    fn rnr_after_rej_with_same_nr_keeps_both() {
        let q = run(vec![f(rej(5)), f(rnr(5))]);
        assert_eq!(controls(&q), vec![rej(5), rnr(5)]);
    }

    #[test]
    fn rej_replaces_rr_and_rnr_replaces_rr() {
        assert_eq!(controls(&run(vec![f(rr(3)), f(rej(3))])), vec![rej(3)]);
        assert_eq!(controls(&run(vec![f(rr(3)), f(rnr(4))])), vec![rnr(4)]);
        assert_eq!(controls(&run(vec![f(rnr(3)), f(rr(4))])), vec![rr(4)]);
    }

    /// Abfrage (Kommando mit P) bzw. Antwort mit F.
    fn poll(c: Control) -> Vec<u8> {
        let mut x = f(c);
        // Kommando: C-Bit beim Ziel gesetzt, bei der Quelle gelöscht.
        x[6] |= 0x80;
        x[13] &= 0x7F;
        assert!(head(&x).unwrap().command);
        x
    }
    const fn rr_pf(nr: u8) -> Control {
        Control::RR { nr, pf: true }
    }

    #[test]
    fn final_gets_newest_nr_and_makes_plain_rr_redundant() {
        // RR F=1 (Antwort auf eine Abfrage) bleibt, trägt aber die neueste N(R).
        let q = run(vec![f(rr_pf(2)), f(rr(3))]);
        assert_eq!(controls(&q), vec![rr_pf(3)]);
    }

    #[test]
    fn plain_rr_before_poll_dropped() {
        let q = run(vec![f(rr(3)), poll(rr_pf(4))]);
        assert_eq!(controls(&q), vec![rr_pf(4)]);
    }

    #[test]
    fn repeated_polls_while_channel_busy_become_one() {
        // Mitschnitt 9k6 OE2XZR: T1 läuft ab, während die Gegenstelle sendet;
        // hinaus gingen RR2+, RR7, RR0+, RR1. Richtig ist eine Abfrage mit
        // der neuesten N(R).
        let q = run(vec![poll(rr_pf(2)), f(rr(7)), poll(rr_pf(0)), f(rr(1))]);
        assert_eq!(controls(&q), vec![rr_pf(1)]);
        assert!(head(&q[0]).unwrap().command);
    }

    #[test]
    fn rnr_poll_replaces_waiting_rr_poll() {
        let rnr_p = Control::RNR { nr: 5, pf: true };
        let q = run(vec![poll(rr_pf(2)), poll(rnr_p)]);
        assert_eq!(controls(&q), vec![rnr_p]);
    }

    #[test]
    fn rej_not_refreshed_by_poll() {
        let q = run(vec![f(rej(3)), poll(rr_pf(3))]);
        assert_eq!(controls(&q), vec![rej(3), rr_pf(3)]);
        // REJ behält seine N(R), auch wenn später mehr angekommen ist.
        let q = run(vec![f(rej(3)), poll(rr_pf(5))]);
        assert_eq!(controls(&q), vec![rej(3), rr_pf(5)]);
    }

    #[test]
    fn poll_across_u_frame_kept() {
        let q = run(vec![
            poll(rr_pf(2)),
            f(Control::SABM { p: true }),
            poll(rr_pf(0)),
        ]);
        assert_eq!(
            controls(&q),
            vec![rr_pf(2), Control::SABM { p: true }, rr_pf(0)]
        );
    }

    #[test]
    fn replaced_in_place() {
        let q = run(vec![f(rr(1)), f(Control::UI { pf: false }), f(rr(2))]);
        assert_eq!(controls(&q), vec![rr(2), Control::UI { pf: false }]);
    }

    #[test]
    fn other_links_untouched() {
        let q = run(vec![
            f(rr(1)),
            frame_to("OE2XZR-8", &["OE2XGR"], rr(5)),
            frame_to("DB0ABC", &[], rr(6)),
            f(rr(2)),
        ]);
        assert_eq!(controls(&q), vec![rr(2), rr(5), rr(6)]);
    }

    #[test]
    fn waiting_i_frames_get_newest_nr() {
        let q = run(vec![f(i(0, 1)), f(i(1, 1)), f(rr(3))]);
        assert_eq!(controls(&q), vec![i(0, 3), i(1, 3), rr(3)]);
        // Inhalt bleibt erhalten.
        let back = Frame::decode(&q[1]).unwrap();
        assert_eq!(back.info, b"hallo");
        assert_eq!(back.pid, Some(0xF0));
        // Auch ein neues I-Frame frischt auf.
        let q = run(vec![f(i(0, 1)), f(i(1, 4))]);
        assert_eq!(controls(&q), vec![i(0, 4), i(1, 4)]);
    }

    #[test]
    fn poll_bit_of_i_frame_kept_when_refreshed() {
        let ip = Control::I {
            ns: 2,
            nr: 0,
            p: true,
        };
        let q = run(vec![f(ip), f(rr(5))]);
        assert_eq!(
            controls(&q)[0],
            Control::I {
                ns: 2,
                nr: 5,
                p: true
            }
        );
    }

    #[test]
    fn u_frame_separates() {
        let q = run(vec![
            f(rr(3)),
            f(i(0, 3)),
            f(Control::SABM { p: true }),
            f(rr(0)),
        ]);
        assert_eq!(
            controls(&q),
            vec![rr(3), i(0, 3), Control::SABM { p: true }, rr(0)]
        );
    }

    #[test]
    fn unreadable_frames_appended() {
        let q = run(vec![vec![1, 2, 3], f(rr(1)), vec![4], f(rr(2))]);
        assert_eq!(q.len(), 3);
        assert_eq!(q[0], vec![1, 2, 3]);
        assert_eq!(head(&q[1]).unwrap().control, rr(2));
    }
}
