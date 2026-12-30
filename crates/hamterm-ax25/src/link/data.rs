//! Datenübertragung: I-Frames mit Fenster (MAXFRAME), Modulo-8-Folgenummern,
//! verzögerte Bestätigung (T2), REJ, RNR, Wiederholung über T1/Abfrage.
//!
//! Framesammler (Empfang): Intakte I-Frames außer Folge werden je N(S)
//! zurückgehalten und erst lückenlos in Reihenfolge ausgegeben; danach
//! bestätigt ein RR bis zum letzten. Wiederholungen und verspätete Kopien
//! schon angenommener Frames werden am Inhalt erkannt und nie zurückgehalten.
//!
//! Probeversuch (Senden): Nach REJ geht zuerst nur der fehlende Frame mit
//! P=1 hinaus; die Antwort-N(R) zeigt, ob die Gegenstelle gesammelt hat.
//! Bleibt das zweimal aus, wird für die Verbindung wieder vollständig ab
//! N(R) wiederholt (Go-back-N).
//!
//! Der Sendepuffer `txq` enthält vorn die `outstanding()` gesendeten,
//! unbestätigten Frames (N(S) = V(A), V(A)+1, …), dahinter die noch nicht
//! gesendeten. Neue I-Frames gehen nur im Zustand `Connected` hinaus, wenn die
//! Gegenstelle nicht belegt ist und das Fenster (MAXFRAME, max. 7) Platz hat.
//!
//! Setzt die Gegenstelle die Verbindung mit SABM zurück, bleiben
//! unbestätigte Frames im Sendepuffer und werden ab N(S)=0 erneut gesendet.
//! Das weicht von AX.25 2.2 ab (dort wird der Puffer verworfen) und
//! vermeidet stillen Datenverlust. Ein Zurücksetzen nach Datenaustausch
//! (SABM der Gegenstelle, unerwartetes UA → eigener Neuaufbau) wird als
//! `LinkOutput::Reset` gemeldet.

use super::connect::debug;
use super::{Link, LinkOutput, LinkState, SendId};
use crate::{Control, Frame};

/// Verzögerung der Bestätigung nach einem I-Frame in Folge.
pub const T2_MS: u64 = 200;
/// So lange nach einer vollen Bestätigung gesammelter Frames gilt ein FRMR
/// oder Neuaufbau der Gegenstelle als Ablehnung dieser Bestätigung.
const GAP_ACK_GUARD_MS: u64 = 30_000;
/// PID „kein Layer 3“ für alle I-Frames.
const PID_NO_L3: u8 = 0xF0;

/// Ein Frame-Inhalt im Sendepuffer.
#[derive(Debug)]
pub(super) struct Chunk {
    data: Vec<u8>,
    id: SendId,
    /// Letzter Frame des `send`-Aufrufs: seine Bestätigung meldet `Delivered`.
    last: bool,
    /// Bereits in `tx_bytes` gezählt (Wiederholungen zählen nicht erneut).
    counted: bool,
}

/// Größter Abstand eines zurückgehaltenen Frames hinter V(R): Die
/// Gegenstelle sendet höchstens 7 Frames ab ihrem V(A) (Modulo 8).
const HOLD_MAX: u8 = 6;

/// Abstand `b - a` modulo 8.
fn mod8_diff(b: u8, a: u8) -> u8 {
    b.wrapping_sub(a) & 7
}

impl Link {
    /// Anzahl gesendeter, unbestätigter I-Frames: V(S) - V(A) mod 8.
    pub(super) fn outstanding(&self) -> u8 {
        mod8_diff(self.vs, self.va)
    }

    /// On-Air-Byte der gesendeten, unbestätigten I-Frames.
    pub(super) fn outstanding_bytes(&self) -> u64 {
        let per_frame = self.command_bytes();
        self.txq
            .iter()
            .take(usize::from(self.outstanding()))
            .map(|c| c.data.len() as u64 + per_frame)
            .sum()
    }

    /// Eingestelltes Fenster (MAXFRAME, 1..=7).
    pub(super) fn max_window(&self) -> u8 {
        self.params.maxframe.clamp(1, 7)
    }

    /// Wirksames Fenster: `cwnd`, höchstens der eingestellte Wert.
    pub(super) fn window(&self) -> u8 {
        self.cwnd.clamp(1, self.max_window())
    }

    /// Verlust (T1 mit unbestätigten Frames): Fenster halbieren, höchstens
    /// einmal je Verlustereignis (bis eine Bestätigung V(A) vorrückt).
    /// REJ verkleinert das Fenster nicht (Wiederholung ab N(R) genügt).
    pub(super) fn window_loss(&mut self, out: &mut Vec<LinkOutput>) {
        if self.cwnd_loss {
            return;
        }
        self.cwnd_loss = true;
        let new = (self.window() / 2).max(1);
        if new != self.cwnd {
            debug(out, format!("Verlust → Fenster {} → {new}", self.window()));
        }
        self.cwnd = new;
    }

    /// `n` Frames wurden bestätigt: Verlustereignis beendet; das Fenster
    /// wächst je bestätigtem Frame um 1 bis zum eingestellten Wert.
    fn window_acked(&mut self, n: u8) {
        if n == 0 {
            return;
        }
        self.cwnd_loss = false;
        self.cwnd = self.cwnd.saturating_add(n).min(self.max_window());
    }

    /// Teilt `data` in Frames zu höchstens `size` Bytes.
    pub(super) fn on_send(
        &mut self,
        data: &[u8],
        size: usize,
        out: &mut Vec<LinkOutput>,
    ) -> SendId {
        let id = SendId(self.next_id);
        self.next_id += 1;
        if data.is_empty() {
            out.push(LinkOutput::Delivered(id));
            return id;
        }
        let size = size.max(1);
        let count = data.len().div_ceil(size);
        for (i, part) in data.chunks(size).enumerate() {
            self.txq.push_back(Chunk {
                data: part.to_vec(),
                id,
                last: i + 1 == count,
                counted: false,
            });
        }
        if self.state != LinkState::Connected {
            debug(
                out,
                format!(
                    "{count} Frames gepuffert (Zustand {:?}), Senden nach Verbindungsaufbau",
                    self.state
                ),
            );
        }
        id
    }

    /// Sendet den ersten noch nicht gesendeten Frame des Puffers mit
    /// N(S) = V(S), N(R) = V(R) und erhöht V(S).
    fn send_next_iframe(&mut self, out: &mut Vec<LinkOutput>) {
        let k = usize::from(self.outstanding());
        if self.send_iframe_at(k, self.vs, false, out) {
            self.vs = (self.vs + 1) & 7;
            if mod8_diff(self.vs, self.va) > mod8_diff(self.vs_high, self.va) {
                self.vs_high = self.vs;
            }
        }
    }

    /// Sendet den Frame an Stelle `k` des Sendepuffers mit N(S) = `ns`,
    /// N(R) = V(R). Liefert `false`, wenn es die Stelle nicht gibt.
    fn send_iframe_at(&mut self, k: usize, ns: u8, p: bool, out: &mut Vec<LinkOutput>) -> bool {
        let Some(chunk) = self.txq.get_mut(k) else {
            return false;
        };
        let info = chunk.data.clone();
        if !chunk.counted {
            chunk.counted = true;
            self.stats.tx_bytes += info.len() as u64;
        }
        let mut f: Frame = self.frame(
            Control::I {
                ns,
                nr: self.rx_ack,
                p,
            },
            true,
        );
        f.pid = Some(PID_NO_L3);
        f.info = info;
        self.transmit_frame(f, out);
        true
    }

    /// Probeversuch nach REJ: nur den fehlenden Frame N(S) = V(A) mit
    /// Abfrage wiederholen. Die Antwort (N(R)) zeigt, wie weit die
    /// Gegenstelle schon ist; hat sie Frames dahinter gesammelt, entfällt
    /// deren Wiederholung. Weiter geht es wie nach jeder Abfrage
    /// (`TimerRecovery`): Wiederholung ab der gemeldeten N(R).
    fn probe_retransmit(&mut self, now: u64, out: &mut Vec<LinkOutput>) {
        debug(
            out,
            format!(
                "Wiederholung nur N(S)={} mit Abfrage ({} Frames offen, Probeversuch)",
                self.va,
                self.outstanding()
            ),
        );
        self.rtt_iframe = None;
        self.send_iframe_at(0, self.va, true, out);
        self.stats.retries += 1;
        self.probe = Some(self.va);
        self.tries = 1;
        self.rtt_start = None;
        self.start_t1(now);
        self.set_state(LinkState::TimerRecovery, out);
    }

    /// Wertet die Antwort auf einen Probeversuch aus: N(R) über den
    /// wiederholten Frame hinaus heißt, die Gegenstelle sammelt. Bleibt das
    /// zweimal aus, wird für die Verbindung wieder vollständig wiederholt.
    fn probe_result(&mut self, nr: u8, out: &mut Vec<LinkOutput>) {
        let Some(p) = self.probe.take() else {
            return;
        };
        let reach = mod8_diff(nr, p);
        if reach >= 2 {
            if self.peer_collects != Some(true) {
                debug(
                    out,
                    format!(
                        "Gegenstelle sammelt (N(R)={nr} nach Probe N(S)={p}) → nur Fehlendes wiederholen"
                    ),
                );
            }
            self.peer_collects = Some(true);
        } else if reach == 1 && self.peer_collects.is_none() {
            self.probe_misses += 1;
            if self.probe_misses >= 2 {
                debug(
                    out,
                    "Gegenstelle sammelt nicht → Wiederholung wieder vollständig ab N(R)"
                        .to_string(),
                );
                self.peer_collects = Some(false);
            }
        }
    }

    /// Nimmt einen I-Frame in Folge an (V(R) rückt vor) und gibt ihn aus.
    fn accept_in_seq(&mut self, info: Vec<u8>, out: &mut Vec<LinkOutput>) {
        self.rx_last[usize::from(self.vr)] = Some(info.clone());
        self.vr = (self.vr + 1) & 7;
        self.iframe_in_seq = true;
        if !info.is_empty() {
            self.stats.rx_bytes += info.len() as u64;
            out.push(LinkOutput::Data(info));
        }
    }

    /// Sendet neue I-Frames, soweit Zustand, Gegenstelle und Fenster es
    /// erlauben. Bestätigt dabei huckepack (N(R)), T2 entfällt.
    pub(super) fn push_iframes(&mut self, now: u64, out: &mut Vec<LinkOutput>) {
        if self.state != LinkState::Connected || self.peer_busy {
            return;
        }
        let mut last = None;
        while self.outstanding() < self.window() && usize::from(self.outstanding()) < self.txq.len()
        {
            last = Some(self.vs);
            self.send_next_iframe(out);
        }
        let sent = last.is_some();
        // Gemessen wird der letzte Frame des Schubs (auf Simplex-Funk
        // bestätigt die Gegenstelle erst nach dem ganzen Schub), mit allen
        // unbestätigten Byte einschließlich ihm; nur, wenn keine Messung
        // läuft.
        if let (Some(ns), None) = (last, self.rtt_iframe) {
            self.rtt_iframe = Some((ns, now, self.outstanding_bytes()));
        }
        if sent && self.t1.is_none() {
            self.start_t1(now);
        }
    }

    /// Wiederholt alle unbestätigten Frames ab V(A) und startet T1 neu.
    fn retransmit(&mut self, now: u64, out: &mut Vec<LinkOutput>) {
        let n = self.outstanding();
        if n == 0 {
            return;
        }
        debug(
            out,
            format!("Wiederholung ab N(S)={} ({} Frames)", self.va, n),
        );
        self.vs = self.va;
        // Karn: keine RTT-Messung über wiederholte Frames.
        self.rtt_iframe = None;
        // Höchstens das (nach Verlust verkleinerte) Fenster; der Rest geht
        // später über `push_iframes`.
        let n = n.min(self.window());
        for _ in 0..n {
            self.send_next_iframe(out);
        }
        self.stats.retries += u32::from(n);
        self.start_t1(now);
    }

    /// Verarbeitet N(R): bestätigt Frames bis N(R) - 1 und meldet fertige
    /// `send`-Aufrufe. Liefert die Zahl bestätigter Frames oder `None`, wenn
    /// N(R) außerhalb von V(A)..=V(S) liegt (ignoriert, kein FRMR).
    fn ack_through(&mut self, nr: u8, now: u64, out: &mut Vec<LinkOutput>) -> Option<u8> {
        let n = mod8_diff(nr, self.va);
        if n > self.outstanding() {
            // Nach einer Wiederholung mit kleinerem Fenster (V(S) zurück auf
            // V(A)) kann eine sammelnde Gegenstelle Frames bestätigen, die
            // wir vorher schon gesendet hatten: gültig bis zum höchsten V(S).
            if n <= mod8_diff(self.vs_high, self.va) && usize::from(n) <= self.txq.len() {
                debug(
                    out,
                    format!(
                        "N(R)={nr} bestätigt auch früher gesendete Frames (V(S) {} → {nr})",
                        self.vs
                    ),
                );
                self.vs = nr & 7;
            } else {
                debug(
                    out,
                    format!(
                        "Ungültige N(R)={nr} ignoriert (V(A)={}, V(S)={})",
                        self.va, self.vs
                    ),
                );
                return None;
            }
        }
        if let Some((ns, start, bytes)) = self.rtt_iframe {
            if mod8_diff(ns, self.va) < n {
                self.rtt_iframe = None;
                self.add_rtt_sample(bytes, now.saturating_sub(start));
            }
        }
        for _ in 0..n {
            if let Some(chunk) = self.txq.pop_front() {
                if chunk.last {
                    out.push(LinkOutput::Delivered(chunk.id));
                }
            }
        }
        self.va = nr & 7;
        if n > 0 {
            self.peer_acked = true;
            self.window_acked(n);
        }
        Some(n)
    }

    /// T1-Verwaltung im Zustand `Connected` nach einer Bestätigung.
    fn after_ack(&mut self, acked: u8, now: u64) {
        if self.outstanding() == 0 {
            self.t1 = None;
        } else if acked > 0 {
            self.start_t1(now);
        }
        // Gegenstelle belegt: T1 weiterlaufen lassen, damit abgefragt wird.
        if self.peer_busy && self.t1.is_none() {
            self.start_t1(now);
        }
    }

    pub(super) fn rx_iframe(
        &mut self,
        frame: &Frame,
        ns: u8,
        nr: u8,
        p: bool,
        now: u64,
        out: &mut Vec<LinkOutput>,
    ) {
        if let Some(acked) = self.ack_through(nr, now, out) {
            if self.state == LinkState::Connected {
                self.after_ack(acked, now);
            }
        }
        if ns == self.vr {
            self.accept_in_seq(frame.info.clone(), out);
            // Die Gegenstelle hat diesen Frame gesendet: bis hier ist unsere
            // Bestätigung für sie gültig.
            self.rx_ack = self.vr;
            // Probeversuch: genau der per REJ angeforderte Frame mit P=1. Die
            // Gegenstelle hat V(S) dabei nicht zurückgesetzt, alles Gesammelte
            // darf bestätigt werden.
            let probe = p && self.rej_nr == Some(ns);
            // Framesammler: zurückgehaltene Frames dahinter lückenlos ausgeben.
            let mut drained = 0;
            while let Some(info) = self.rx_hold[usize::from(self.vr)].take() {
                self.accept_in_seq(info, out);
                drained += 1;
            }
            if drained > 0 {
                if probe {
                    self.rx_ack = self.vr;
                }
                // Ohne Probeversuch: abwarten, ob die Gegenstelle der Reihe
                // nach weiter wiederholt (V(S) zurückgesetzt). Bestätigt wird
                // dann höchstens bis V(R), also bis zum letzten lückenlos
                // gesammelten Frame, nie über eine weitere Lücke hinweg.
                if !probe && !p && self.rx_ack != self.vr && !self.peer_rewinds {
                    let wait = self.gap_ack_wait();
                    self.gap_ack = Some((self.vr, now.saturating_add(wait)));
                }
                let ack = if self.rx_ack == self.vr {
                    String::new()
                } else if self.gap_ack.is_some() {
                    format!(
                        ", bestätigt bis N(R)={}, wenn die Gegenstelle nur diesen Frame wiederholt",
                        self.vr
                    )
                } else {
                    format!(
                        ", Bestätigung bis N(R)={}, bis die Gegenstelle sie wiederholt",
                        self.rx_ack
                    )
                };
                debug(
                    out,
                    format!(
                        "Lücke gefüllt: {drained} zurückgehaltene Frames ausgegeben, weiter ab N(R)={}{ack}",
                        self.vr
                    ),
                );
            }
            // Der angeforderte Frame ist da: Das REJ ist erledigt. Eine Lücke
            // dahinter füllt meist die laufende Wiederholung der Gegenstelle.
            // Kommt stattdessen wieder ein Frame außer der Reihe, ging bei
            // der Wiederholung erneut einer verloren → neues REJ (sonst
            // Stillstand bis zur Abfrage der Gegenstelle nach ihrem T1).
            self.rej_sent = false;
            self.rej_nr = None;
            if p {
                let nr = self.rx_ack;
                self.respond(Control::RR { nr, pf: true }, out);
            } else if self.t2.is_none() {
                self.t2 = Some(now.saturating_add(T2_MS));
            }
        } else {
            // Schon angenommener und ausgegebener Frame, den die Gegenstelle
            // nach dem Zurücksetzen von V(S) wiederholt: Bestätigung rückt
            // nach (ohne REJ).
            let behind = mod8_diff(ns, self.rx_ack) < mod8_diff(self.vr, self.rx_ack)
                && self.rx_last[usize::from(ns)].as_deref() == Some(frame.info.as_slice());
            if behind && self.gap_ack.take().is_some() {
                debug(
                    out,
                    "Gegenstelle wiederholt der Reihe nach (V(S) zurückgesetzt) → Bestätigung folgt ihren Wiederholungen".to_string(),
                );
            }
            let held = !behind && self.hold_out_of_seq(ns, &frame.info, out);
            if held {
                // Ein neuer Frame hinter V(R): die Gegenstelle ist mit V(S)
                // mindestens dort, V(R) zu bestätigen ist gültig.
                self.rx_ack = self.vr;
            } else if behind {
                self.rx_ack = (ns + 1) & 7;
                debug(
                    out,
                    format!(
                        "I-Frame N(S)={ns} schon ausgegeben (Wiederholung) → Bestätigung bis N(R)={}",
                        self.rx_ack
                    ),
                );
            }
            let nr = self.rx_ack;
            let what = if held { "zurückgehalten" } else { "verworfen" };
            if p {
                // Abfrage mit I-Frame (oft eine Wiederholung, weil unsere
                // Bestätigung verloren ging): RR F=1 mit V(R). Der Absender
                // wiederholt danach ohnehin ab N(R); ein REJ dazu löste eine
                // zweite Wiederholung aus.
                debug(out, format!("I-Abfrage N(S)={ns} ({what}) → RR {nr} F=1"));
                self.respond(Control::RR { nr, pf: true }, out);
            } else if behind {
                if self.t2.is_none() {
                    self.t2 = Some(now.saturating_add(T2_MS));
                }
            } else if !self.rej_sent {
                debug(out, format!("Lücke vor N(S)={ns} ({what}) → REJ {nr}"));
                self.rej_sent = true;
                self.rej_nr = Some(nr);
                self.respond(Control::REJ { nr, pf: false }, out);
            }
        }
    }

    /// Framesammler: hält einen I-Frame außer Folge zurück, wenn er ein
    /// neuer Frame hinter einer Lücke ist. Modulo 8 sieht eine Wiederholung
    /// eines schon angenommenen Frames (unsere Bestätigung ging verloren)
    /// oder eine verspätete Kopie (Digi-Echo, doppeltes Datagramm) genauso
    /// aus. Beide gleichen dem zuletzt mit diesem N(S) angenommenen Frame;
    /// dann wird verworfen wie ohne Sammler, nie falsch eingeordnet. Ein neuer
    /// Frame mit zufällig gleichem Inhalt wird ebenfalls verworfen (kommt mit
    /// der Wiederholung).
    fn hold_out_of_seq(&mut self, ns: u8, info: &[u8], out: &mut Vec<LinkOutput>) -> bool {
        let nr = self.vr;
        let k = mod8_diff(ns, nr);
        let seen = self.rx_last[usize::from(ns)].as_deref() == Some(info);
        if k > HOLD_MAX || seen {
            let why = if seen {
                ", gleicht schon Angenommenem"
            } else {
                ""
            };
            debug(
                out,
                format!("I-Frame außer Folge (N(S)={ns}, erwartet {nr}{why}) verworfen"),
            );
            return false;
        }
        let slot = &mut self.rx_hold[usize::from(ns)];
        if slot.is_none() {
            *slot = Some(info.to_vec());
            debug(
                out,
                format!("I-Frame außer Folge (N(S)={ns}, erwartet {nr}) zurückgehalten"),
            );
        } else {
            debug(out, format!("I-Frame N(S)={ns} ist schon zurückgehalten"));
        }
        true
    }

    pub(super) fn rx_supervisory(
        &mut self,
        control: Control,
        command: bool,
        now: u64,
        out: &mut Vec<LinkOutput>,
    ) {
        let (nr, pf, busy, rej) = match control {
            Control::RR { nr, pf } => (nr, pf, false, false),
            Control::RNR { nr, pf } => (nr, pf, true, false),
            Control::REJ { nr, pf } => (nr, pf, false, true),
            _ => return,
        };
        if busy && !self.peer_busy {
            debug(
                out,
                "Gegenstelle belegt (RNR) → Senden angehalten".to_string(),
            );
        } else if !busy && self.peer_busy {
            debug(
                out,
                "Gegenstelle wieder bereit → Senden fortgesetzt".to_string(),
            );
        }
        self.peer_busy = busy;
        let acked = self.ack_through(nr, now, out);
        if !command && pf && acked.is_some() {
            self.probe_result(nr, out);
        }
        if command && pf {
            // Abfrage der Gegenstelle sofort beantworten (nie belegt).
            let nr = self.rx_ack;
            self.respond(Control::RR { nr, pf: true }, out);
        }
        if self.state == LinkState::TimerRecovery {
            // Eine Antwort mit ungültiger N(R) gilt nicht als Antwort auf die
            // Abfrage: weiter abfragen, bis N2 erreicht ist (sonst Livelock).
            if !command && pf && acked.is_some() {
                self.sample_rtt(now);
                debug(out, "Abfrage beantwortet".to_string());
                self.enter_connected(now, out);
                if self.outstanding() > 0 && !self.peer_busy {
                    self.retransmit(now, out);
                } else {
                    // Alles bestätigt, oder Gegenstelle belegt → T1 weiter.
                    self.after_ack(0, now);
                }
            }
            return;
        }
        if self.state != LinkState::Connected {
            return;
        }
        match acked {
            Some(_) if rej => {
                debug(out, format!("REJ von Gegenstelle (N(R)={nr})"));
                if self.outstanding() > 1 && !self.peer_busy && self.peer_collects != Some(false) {
                    self.probe_retransmit(now, out);
                } else if self.outstanding() > 0 {
                    self.retransmit(now, out);
                } else {
                    self.t1 = None;
                }
            }
            Some(n) => self.after_ack(n, now),
            None => self.after_ack(0, now),
        }
    }

    /// Wartezeit nach dem Lückenfüller: T2 plus Sendezeit eines vollen
    /// Frames bei der Funk-Datenrate (der nächste Frame einer Wiederholung
    /// der Reihe nach muss bis dahin da sein) plus Zuschlag.
    fn gap_ack_wait(&self) -> u64 {
        let baud = u64::from(self.params.radio_baud.max(300));
        let bytes = self.params.paclen as u64 + 20;
        // 8 Bit je Byte, gut 10 % für Bitstopfen und Flags.
        T2_MS + bytes * 8_800 / baud + 300
    }

    /// Entscheidung nach dem Lückenfüller: Kam keine weitere Wiederholung,
    /// bis zum letzten lückenlos gesammelten Frame bestätigen.
    pub(super) fn on_gap_ack(&mut self, now: u64, out: &mut Vec<LinkOutput>) {
        let Some((target, _)) = self.gap_ack.take() else {
            return;
        };
        if !matches!(self.state, LinkState::Connected | LinkState::TimerRecovery) {
            return;
        }
        if target == self.vr && self.rx_ack != self.vr && !self.peer_rewinds {
            self.rx_ack = self.vr;
            self.gap_ack_sent = Some(now);
            debug(
                out,
                format!(
                    "Gegenstelle hat nur den fehlenden Frame wiederholt → Bestätigung der gesammelten Frames bis N(R)={}",
                    self.vr
                ),
            );
        }
        let nr = self.rx_ack;
        self.respond(Control::RR { nr, pf: false }, out);
    }

    /// FRMR oder Neuaufbau der Gegenstelle kurz nach einer vollen Bestätigung
    /// gesammelter Frames: Sie hat V(S) doch zurückgesetzt. Für diese
    /// Verbindung künftig nur noch vorsichtig bestätigen. `true`, wenn es so war.
    pub(super) fn check_gap_ack_rejected(
        &mut self,
        what: &str,
        now: u64,
        out: &mut Vec<LinkOutput>,
    ) -> bool {
        let Some(t) = self.gap_ack_sent.take() else {
            return false;
        };
        if now.saturating_sub(t) > GAP_ACK_GUARD_MS {
            return false;
        }
        self.peer_rewinds = true;
        debug(
            out,
            format!(
                "{what} der Gegenstelle nach Bestätigung gesammelter Frames → für diese Verbindung nur noch bis zu ihren Wiederholungen bestätigen"
            ),
        );
        true
    }

    /// T2 abgelaufen: verzögerte Bestätigung als RR-Antwort senden. Steht die
    /// Entscheidung nach einem Lückenfüller noch aus, sendet diese.
    pub(super) fn on_t2(&mut self, out: &mut Vec<LinkOutput>) {
        if self.gap_ack.is_some() {
            return;
        }
        if matches!(self.state, LinkState::Connected | LinkState::TimerRecovery) {
            let nr = self.rx_ack;
            self.respond(Control::RR { nr, pf: false }, out);
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::link::*;
    use crate::{Address, Callsign, Control, Frame};

    fn cs(s: &str) -> Callsign {
        Callsign::parse(s).unwrap()
    }

    fn peer_frame(control: Control, command: bool, info: &[u8]) -> Frame {
        let pid = matches!(control, Control::I { .. }).then_some(0xF0);
        Frame {
            addr: Address {
                dest: cs("OE2WAO-1"),
                src: cs("OE5DXL"),
                digis: vec![],
                command,
            },
            control,
            pid,
            info: info.to_vec(),
        }
    }

    /// Verbunden bei t=0 (UA sofort, RTT 0).
    fn link_with_connected(params: LinkParams) -> Link {
        let mut l = Link::new(cs("OE2WAO-1"), cs("OE5DXL"), vec![], params);
        l.connect(0);
        l.receive(&peer_frame(Control::UA { f: true }, false, &[]), 0);
        assert_eq!(l.state(), LinkState::Connected);
        l
    }

    fn connected_link() -> Link {
        link_with_connected(LinkParams::default())
    }

    fn rr_from_peer(nr: u8) -> Frame {
        peer_frame(Control::RR { nr, pf: false }, false, &[])
    }

    /// Antwort der Gegenstelle auf unsere Abfrage (RR, F=1).
    fn rr_response_f(nr: u8) -> Frame {
        peer_frame(Control::RR { nr, pf: true }, false, &[])
    }

    fn i_from_peer(ns: u8, nr: u8, info: &[u8]) -> Frame {
        peer_frame(Control::I { ns, nr, p: false }, true, info)
    }

    fn frames(out: &[LinkOutput]) -> Vec<Frame> {
        out.iter()
            .filter_map(|o| match o {
                LinkOutput::Transmit(f) => Some(f.clone()),
                _ => None,
            })
            .collect()
    }

    fn i_frames(out: &[LinkOutput]) -> Vec<Frame> {
        frames(out)
            .into_iter()
            .filter(|f| matches!(f.control, Control::I { .. }))
            .collect()
    }

    fn ns_list(out: &[LinkOutput]) -> Vec<u8> {
        i_frames(out)
            .iter()
            .map(|f| match f.control {
                Control::I { ns, .. } => ns,
                _ => unreachable!(),
            })
            .collect()
    }

    fn tx(out: &[LinkOutput]) -> Vec<Control> {
        frames(out).into_iter().map(|f| f.control).collect()
    }

    fn debug_contains(out: &[LinkOutput], needle: &str) -> bool {
        out.iter()
            .any(|o| matches!(o, LinkOutput::Debug(s) if s.contains(needle)))
    }

    fn delivered(out: &[LinkOutput]) -> Vec<SendId> {
        out.iter()
            .filter_map(|o| match o {
                LinkOutput::Delivered(id) => Some(*id),
                _ => None,
            })
            .collect()
    }

    // --- Tests aus dem Brief ---

    #[test]
    fn send_splits_by_paclen() {
        let mut l = connected_link(); // paclen 256
        let (_, out) = l.send(&[b'x'; 600], 0);
        let i = i_frames(&out);
        assert_eq!(
            i.iter().map(|f| f.info.len()).collect::<Vec<_>>(),
            vec![256, 256, 88]
        );
    }

    #[test]
    fn send_whole_ignores_paclen() {
        let params = LinkParams {
            paclen: 2,
            ..LinkParams::default()
        };
        let mut l = link_with_connected(params);
        let (_, out) = l.send_whole(b"#ABORT#\r", 0);
        let i = i_frames(&out);
        assert_eq!(i.len(), 1);
        assert_eq!(i[0].info, b"#ABORT#\r");
    }

    #[test]
    fn window_halves_on_t1_expiry() {
        let mut l = link_with_connected(LinkParams {
            maxframe: 4,
            paclen: 10,
            ..Default::default()
        });
        let (_, out) = l.send(&[b'x'; 100], 0);
        assert_eq!(i_frames(&out).len(), 4);
        assert_eq!(l.stats().window, 4);
        let t1 = l.next_deadline().unwrap();
        l.tick(t1);
        assert_eq!(l.stats().window, 2);
        assert_eq!(l.stats().maxframe, 4);
        // Abfrage beantwortet, nichts bestätigt → höchstens 2 Frames wiederholt
        let out = l.receive(
            &peer_frame(Control::RR { nr: 0, pf: true }, false, &[]),
            t1 + 10,
        );
        assert_eq!(ns_list(&out), vec![0, 1]);
    }

    #[test]
    fn rej_does_not_shrink_window() {
        let mut l = link_with_connected(LinkParams {
            maxframe: 4,
            paclen: 10,
            ..Default::default()
        });
        let (_, out) = l.send(&[b'x'; 100], 0);
        assert_eq!(i_frames(&out).len(), 4);
        let out = l.receive(
            &peer_frame(Control::REJ { nr: 1, pf: false }, true, &[]),
            10,
        );
        assert_eq!(l.stats().window, 4);
        // Probeversuch: erst nur der fehlende Frame, mit Abfrage.
        assert_eq!(ns_list(&out), vec![1]);
        assert_eq!(
            tx(&out),
            vec![Control::I {
                ns: 1,
                nr: 0,
                p: true
            }]
        );
    }

    #[test]
    fn window_grows_back_after_clean_acks() {
        let mut l = link_with_connected(LinkParams {
            maxframe: 4,
            paclen: 10,
            ..Default::default()
        });
        l.send(&[b'x'; 200], 0);
        let t1 = l.next_deadline().unwrap();
        l.tick(t1);
        l.receive(
            &peer_frame(Control::RR { nr: 0, pf: true }, false, &[]),
            t1 + 1,
        );
        assert_eq!(l.stats().window, 2);
        // je bestätigtem Frame +1
        l.receive(&rr_from_peer(1), t1 + 2);
        assert_eq!(l.stats().window, 3);
        l.receive(&rr_from_peer(2), t1 + 3);
        assert_eq!(l.stats().window, 4);
    }

    #[test]
    fn window_never_exceeds_setting() {
        let mut l = link_with_connected(LinkParams {
            maxframe: 3,
            paclen: 10,
            ..Default::default()
        });
        l.send(&[b'x'; 200], 0);
        let mut nr = 0;
        for i in 0..6 {
            nr = (nr + 3) & 7;
            l.receive(&rr_from_peer(nr), 10 + i);
            assert_eq!(l.stats().window, 3);
        }
    }

    #[test]
    fn window_limits_outstanding() {
        let mut l = link_with_connected(LinkParams {
            maxframe: 4,
            paclen: 10,
            ..Default::default()
        });
        let (_, out) = l.send(&[b'x'; 100], 0);
        assert_eq!(i_frames(&out).len(), 4);
        let out = l.receive(&rr_from_peer(4), 10);
        assert_eq!(i_frames(&out).len(), 4);
    }

    #[test]
    fn delivered_after_full_ack() {
        let mut l = connected_link();
        let (id, _) = l.send(b"Hallo\r", 0);
        let out = l.receive(&rr_from_peer(1), 300);
        assert!(out.contains(&LinkOutput::Delivered(id)));
    }

    #[test]
    fn in_sequence_data_delivered_and_acked() {
        let mut l = connected_link();
        let out = l.receive(&i_from_peer(0, 0, b"Willkommen\r"), 5);
        assert!(out.contains(&LinkOutput::Data(b"Willkommen\r".to_vec())));
        let out = l.tick(l.next_deadline().unwrap());
        assert_eq!(tx(&out), vec![Control::RR { nr: 1, pf: false }]);
    }

    /// Praxis (OE2XZR über TH-D75): REJ 4, die Wiederholung bringt 4 und 5,
    /// 6 geht wieder verloren, dann kommt 0. Ohne neues REJ wartete hamterm
    /// still, bis die Gegenstelle nach T1 abfragte (5 s).
    #[test]
    fn new_gap_after_fulfilled_rej_sends_new_rej() {
        let mut l = connected_link();
        l.receive(&i_from_peer(0, 0, b"0"), 1);
        // 1 und 2 verloren, 3 kommt: zurückgehalten, REJ 1.
        let out = l.receive(&i_from_peer(3, 0, b"3"), 2);
        assert_eq!(tx(&out), vec![Control::REJ { nr: 1, pf: false }]);
        // Wiederholung: 1 kommt (REJ erledigt), 2 geht wieder verloren.
        let out = l.receive(&i_from_peer(1, 0, b"1"), 10);
        assert_eq!(data_of(&out), vec![b"1".to_vec()]);
        assert!(tx(&out).is_empty());
        // 4 kommt (jenseits der Lücke): neues REJ 2 sofort.
        let out = l.receive(&i_from_peer(4, 0, b"4"), 11);
        assert_eq!(tx(&out), vec![Control::REJ { nr: 2, pf: false }]);
        // Weitere Frames außer der Reihe: kein drittes REJ, solange 2 aussteht.
        let out = l.receive(&i_from_peer(5, 0, b"5"), 12);
        assert!(tx(&out).is_empty());
        // 2 kommt: alles lückenlos.
        let out = l.receive(&i_from_peer(2, 0, b"2"), 20);
        assert_eq!(
            data_of(&out),
            vec![b"2".to_vec(), b"3".to_vec(), b"4".to_vec(), b"5".to_vec()]
        );
    }

    /// Wie oben, aber nach dem erledigten REJ kommt ein schon
    /// zurückgehaltener Frame erneut: Auch er zeigt den neuen Verlust.
    #[test]
    fn held_frame_again_after_fulfilled_rej_sends_new_rej() {
        let mut l = connected_link();
        l.receive(&i_from_peer(0, 0, b"0"), 1);
        l.receive(&i_from_peer(3, 0, b"3"), 2);
        l.receive(&i_from_peer(1, 0, b"1"), 10);
        let out = l.receive(&i_from_peer(3, 0, b"3"), 11);
        assert_eq!(tx(&out), vec![Control::REJ { nr: 2, pf: false }]);
    }

    #[test]
    fn out_of_sequence_sends_rej_once() {
        let mut l = connected_link();
        let out = l.receive(&i_from_peer(1, 0, b"b"), 5);
        assert_eq!(tx(&out), vec![Control::REJ { nr: 0, pf: false }]);
        let out = l.receive(&i_from_peer(2, 0, b"c"), 6);
        assert!(tx(&out).is_empty());
    }

    #[test]
    fn rej_from_peer_retransmits_from_nr() {
        let mut l = link_with_connected(LinkParams {
            paclen: 1,
            ..Default::default()
        });
        let (_, out) = l.send(b"abc", 0);
        assert_eq!(ns_list(&out), vec![0, 1, 2]);
        let out = l.receive(
            &peer_frame(Control::REJ { nr: 1, pf: false }, false, &[]),
            100,
        );
        // Probeversuch: nur N(S)=1 mit Abfrage.
        let i = i_frames(&out);
        assert_eq!(ns_list(&out), vec![1]);
        assert_eq!(i[0].info, b"b");
        assert!(debug_contains(&out, "REJ"));
        assert_eq!(l.stats().retries, 1);
        assert_eq!(l.state(), LinkState::TimerRecovery);
        // Antwort N(R)=2: „c“ fehlt der Gegenstelle noch → ab 2 wiederholen.
        let out = l.receive(&rr_response_f(2), 150);
        assert_eq!(ns_list(&out), vec![2]);
        assert_eq!(i_frames(&out)[0].info, b"c");
        assert_eq!(l.state(), LinkState::Connected);
        // Danach bestätigt die Gegenstelle alles.
        let out = l.receive(&rr_from_peer(3), 200);
        assert_eq!(delivered(&out).len(), 1);
    }

    #[test]
    fn t1_retransmit_then_timeout() {
        let mut l = link_with_connected(LinkParams {
            n2: 3,
            ..Default::default()
        });
        l.send(b"x", 0);
        // T1 (RTT 0 → t1_min 1000) läuft ab → Abfrage, Timer-Recovery
        assert_eq!(l.next_deadline(), Some(1000));
        let out = l.tick(1000);
        assert_eq!(tx(&out), vec![Control::RR { nr: 0, pf: true }]);
        assert!(frames(&out)[0].addr.command);
        assert_eq!(l.state(), LinkState::TimerRecovery);
        let mut polls = 1;
        let mut last = vec![];
        while l.state() == LinkState::TimerRecovery {
            let now = l.next_deadline().unwrap();
            last = l.tick(now);
            polls += tx(&last)
                .iter()
                .filter(|c| matches!(c, Control::RR { pf: true, .. }))
                .count();
        }
        assert_eq!(polls, 3);
        assert_eq!(tx(&last), vec![Control::DISC { p: true }]);
        assert!(last.contains(&LinkOutput::Closed(DisconnectReason::Timeout)));
        assert!(last.contains(&LinkOutput::State(LinkState::Disconnected)));
        assert!(delivered(&last).is_empty());
        assert_eq!(l.next_deadline(), None);
    }

    /// Soundkarte: Frames warten im Port, solange der Kanal belegt ist. T1
    /// zählt ab dem echten Senden, sonst folgt die nächste Abfrage, bevor
    /// die erste hinaus ist (Mitschnitt 9k6: RR2+ und RR0+ in einem Durchgang).
    #[test]
    fn t1_restarts_when_port_really_sends() {
        let mut l = connected_link();
        l.send(b"x", 0);
        assert_eq!(l.next_deadline(), Some(1000));
        // I-Frame erst bei t=400 wirklich gesendet.
        l.frame_sent(
            Control::I {
                ns: 0,
                nr: 0,
                p: false,
            },
            true,
            400,
        );
        assert_eq!(l.next_deadline(), Some(1400));
        // T1 läuft ab → Abfrage; sie wartet, bis der Kanal frei ist (t=2500).
        let out = l.tick(1400);
        assert_eq!(tx(&out), vec![Control::RR { nr: 0, pf: true }]);
        let t1 = l.next_deadline().unwrap();
        l.frame_sent(Control::RR { nr: 0, pf: true }, true, 2500);
        assert_eq!(l.next_deadline(), Some(t1 + 2500 - 1400));
        // Rückmeldungen ohne P und Antworten verschieben T1 nicht.
        l.frame_sent(Control::RR { nr: 0, pf: false }, false, 3000);
        l.frame_sent(Control::RR { nr: 0, pf: true }, false, 3000);
        assert_eq!(l.next_deadline(), Some(t1 + 2500 - 1400));
    }

    /// Kanal belegt (DCD): T1 ruht. Die Gegenstelle sendet gerade, meist
    /// die Antwort; eine Abfrage käme ohnehin erst danach hinaus.
    #[test]
    fn t1_rests_while_channel_busy() {
        let mut l = connected_link();
        l.send(b"x", 0);
        assert_eq!(l.next_deadline(), Some(1000));
        l.channel_busy(true, 600);
        // Während DCD kein Ablauf …
        assert!(l.tick(1000).is_empty());
        assert!(l.tick(5000).is_empty());
        assert_eq!(l.state(), LinkState::Connected);
        // … danach läuft der Rest (400 ms) weiter.
        l.channel_busy(false, 2100);
        assert_eq!(l.next_deadline(), Some(2500));
        assert!(l.tick(2499).is_empty());
        assert_eq!(tx(&l.tick(2500)), vec![Control::RR { nr: 0, pf: true }]);
    }

    /// Fremder Verkehr belegt den Kanal immer wieder: T1 ruht in Summe nur
    /// etwa seine eigene Dauer, sonst käme die Abfrage bei vollem Kanal ewig
    /// nicht.
    #[test]
    fn t1_rest_is_limited_over_many_busy_periods() {
        let mut l = connected_link();
        l.send(b"x", 0);
        let mut polls = Vec::new();
        for now in (0..12_000).step_by(50) {
            // Je 400 ms belegt, 100 ms frei; T1 = 1000 ms.
            match now % 500 {
                0 => l.channel_busy(true, now),
                400 => l.channel_busy(false, now),
                _ => {}
            }
            if !tx(&l.tick(now)).is_empty() {
                polls.push(now);
            }
        }
        // 1000 ms + drei Belegungen zu 400 ms, nicht 5000 ms.
        assert_eq!(polls[0], 2200, "{polls:?}");
        // Auch die folgenden Abfragen ruhen wieder nur begrenzt.
        assert!(polls[1] <= 2200 + 2 * 1000 + 400, "{polls:?}");
        assert!(polls[2] <= polls[1] + 2 * 2000 + 400, "{polls:?}");
    }

    /// Samt Ruhen wartet T1 nie länger als 30 s, gleich wie der Kanal
    /// belegt ist und wie lang T1 selbst ist.
    #[test]
    fn t1_never_exceeds_30_s_including_rest() {
        for t1 in [3_000, 10_000, 20_000, 30_000] {
            for (busy, free) in [(400, 100), (2_000, 500), (12_000, 500), (60_000, 0)] {
                let mut l = connected_link();
                let p = LinkParams {
                    t1_init_ms: t1,
                    t1_min_ms: t1,
                    t1_max_ms: t1,
                    ..l.params.clone()
                };
                l.set_params(p, 0);
                l.send(b"x", 0);
                let first = (0..90_000).step_by(50).find(|&now| {
                    match now % (busy + free) {
                        0 => l.channel_busy(true, now),
                        r if r == busy => l.channel_busy(false, now),
                        _ => {}
                    }
                    !tx(&l.tick(now)).is_empty()
                });
                let first = first.expect("keine Abfrage");
                assert!(
                    (t1..=30_000).contains(&first),
                    "T1 {t1}, {busy}/{free}: {first}"
                );
            }
        }
    }

    #[test]
    fn t1_rest_counts_from_its_start_within_busy_channel() {
        let mut l = connected_link();
        l.channel_busy(true, 0);
        // T1 startet erst während DCD: ruht ab seinem Start.
        l.send(b"x", 300);
        l.channel_busy(false, 800);
        assert_eq!(l.next_deadline(), Some(1300 + 500));
    }

    #[test]
    fn t1_rests_at_most_dcd_hold_max() {
        // Dauerträger (Rauschen, offene Rauschsperre): T1 ruht nur begrenzt.
        let mut l = connected_link();
        l.send(b"x", 0);
        l.channel_busy(true, 0);
        assert_eq!(l.next_deadline(), Some(1000 + crate::DCD_HOLD_MAX_MS));
        assert!(l.tick(crate::DCD_HOLD_MAX_MS + 999).is_empty());
        let out = l.tick(crate::DCD_HOLD_MAX_MS + 1000);
        assert_eq!(tx(&out), vec![Control::RR { nr: 0, pf: true }]);
        // Weiter belegt: der nächste T1 ruht nicht noch einmal.
        let t1 = l.next_deadline().unwrap();
        l.channel_busy(true, t1 - 10);
        assert_eq!(l.next_deadline(), Some(t1));
    }

    #[test]
    fn frame_sent_without_t1_starts_nothing() {
        let mut l = connected_link();
        let t3 = l.next_deadline();
        l.frame_sent(
            Control::I {
                ns: 0,
                nr: 0,
                p: false,
            },
            true,
            500,
        );
        assert_eq!(l.next_deadline(), t3);
    }

    #[test]
    fn short_single_frame_polled_with_rr() {
        // Auch ein einzelnes kurzes I-Frame: nach T1 Standard-Abfrage RR P=1,
        // nicht das I-Frame selbst.
        let mut l = connected_link();
        l.send(b"hi", 0);
        let mut last = vec![];
        let mut rrpolls = 0;
        while l.state() != LinkState::Disconnected {
            let now = l.next_deadline().unwrap();
            last = l.tick(now);
            assert!(i_frames(&last)
                .iter()
                .all(|f| !matches!(f.control, Control::I { p: true, .. })));
            rrpolls += tx(&last)
                .iter()
                .filter(|c| matches!(c, Control::RR { pf: true, .. }))
                .count();
        }
        assert_eq!(rrpolls, 10);
        assert_eq!(tx(&last), vec![Control::DISC { p: true }]);
    }

    #[test]
    fn repeated_iframe_with_poll_answered_with_rr_not_rej() {
        // Unsere Bestätigung ging verloren, die Gegenstelle fragt mit dem
        // schon angenommenen I-Frame nach.
        let mut l = connected_link();
        l.receive(&i_from_peer(0, 0, b"hi"), 10);
        let poll = peer_frame(
            Control::I {
                ns: 0,
                nr: 0,
                p: true,
            },
            true,
            b"hi",
        );
        let out = l.receive(&poll, 20);
        assert_eq!(tx(&out), vec![Control::RR { nr: 1, pf: true }]);
        assert!(out.iter().all(|o| !matches!(o, LinkOutput::Data(_))));
    }

    #[test]
    fn rnr_pauses_sending() {
        let mut l = link_with_connected(LinkParams {
            paclen: 1,
            maxframe: 2,
            ..Default::default()
        });
        let (_, out) = l.send(b"abcd", 0);
        assert_eq!(ns_list(&out), vec![0, 1]);
        // Gegenstelle bestätigt 0..1, ist aber belegt
        let out = l.receive(
            &peer_frame(Control::RNR { nr: 2, pf: false }, false, &[]),
            50,
        );
        assert!(i_frames(&out).is_empty());
        assert!(debug_contains(&out, "belegt"));
        // T1 läuft weiter, damit abgefragt wird
        assert!(l.next_deadline().unwrap() < 180_000);
        // RR hebt die Sperre auf
        let out = l.receive(&rr_from_peer(2), 100);
        assert_eq!(ns_list(&out), vec![2, 3]);
    }

    // --- Verbindliche Entscheidungen ---

    #[test]
    fn i_frames_have_pid_f0_and_are_commands() {
        let mut l = connected_link();
        let (_, out) = l.send(b"x", 0);
        let f = &i_frames(&out)[0];
        assert_eq!(f.pid, Some(0xF0));
        assert!(f.addr.command);
        assert_eq!(
            f.control,
            Control::I {
                ns: 0,
                nr: 0,
                p: false
            }
        );
    }

    #[test]
    fn delayed_ack_t2_is_200ms() {
        let mut l = connected_link();
        let out = l.receive(&i_from_peer(0, 0, b"a"), 1000);
        assert!(tx(&out).is_empty());
        assert_eq!(l.next_deadline(), Some(1200));
        assert!(tx(&l.tick(1199)).is_empty());
        let out = l.tick(1200);
        let f = frames(&out);
        assert_eq!(tx(&out), vec![Control::RR { nr: 1, pf: false }]);
        assert!(!f[0].addr.command);
        // nur einmal
        assert!(tx(&l.tick(1400)).is_empty());
    }

    #[test]
    fn several_iframes_acked_by_one_rr() {
        let mut l = connected_link();
        l.receive(&i_from_peer(0, 0, b"a"), 0);
        l.receive(&i_from_peer(1, 0, b"b"), 50);
        l.receive(&i_from_peer(2, 0, b"c"), 100);
        // T2 läuft ab dem ersten Frame
        let out = l.tick(l.next_deadline().unwrap());
        assert_eq!(tx(&out), vec![Control::RR { nr: 3, pf: false }]);
    }

    #[test]
    fn piggyback_ack_on_own_iframe() {
        let mut l = connected_link();
        l.receive(&i_from_peer(0, 0, b"Hallo\r"), 0);
        let (_, out) = l.send(b"Antwort\r", 10);
        assert_eq!(
            tx(&out),
            vec![Control::I {
                ns: 0,
                nr: 1,
                p: false
            }]
        );
        // kein separates RR mehr nach T2
        let out = l.tick(200);
        assert!(tx(&out).is_empty());
    }

    #[test]
    fn piggyback_when_data_waiting_on_window() {
        // Eigene Frames stehen an (Fenster voll); I-Frame der Gegenstelle
        // bestätigt sie → Antwort huckepack im nächsten I-Frame.
        let mut l = link_with_connected(LinkParams {
            paclen: 1,
            maxframe: 1,
            ..Default::default()
        });
        l.send(b"ab", 0);
        let out = l.receive(&i_from_peer(0, 1, b"x"), 50);
        assert_eq!(
            tx(&out),
            vec![Control::I {
                ns: 1,
                nr: 1,
                p: false
            }]
        );
    }

    #[test]
    fn iframe_with_poll_answered_immediately() {
        let mut l = connected_link();
        let out = l.receive(
            &peer_frame(
                Control::I {
                    ns: 0,
                    nr: 0,
                    p: true,
                },
                true,
                b"a",
            ),
            10,
        );
        let f = frames(&out);
        assert_eq!(tx(&out), vec![Control::RR { nr: 1, pf: true }]);
        assert!(!f[0].addr.command);
        assert!(out.contains(&LinkOutput::Data(b"a".to_vec())));
        // kein zusätzliches verzögertes RR
        assert!(tx(&l.tick(500)).is_empty());
    }

    #[test]
    fn sframe_command_with_poll_answered_with_current_vr() {
        let mut l = connected_link();
        l.receive(&i_from_peer(0, 0, b"a"), 10);
        let out = l.receive(&peer_frame(Control::RR { nr: 0, pf: true }, true, &[]), 20);
        assert_eq!(tx(&out), vec![Control::RR { nr: 1, pf: true }]);
        let out = l.receive(&peer_frame(Control::RNR { nr: 0, pf: true }, true, &[]), 30);
        assert_eq!(tx(&out), vec![Control::RR { nr: 1, pf: true }]);
    }

    #[test]
    fn out_of_sequence_with_poll_and_rej_cleared() {
        let mut l = connected_link();
        // Lücke mit P=1 → RR F=1 (kein REJ auf eine I-Abfrage)
        let out = l.receive(
            &peer_frame(
                Control::I {
                    ns: 1,
                    nr: 0,
                    p: true,
                },
                true,
                b"b",
            ),
            5,
        );
        assert_eq!(tx(&out), vec![Control::RR { nr: 0, pf: true }]);
        assert!(!out.iter().any(|o| matches!(o, LinkOutput::Data(_))));
        // weiterer Frame mit P=1 in derselben Lücke → ebenso RR F=1
        let out = l.receive(
            &peer_frame(
                Control::I {
                    ns: 2,
                    nr: 0,
                    p: true,
                },
                true,
                b"c",
            ),
            6,
        );
        assert_eq!(tx(&out), vec![Control::RR { nr: 0, pf: true }]);
        // erwarteter Frame kommt → Ausnahme aufgehoben
        let out = l.receive(&i_from_peer(0, 0, b"a"), 7);
        assert!(out.contains(&LinkOutput::Data(b"a".to_vec())));
        // zurückgehaltene b und c folgen lückenlos
        let data: Vec<_> = out
            .iter()
            .filter_map(|o| match o {
                LinkOutput::Data(d) => Some(d.clone()),
                _ => None,
            })
            .collect();
        assert_eq!(data, vec![b"a".to_vec(), b"b".to_vec(), b"c".to_vec()]);
        // neue Lücke → wieder REJ
        let out = l.receive(&i_from_peer(4, 0, b"e"), 8);
        assert_eq!(tx(&out), vec![Control::REJ { nr: 3, pf: false }]);
        assert!(debug_contains(&out, "REJ"));
    }

    #[test]
    fn duplicate_iframe_not_delivered_twice() {
        let mut l = connected_link();
        l.receive(&i_from_peer(0, 0, b"a"), 5);
        let out = l.receive(&i_from_peer(0, 0, b"a"), 6);
        assert!(!out.iter().any(|o| matches!(o, LinkOutput::Data(_))));
    }

    #[test]
    fn send_before_connected_is_queued() {
        let mut l = Link::new(cs("OE2WAO-1"), cs("OE5DXL"), vec![], LinkParams::default());
        let (id, out) = l.send(b"vorher\r", 0);
        assert!(frames(&out).is_empty());
        l.connect(0);
        let (id2, out) = l.send(b"zweites\r", 10);
        assert_ne!(id, id2);
        assert_eq!(tx(&out), vec![]);
        let out = l.receive(&peer_frame(Control::UA { f: true }, false, &[]), 100);
        let i = i_frames(&out);
        assert_eq!(i.len(), 2);
        assert_eq!(i[0].info, b"vorher\r");
        assert_eq!(i[1].info, b"zweites\r");
        let out = l.receive(&rr_from_peer(2), 200);
        assert_eq!(delivered(&out), vec![id, id2]);
    }

    #[test]
    fn pending_data_dropped_on_close() {
        let mut l = connected_link();
        l.send(b"x", 0);
        let out = l.receive(&peer_frame(Control::DISC { p: true }, true, &[]), 10);
        assert!(delivered(&out).is_empty());
        assert_eq!(l.state(), LinkState::Disconnected);
        // Neuer Aufbau sendet die verworfenen Daten nicht
        l.connect(20);
        let out = l.receive(&peer_frame(Control::UA { f: true }, false, &[]), 30);
        assert!(i_frames(&out).is_empty());
    }

    #[test]
    fn stats_snapshot_shows_window_and_timers() {
        let mut l = link_with_connected(LinkParams {
            paclen: 2,
            maxframe: 2,
            ..Default::default()
        });
        let s = l.stats();
        assert_eq!((s.unacked, s.queued, s.tries), (0, 0, 0));
        assert!(!s.t1_running);
        assert_eq!((s.maxframe, s.paclen, s.n2), (2, 2, 10));
        assert_eq!((s.t2_ms, s.t3_ms), (super::T2_MS, 180_000));
        // RTT 0 aus dem Aufbau: Vorhersage 0, Abweichung 0 → T1 = t1_min = 1000
        assert_eq!(s.t1_ms, 1000);
        l.send(b"aaaaaa", 0); // 3 Frames, Fenster 2
        let s = l.stats();
        assert_eq!((s.unacked, s.queued), (2, 1));
        assert!(s.t1_running);
        l.receive(&rr_from_peer(2), 10);
        let s = l.stats();
        assert_eq!((s.unacked, s.queued), (1, 0));
        // T1 läuft ab: Abfrage, Versuch 1
        l.tick(5000);
        assert_eq!(l.stats().tries, 1);
        l.receive(
            &peer_frame(Control::RR { nr: 3, pf: true }, false, &[]),
            5010,
        );
        let s = l.stats();
        assert_eq!((s.unacked, s.queued, s.tries), (0, 0, 0));
        assert!(!s.t1_running);
    }

    #[test]
    fn has_pending_data_until_all_acked() {
        let mut l = link_with_connected(LinkParams {
            paclen: 2,
            maxframe: 1,
            ..Default::default()
        });
        assert!(!l.has_pending_data());
        l.send(b"aaaa", 0); // 2 Frames, Fenster 1: einer gesendet, einer wartet
        assert!(l.has_pending_data());
        l.receive(&rr_from_peer(1), 10);
        assert!(l.has_pending_data(), "zweiter Frame unbestätigt");
        l.receive(&rr_from_peer(2), 20);
        assert!(!l.has_pending_data());
        // Vor dem Aufbau gepufferte Daten zählen auch
        let mut n = Link::new(cs("OE2WAO-1"), cs("OE5DXL"), vec![], LinkParams::default());
        n.send(b"x", 0);
        assert!(n.has_pending_data());
    }

    #[test]
    fn delivered_only_after_all_chunks_acked() {
        let mut l = link_with_connected(LinkParams {
            paclen: 2,
            ..Default::default()
        });
        let (a, _) = l.send(b"aaaa", 0); // ns 0,1
        let (b, _) = l.send(b"b", 0); // ns 2
        let out = l.receive(&rr_from_peer(1), 10);
        assert!(delivered(&out).is_empty());
        let out = l.receive(&rr_from_peer(2), 20);
        assert_eq!(delivered(&out), vec![a]);
        let out = l.receive(&rr_from_peer(3), 30);
        assert_eq!(delivered(&out), vec![b]);
    }

    #[test]
    fn ack_via_peer_iframe_nr() {
        let mut l = connected_link();
        let (id, _) = l.send(b"x", 0);
        let out = l.receive(&i_from_peer(0, 1, b"y"), 10);
        assert_eq!(delivered(&out), vec![id]);
        // alles bestätigt → T1 aus, nur noch T2 und T3
        assert_eq!(l.next_deadline(), Some(210));
        l.tick(210);
        assert_eq!(l.next_deadline(), Some(180_010));
    }

    #[test]
    fn invalid_nr_ignored_with_debug() {
        let mut l = connected_link();
        l.send(b"ab", 0); // ns 0, V(S)=1
        let out = l.receive(&rr_from_peer(5), 10);
        assert!(delivered(&out).is_empty());
        assert!(debug_contains(&out, "N(R)"));
        assert_eq!(l.state(), LinkState::Connected);
        // gültige Bestätigung funktioniert danach normal
        let out = l.receive(&rr_from_peer(1), 20);
        assert_eq!(delivered(&out).len(), 1);
        // ungültiges N(R) in einem I-Frame: Daten werden trotzdem angenommen
        let out = l.receive(&i_from_peer(0, 4, b"z"), 30);
        assert!(out.contains(&LinkOutput::Data(b"z".to_vec())));
        assert!(debug_contains(&out, "N(R)"));
    }

    #[test]
    fn sequence_wraps_past_seven() {
        let mut l = link_with_connected(LinkParams {
            paclen: 1,
            maxframe: 4,
            ..Default::default()
        });
        let (id, out) = l.send(b"0123456789ab", 0);
        assert_eq!(ns_list(&out), vec![0, 1, 2, 3]);
        let out = l.receive(&rr_from_peer(4), 10);
        assert_eq!(ns_list(&out), vec![4, 5, 6, 7]);
        let out = l.receive(&rr_from_peer(6), 20);
        assert_eq!(ns_list(&out), vec![0, 1]);
        let out = l.receive(&rr_from_peer(0), 30);
        assert_eq!(ns_list(&out), vec![2, 3]);
        let out = l.receive(&rr_from_peer(2), 40);
        assert!(delivered(&out).is_empty());
        let out = l.receive(&rr_from_peer(4), 50);
        assert_eq!(delivered(&out), vec![id]);
        assert_eq!(l.next_deadline(), Some(50 + 180_000));
    }

    #[test]
    fn receive_wraps_past_seven() {
        let mut l = connected_link();
        for k in 0..10u8 {
            let out = l.receive(&i_from_peer(k % 8, 0, &[k]), u64::from(k));
            assert!(out.contains(&LinkOutput::Data(vec![k])), "Frame {k}");
        }
        let out = l.tick(l.next_deadline().unwrap());
        assert_eq!(tx(&out), vec![Control::RR { nr: 2, pf: false }]);
    }

    #[test]
    fn maxframe_seven_and_window_clamped() {
        let mut l = link_with_connected(LinkParams {
            paclen: 1,
            maxframe: 7,
            ..Default::default()
        });
        let (_, out) = l.send(&[0u8; 10], 0);
        assert_eq!(ns_list(&out), vec![0, 1, 2, 3, 4, 5, 6]);
        // maxframe > 7 wird auf 7 begrenzt (Modulo 8)
        let mut l = link_with_connected(LinkParams {
            paclen: 1,
            maxframe: 20,
            ..Default::default()
        });
        let (_, out) = l.send(&[0u8; 10], 0);
        assert_eq!(i_frames(&out).len(), 7);
        // maxframe 0 wird als 1 behandelt
        let mut l = link_with_connected(LinkParams {
            paclen: 1,
            maxframe: 0,
            ..Default::default()
        });
        let (_, out) = l.send(&[0u8; 3], 0);
        assert_eq!(i_frames(&out).len(), 1);
    }

    /// Länge der I-Frames in Sendereihenfolge.
    fn i_lens(out: &[LinkOutput]) -> Vec<usize> {
        i_frames(out).iter().map(|f| f.info.len()).collect()
    }

    #[test]
    fn set_params_paclen_only_for_new_data() {
        let mut l = link_with_connected(LinkParams {
            paclen: 100,
            maxframe: 1,
            ..Default::default()
        });
        let (_, out) = l.send(&[0u8; 200], 0);
        assert_eq!(i_lens(&out), [100]);
        let p = LinkParams {
            paclen: 40,
            ..l.params().clone()
        };
        assert!(l.set_params(p, 0).is_empty());
        l.send(&[1u8; 80], 0);
        // Eingereihtes in alter Länge, danach die neue.
        let mut lens = Vec::new();
        for nr in 1..=3 {
            lens.extend(i_lens(&l.receive(&rr_from_peer(nr), 10)));
        }
        assert_eq!(lens, [100, 40, 40]);
    }

    #[test]
    fn set_params_window_grows_at_once_and_shrinks_safely() {
        let with = |l: &Link, maxframe| LinkParams {
            maxframe,
            ..l.params().clone()
        };
        let mut l = link_with_connected(LinkParams {
            paclen: 1,
            maxframe: 2,
            ..Default::default()
        });
        let (_, out) = l.send(&[0u8; 12], 0);
        assert_eq!(ns_list(&out), [0, 1]);
        // Größer: Wartendes geht sofort hinaus.
        let p = with(&l, 5);
        assert_eq!(ns_list(&l.set_params(p, 0)), [2, 3, 4]);
        // Kleiner: Die fünf unbestätigten bleiben gültig, Neues erst wieder
        // unter dem Fenster von 1.
        let p = with(&l, 1);
        assert!(l.set_params(p, 0).is_empty());
        assert!(i_frames(&l.receive(&rr_from_peer(3), 10)).is_empty());
        assert_eq!(ns_list(&l.receive(&rr_from_peer(5), 20)), [5]);
        assert_eq!(l.state(), LinkState::Connected);
    }

    #[test]
    fn set_params_timers_and_n2() {
        let mut l = connected_link();
        // Leerlauf: T3 zählt ab der letzten Aktivität weiter, neue Frist.
        let t3 = l.next_deadline().unwrap();
        let mut p = l.params().clone();
        p.t3_ms -= 120_000;
        l.set_params(p, 5_000);
        assert_eq!(l.next_deadline(), Some(t3 - 120_000));
        // Laufendes T1 endet spätestens nach dem neuen Höchstwert.
        l.send(b"x", 10_000);
        let mut p = l.params().clone();
        p.t1_min_ms = 1_000;
        p.t1_max_ms = 1_500;
        p.n2 = 1;
        l.set_params(p, 10_100);
        assert!(l.next_deadline().unwrap() <= 11_500);
        // N2 = 1: nach der ersten Abfrage ohne Antwort ist Schluss.
        let mut now = 10_100;
        for _ in 0..4 {
            let Some(t) = l.next_deadline() else { break };
            now = t;
            l.tick(now);
        }
        assert_eq!(l.state(), LinkState::Disconnected, "bis {now} ms");
    }

    #[test]
    fn stats_count_payload_bytes_once() {
        let mut l = connected_link(); // paclen 256
        l.send(&[b'x'; 300], 0);
        assert_eq!(l.stats().tx_bytes, 300);
        // T1 → Abfrage, Antwort mit N(R)=0 → Wiederholung derselben Frames.
        // T1 aus dem Modell (Verbindungsaufbau ohne Laufzeit: Mindestwert).
        let t1 = l.next_deadline().unwrap();
        assert_eq!(t1, LinkParams::default().t1_min_ms);
        l.tick(t1);
        let out = l.receive(
            &peer_frame(Control::RR { nr: 0, pf: true }, false, &[]),
            t1 + 100,
        );
        assert_eq!(ns_list(&out), vec![0, 1]);
        assert_eq!(l.stats().tx_bytes, 300);
        l.receive(&rr_from_peer(2), t1 + 200);
        assert_eq!(l.stats().tx_bytes, 300);
    }

    #[test]
    fn stats_count_received_bytes_in_sequence() {
        let mut l = connected_link();
        l.receive(&i_from_peer(0, 0, &[b'a'; 10]), 5);
        l.receive(&i_from_peer(1, 0, &[b'b'; 5]), 6);
        assert_eq!(l.stats().rx_bytes, 15);
        // Doppelt empfangen (außer Folge) zählt nicht.
        l.receive(&i_from_peer(1, 0, &[b'b'; 5]), 7);
        assert_eq!(l.stats().rx_bytes, 15);
    }

    #[test]
    fn poll_answer_retransmits_from_nr() {
        let mut l = link_with_connected(LinkParams {
            paclen: 1,
            ..Default::default()
        });
        l.send(b"abc", 0);
        l.tick(1000); // T1 → Abfrage
        assert_eq!(l.state(), LinkState::TimerRecovery);
        let out = l.receive(
            &peer_frame(Control::RR { nr: 1, pf: true }, false, &[]),
            1100,
        );
        assert!(out.contains(&LinkOutput::State(LinkState::Connected)));
        assert_eq!(ns_list(&out), vec![1, 2]);
        assert!(debug_contains(&out, "Wiederhol"));
        // vollständige Bestätigung danach
        let out = l.receive(&rr_from_peer(3), 1200);
        assert_eq!(delivered(&out).len(), 1);
    }

    #[test]
    fn poll_answer_all_acked_returns_to_connected() {
        let mut l = connected_link();
        let (id, _) = l.send(b"x", 0);
        l.tick(1000);
        let out = l.receive(
            &peer_frame(Control::RR { nr: 1, pf: true }, false, &[]),
            1100,
        );
        assert_eq!(delivered(&out), vec![id]);
        assert!(i_frames(&out).is_empty());
        assert_eq!(l.state(), LinkState::Connected);
        assert_eq!(l.next_deadline(), Some(1100 + 180_000));
    }

    /// Gefunden per Simulation (tests/simulation.rs, Kanal mit beliebiger
    /// Umordnung): Nach einem veralteten SABM der Gegenstelle beantwortete sie
    /// jede Abfrage mit einer ungültigen N(R). Das galt als „beantwortet“,
    /// der Versuchszähler begann neu, T1 lief ab, Abfrage … endlos, ohne je
    /// `Closed(Timeout)`.
    #[test]
    fn poll_answer_with_invalid_nr_does_not_count() {
        let mut l = link_with_connected(LinkParams {
            paclen: 1,
            ..Default::default()
        });
        l.send(b"abc", 0); // V(A)=0, V(S)=3
        let mut closed = None;
        for _ in 0..20 {
            let t = l.next_deadline().expect("Timer muss laufen");
            let mut out = l.tick(t);
            if tx(&out).contains(&Control::RR { nr: 0, pf: true }) {
                // Antwort mit N(R)=5: außerhalb V(A)..=V(S).
                out.extend(l.receive(
                    &peer_frame(Control::RR { nr: 5, pf: true }, false, &[]),
                    t + 10,
                ));
                assert!(i_frames(&out).is_empty());
                assert_ne!(l.state(), LinkState::Connected);
            }
            closed = out.iter().find_map(|o| match o {
                LinkOutput::Closed(r) => Some(*r),
                _ => None,
            });
            if closed.is_some() {
                break;
            }
        }
        assert_eq!(closed, Some(DisconnectReason::Timeout));
    }

    #[test]
    fn poll_answer_rnr_keeps_polling() {
        let mut l = connected_link();
        l.send(b"x", 0);
        l.tick(1000);
        let out = l.receive(
            &peer_frame(Control::RNR { nr: 0, pf: true }, false, &[]),
            1100,
        );
        assert!(i_frames(&out).is_empty());
        assert_eq!(l.state(), LinkState::Connected);
        // T1 läuft, nächste Abfrage folgt
        let t = l.next_deadline().unwrap();
        assert!(t < 180_000);
        let out = l.tick(t);
        assert_eq!(tx(&out), vec![Control::RR { nr: 0, pf: true }]);
    }

    #[test]
    fn no_new_iframes_in_timer_recovery() {
        let mut l = connected_link();
        l.tick(180_000); // T3-Abfrage
        let (_, out) = l.send(b"x", 180_010);
        assert!(i_frames(&out).is_empty());
        let out = l.receive(
            &peer_frame(Control::RR { nr: 0, pf: true }, false, &[]),
            180_100,
        );
        assert_eq!(ns_list(&out), vec![0]);
    }

    #[test]
    fn rtt_sampled_from_iframe_ack() {
        let mut l = Link::new(cs("OE2WAO-1"), cs("OE5DXL"), vec![], LinkParams::default());
        l.connect(0);
        l.receive(&peer_frame(Control::UA { f: true }, false, &[]), 400);
        assert_eq!(l.stats().rtt_ms, Some(400));
        l.send(b"x", 1000);
        l.receive(&rr_from_peer(1), 1800);
        assert_eq!(l.stats().rtt_ms, Some((7 * 400 + 800) / 8));
    }

    /// Nachgebildete 1200-Baud-Strecke: Umlaufzeit 300 ms + 7 ms je Byte.
    fn airtime(bytes: u64) -> u64 {
        300 + 7 * bytes
    }

    #[test]
    fn t1_grows_with_outstanding_bytes() {
        let mut l = Link::new(cs("OE2WAO-1"), cs("OE5DXL"), vec![], LinkParams::default());
        l.connect(0);
        let mut now = airtime(16);
        l.receive(&peer_frame(Control::UA { f: true }, false, &[]), now);
        // Abwechselnd kurze und volle Frames, jeder einzeln bestätigt.
        let mut nr = 0u8;
        for k in 0..16 {
            let len = if k % 2 == 0 { 1 } else { 256 };
            now += 1000;
            l.send(&vec![b'x'; len], now);
            now += airtime(len as u64 + 16);
            nr = (nr + 1) & 7;
            l.receive(&rr_from_peer(nr), now);
        }
        let s = l.stats();
        assert!(s.rtt_base_ms.is_some() && s.rtt_per_byte_us.is_some());
        // Vier volle Frames unterwegs
        now += 1000;
        l.send(&[b'x'; 4 * 256], now);
        let full = l.stats();
        assert_eq!(full.unacked, 4);
        now += airtime(4 * 272);
        nr = (nr + 4) & 7;
        l.receive(&rr_from_peer(nr), now);
        // Ein kurzer Frame unterwegs
        now += 1000;
        l.send(b"x", now);
        let short = l.stats();
        assert_eq!(short.unacked, 1);
        assert!(
            full.t1_ms > short.t1_ms,
            "T1 voll {} ms, kurz {} ms",
            full.t1_ms,
            short.t1_ms
        );
        // Vorhersage passt zur Strecke: 4 × 272 Byte ≈ 7,9 s
        assert!(full.t1_ms >= airtime(4 * 272), "T1 voll {} ms", full.t1_ms);
    }

    /// Simplex-Funk (1200 Bd, 8,333 ms/Byte): Die Gegenstelle bestätigt
    /// erst, wenn der ganze Schub (Fenster) gesendet ist. Gemessen wird der
    /// letzte Frame des Schubs mit allen Byte davor; die gelernte Steigung
    /// bleibt bei 1200 Baud, T1 für ein volles Fenster weit unter t1_max.
    #[test]
    fn burst_sample_on_simplex_keeps_slope() {
        // Umlaufzeit: Grundzeit 200 ms + Sendezeit aller Byte + RR (16 Byte).
        let air = |bytes: u64| 200 + (8.333 * (bytes + 16) as f64).round() as u64;
        let mut l = Link::new(cs("OE2WAO-1"), cs("OE5DXL"), vec![], LinkParams::default());
        l.connect(0);
        let mut now = air(16);
        l.receive(&peer_frame(Control::UA { f: true }, false, &[]), now);
        let mut nr = 0u8;
        for k in 0..12 {
            // Abwechselnd ein volles Fenster (4 × 256) und ein kurzer Frame.
            let (len, frames) = if k % 2 == 0 { (4 * 256, 4u8) } else { (1, 1) };
            now += 1000;
            l.send(&vec![b'x'; len], now);
            assert_eq!(l.stats().unacked, frames);
            now += air(len as u64 + 16 * u64::from(frames));
            nr = (nr + frames) & 7;
            l.receive(&rr_from_peer(nr), now);
        }
        let slope = l.stats().rtt_per_byte_us.unwrap();
        assert!((6250..=10_416).contains(&slope), "Steigung {slope} µs/Byte");
        now += 1000;
        l.send(&[b'x'; 4 * 256], now);
        let t1 = l.stats().t1_ms;
        assert!(
            t1 >= air(4 * 272) && t1 <= 15_000,
            "T1 volles Fenster {t1} ms"
        );
    }

    /// Karn mit Backoff: Nach einer Wiederholung bleibt der verdoppelte T1
    /// in Kraft, bis eine gültige Messung kommt.
    #[test]
    fn backoff_kept_until_valid_sample() {
        let mut l = connected_link(); // RTT 0 → T1 1000
        l.send(b"x", 0);
        assert_eq!(l.next_deadline(), Some(1000));
        l.tick(1000); // Abfrage, Versuch 1: T1 1000
        assert_eq!(l.next_deadline(), Some(2000));
        l.tick(2000); // Abfrage, Versuch 2: T1 2000
        assert_eq!(l.next_deadline(), Some(4000));
        // Antwort auf die wiederholte Abfrage: keine Messung (Karn)
        l.receive(
            &peer_frame(Control::RR { nr: 1, pf: true }, false, &[]),
            4100,
        );
        assert_eq!(l.state(), LinkState::Connected);
        // Nächster Frame: weiter verdoppelter T1
        l.send(b"y", 5000);
        assert_eq!(l.next_deadline(), Some(7000));
        // Gültige Messung → wieder T1 aus dem Modell
        l.receive(&rr_from_peer(2), 5300);
        l.send(b"z", 6000);
        assert_eq!(l.next_deadline(), Some(7000));
        assert_eq!(l.stats().t1_ms, 1000);
    }

    #[test]
    fn no_rtt_sample_after_iframe_retransmission() {
        let mut l = link_with_connected(LinkParams {
            paclen: 1,
            ..Default::default()
        });
        l.send(b"ab", 0);
        l.receive(
            &peer_frame(Control::REJ { nr: 0, pf: false }, false, &[]),
            500,
        );
        l.receive(&rr_from_peer(2), 900);
        assert_eq!(l.stats().rtt_ms, Some(0));
    }

    #[test]
    fn iframe_t1_restarts_on_partial_ack() {
        let mut l = link_with_connected(LinkParams {
            paclen: 1,
            ..Default::default()
        });
        l.send(b"ab", 0);
        assert_eq!(l.next_deadline(), Some(1000));
        l.receive(&rr_from_peer(1), 600);
        // Modell: Grundzeit (0*7+600)/8 = 75, Abweichung 600/4 = 150 →
        // 75 + 4*150 = 675 → min 1000
        assert_eq!(l.next_deadline(), Some(1600));
    }

    #[test]
    fn empty_send_is_delivered_immediately() {
        let mut l = connected_link();
        let (id, out) = l.send(b"", 0);
        assert_eq!(delivered(&out), vec![id]);
        assert!(frames(&out).is_empty());
    }

    #[test]
    fn peer_sabm_reset_resends_unacked_data() {
        let mut l = connected_link();
        l.send(b"x", 0);
        let out = l.receive(&peer_frame(Control::SABM { p: true }, true, &[]), 10);
        assert_eq!(
            tx(&out),
            vec![
                Control::UA { f: true },
                Control::I {
                    ns: 0,
                    nr: 0,
                    p: false
                }
            ]
        );
    }

    fn resets(out: &[LinkOutput]) -> usize {
        out.iter().filter(|o| **o == LinkOutput::Reset).count()
    }

    /// Review R12: Die Gegenstelle nimmt an, sendet sofort ihren Banner und
    /// beantwortet einen doppelten SABM mit einem zweiten UA. Das ist keine
    /// Rücksetzung: Banner nur einmal, kein Reset, kein Neuaufbau.
    #[test]
    fn banner_then_duplicate_ua_is_ignored() {
        let mut l = connected_link();
        let out = l.receive(&i_from_peer(0, 0, b"banner"), 10);
        assert_eq!(out, vec![LinkOutput::Data(b"banner".to_vec())]);
        let out = l.receive(&peer_frame(Control::UA { f: true }, false, &[]), 20);
        assert!(tx(&out).is_empty());
        assert_eq!(resets(&out), 0);
        assert_eq!(l.state(), LinkState::Connected);
        // Die Gegenstelle sendet den Banner nach ihrem Reset erneut ab N(S)=0:
        // nicht noch einmal ausgeliefert.
        let out = l.receive(&i_from_peer(0, 0, b"banner"), 30);
        assert!(!out.iter().any(|o| matches!(o, LinkOutput::Data(_))));
    }

    /// Review R12, Runde 2: Wir haben nur empfangen (keine eigenen Daten
    /// bestätigt) und die Lücke mit REJ N(R)=4 gemeldet. Die Gegenstelle kann
    /// damit V(A)=4 gesetzt haben; setzt sie danach (veralteter SABM) zurück,
    /// sendet sie den Rest ab N(S)=0. Ein UA muss deshalb zum Neuaufbau mit
    /// `Reset` führen – nie darf ein späterer Frame still ausgeliefert werden.
    #[test]
    fn ua_after_own_rej_reestablishes_never_silent() {
        let mut l = connected_link();
        for ns in 0..4 {
            l.receive(&i_from_peer(ns, 0, &[ns]), 10);
        }
        let out = l.receive(&i_from_peer(5, 0, &[5]), 11); // I4 verloren
        assert_eq!(tx(&out), vec![Control::REJ { nr: 4, pf: false }]);
        let out = l.receive(&peer_frame(Control::UA { f: true }, false, &[]), 20);
        assert_eq!(tx(&out), vec![Control::SABM { p: true }]);
        assert_eq!(resets(&out), 1);
        assert_eq!(l.state(), LinkState::Connecting);
        // Frames der zurückgesetzten Gegenstelle (Inhalt 4.. ab N(S)=0) vor
        // dem neuen UA: nichts ausgeliefert, auch nicht bei N(S)=4.
        for ns in 0..5 {
            let out = l.receive(&i_from_peer(ns, 0, &[ns + 4]), 30);
            assert!(!out.iter().any(|o| matches!(o, LinkOutput::Data(_))));
        }
        // Neue Sitzung: wieder ab N(S)=0.
        l.receive(&peer_frame(Control::UA { f: true }, false, &[]), 40);
        assert_eq!(l.state(), LinkState::Connected);
        let out = l.receive(&i_from_peer(0, 0, &[4]), 50);
        assert_eq!(out, vec![LinkOutput::Data(vec![4])]);
    }

    /// Dasselbe mit verzögerter Bestätigung (T2 → RR N(R)=4).
    #[test]
    fn ua_after_own_rr_reestablishes() {
        let mut l = connected_link();
        for ns in 0..4 {
            l.receive(&i_from_peer(ns, 0, &[ns]), 10);
        }
        assert_eq!(tx(&l.tick(210)), vec![Control::RR { nr: 4, pf: false }]);
        let out = l.receive(&peer_frame(Control::UA { f: true }, false, &[]), 300);
        assert_eq!(tx(&out), vec![Control::SABM { p: true }]);
        assert_eq!(resets(&out), 1);
    }

    /// Offener Punkt Phase 2a: SABM der Gegenstelle mit wartenden Daten. Die
    /// unbestätigten Frames gehen nach dem Reset erneut hinaus, zählen in
    /// `tx_bytes` aber nicht doppelt.
    #[test]
    fn peer_sabm_with_pending_data_keeps_byte_count() {
        let mut l = connected_link(); // paclen 256
        l.send(&[b'x'; 300], 0);
        assert_eq!(l.stats().tx_bytes, 300);
        // Erster Frame bestätigt (Reset-Erkennung scharf), zweiter offen.
        l.receive(&rr_from_peer(1), 10);
        let out = l.receive(&peer_frame(Control::SABM { p: true }, true, &[]), 20);
        assert_eq!(resets(&out), 1);
        assert_eq!(l.state(), LinkState::Connected);
        // Der offene Rest geht spätestens nach T1 erneut hinaus.
        let t1 = l.next_deadline().unwrap();
        let mut sent = i_frames(&out).len();
        sent += i_frames(&l.tick(t1)).len();
        assert!(sent >= 1, "offener Frame nicht wiederholt");
        assert_eq!(l.stats().tx_bytes, 300);
    }

    /// Auch ein leerer I-Frame in Folge zählt für das SABM-Kriterium.
    #[test]
    fn empty_in_sequence_iframe_counts_for_peer_sabm() {
        let mut l = connected_link();
        let out = l.receive(&i_from_peer(0, 0, &[]), 10);
        assert!(!out.iter().any(|o| matches!(o, LinkOutput::Data(_))));
        let out = l.receive(&peer_frame(Control::SABM { p: true }, true, &[]), 20);
        assert_eq!(resets(&out), 1);
    }

    /// Hat die Gegenstelle eigene Daten bestätigt, bedeutet ein UA ein
    /// Zurücksetzen der Gegenstelle.
    #[test]
    fn ua_after_peer_ack_reestablishes() {
        let mut l = connected_link();
        l.send(b"x", 0);
        l.receive(&rr_from_peer(1), 10);
        let out = l.receive(&peer_frame(Control::UA { f: true }, false, &[]), 20);
        assert_eq!(tx(&out), vec![Control::SABM { p: true }]);
        assert_eq!(resets(&out), 1);
    }

    /// Ein I-Frame außer Folge schaltet nichts scharf (REJ mit N(R)=0).
    #[test]
    fn out_of_sequence_iframe_does_not_arm_reset_detection() {
        let mut l = connected_link();
        let out = l.receive(&i_from_peer(3, 0, b"z"), 10);
        assert_eq!(tx(&out), vec![Control::REJ { nr: 0, pf: false }]);
        let out = l.receive(&peer_frame(Control::UA { f: true }, false, &[]), 20);
        assert!(tx(&out).is_empty());
        assert_eq!(resets(&out), 0);
        let out = l.receive(&peer_frame(Control::SABM { p: true }, true, &[]), 30);
        assert_eq!(tx(&out), vec![Control::UA { f: true }]);
        assert_eq!(resets(&out), 0);
    }

    /// Annehmende Seite: Banner gesendet, dann doppelter SABM → frische
    /// Sitzung ohne Reset, Banner ab N(S)=0 erneut.
    #[test]
    fn acceptor_banner_then_duplicate_sabm_is_fresh_session() {
        let sabm = peer_frame(Control::SABM { p: true }, true, &[]);
        let (mut l, _) = Link::accept(&sabm, cs("OE2WAO-1"), LinkParams::default(), 0);
        let (id, out) = l.send(b"Willkommen", 1);
        assert_eq!(ns_list(&out), vec![0]);
        let out = l.receive(&sabm, 50);
        assert_eq!(resets(&out), 0);
        assert_eq!(
            tx(&out),
            vec![
                Control::UA { f: true },
                Control::I {
                    ns: 0,
                    nr: 0,
                    p: false
                }
            ]
        );
        assert!(delivered(&out).is_empty());
        let out = l.receive(&rr_from_peer(1), 100);
        assert_eq!(delivered(&out), vec![id]);
    }

    #[test]
    fn repeated_sabm_before_traffic_is_no_reset() {
        let mut l = connected_link();
        let out = l.receive(&peer_frame(Control::SABM { p: true }, true, &[]), 10);
        assert_eq!(tx(&out), vec![Control::UA { f: true }]);
        assert_eq!(resets(&out), 0);
    }

    #[test]
    fn peer_sabm_after_traffic_reports_reset() {
        let mut l = link_with_connected(LinkParams {
            paclen: 1,
            ..Default::default()
        });
        l.send(b"ab", 0);
        l.receive(&i_from_peer(0, 1, b"x"), 10); // Daten der Gegenstelle, bestätigt "a"
        let out = l.receive(&peer_frame(Control::SABM { p: true }, true, &[]), 20);
        assert_eq!(resets(&out), 1);
        assert!(debug_contains(&out, "zurück"));
        // UA, dann der unbestätigte Rest ab N(S)=0
        assert_eq!(
            tx(&out),
            vec![
                Control::UA { f: true },
                Control::I {
                    ns: 0,
                    nr: 0,
                    p: false
                }
            ]
        );
        assert_eq!(i_frames(&out)[0].info, b"b");
        // Reset steht nach dem UA, vor dem I-Frame.
        let pos = |p: fn(&LinkOutput) -> bool| out.iter().position(p).unwrap();
        assert!(
            pos(
                |o| matches!(o, LinkOutput::Transmit(f) if matches!(f.control, Control::UA { .. }))
            ) < pos(|o| *o == LinkOutput::Reset)
        );
        assert!(
            pos(|o| *o == LinkOutput::Reset)
                < pos(
                    |o| matches!(o, LinkOutput::Transmit(f) if matches!(f.control, Control::I { .. }))
                )
        );
    }

    #[test]
    fn peer_sabm_in_timer_recovery_reports_reset() {
        let mut l = connected_link();
        l.send(b"x", 0);
        l.receive(&rr_from_peer(1), 10); // bestätigt "x"
        l.tick(180_010); // T3 → Abfrage
        assert_eq!(l.state(), LinkState::TimerRecovery);
        let out = l.receive(&peer_frame(Control::SABM { p: true }, true, &[]), 180_100);
        assert_eq!(resets(&out), 1);
        assert_eq!(l.state(), LinkState::Connected);
    }

    #[test]
    fn ua_before_traffic_is_late_answer_and_ignored() {
        let mut l = connected_link();
        l.send(b"x", 0);
        // Ein S-Frame ohne Fortschritt (N(R)=0) zählt noch nicht als Verkehr:
        // Er kann im selben Schub wie das verspätete UA gesendet worden sein.
        l.receive(
            &peer_frame(Control::REJ { nr: 0, pf: false }, false, &[]),
            5,
        );
        let out = l.receive(&peer_frame(Control::UA { f: true }, false, &[]), 10);
        assert!(tx(&out).is_empty());
        assert_eq!(resets(&out), 0);
        assert_eq!(l.state(), LinkState::Connected);
    }

    #[test]
    fn unexpected_ua_reestablishes_without_false_delivered() {
        let mut l = link_with_connected(LinkParams {
            paclen: 1,
            ..Default::default()
        });
        let (a, _) = l.send(b"a", 0);
        let (b, _) = l.send(b"b", 0);
        let (c, _) = l.send(b"c", 0);
        let out = l.receive(&rr_from_peer(1), 10);
        assert_eq!(delivered(&out), vec![a]);

        // Gegenstelle wurde zurückgesetzt (z. B. veralteter SABM): UA.
        let out = l.receive(&peer_frame(Control::UA { f: false }, false, &[]), 20);
        assert_eq!(tx(&out), vec![Control::SABM { p: true }]);
        assert!(frames(&out)[0].addr.command);
        assert_eq!(resets(&out), 1);
        assert!(debug_contains(&out, "Neuaufbau"));
        assert!(out.contains(&LinkOutput::State(LinkState::Connecting)));
        assert!(delivered(&out).is_empty());
        assert_eq!(l.state(), LinkState::Connecting);

        // Alte Bestätigungen während des Neuaufbaus bestätigen nichts.
        let out = l.receive(&rr_from_peer(3), 30);
        assert!(delivered(&out).is_empty());

        // SABM-Wiederholung nach T1 wie üblich.
        let t = l.next_deadline().unwrap();
        assert_eq!(tx(&l.tick(t)), vec![Control::SABM { p: true }]);

        // Neues UA: "b" und "c" ab N(S)=0 erneut, ohne Delivered.
        let out = l.receive(&peer_frame(Control::UA { f: true }, false, &[]), t + 50);
        assert_eq!(l.state(), LinkState::Connected);
        assert_eq!(ns_list(&out), vec![0, 1]);
        let infos: Vec<Vec<u8>> = i_frames(&out).into_iter().map(|f| f.info).collect();
        assert_eq!(infos, vec![b"b".to_vec(), b"c".to_vec()]);
        assert!(delivered(&out).is_empty());
        assert_eq!(resets(&out), 0);

        // Erst die Bestätigung der neuen Sitzung meldet Delivered.
        let out = l.receive(&rr_from_peer(2), t + 100);
        assert_eq!(delivered(&out), vec![b, c]);
    }

    #[test]
    fn unexpected_ua_in_timer_recovery_reestablishes() {
        let mut l = link_with_connected(LinkParams {
            paclen: 1,
            ..Default::default()
        });
        l.send(b"xy", 0);
        l.receive(&rr_from_peer(1), 10); // "x" bestätigt, "y" offen
        let t = l.next_deadline().unwrap();
        l.tick(t); // T1 → Abfrage
        assert_eq!(l.state(), LinkState::TimerRecovery);
        let out = l.receive(&peer_frame(Control::UA { f: true }, false, &[]), t + 10);
        assert_eq!(tx(&out), vec![Control::SABM { p: true }]);
        assert_eq!(resets(&out), 1);
        assert_eq!(l.state(), LinkState::Connecting);
        // Auch der neue SABM endet nach N2/4 Aussendungen im Timeout.
        let mut closed = None;
        for _ in 0..20 {
            let d = l.next_deadline().unwrap();
            let out = l.tick(d);
            if out.contains(&LinkOutput::Closed(DisconnectReason::Timeout)) {
                closed = Some(l.stats().retries);
                break;
            }
        }
        assert!(closed.is_some());
    }

    #[test]
    fn receive_never_panics_with_outstanding_data() {
        let setups: Vec<fn() -> Link> = vec![
            || {
                let mut l = connected_link();
                l.send(b"abc", 0);
                l
            },
            || {
                let mut l = connected_link();
                l.send(b"abc", 0);
                l.tick(1000);
                l
            },
        ];
        for setup in setups {
            for b in 0..=255u8 {
                for command in [true, false] {
                    let mut l = setup();
                    l.receive(&peer_frame(Control::from_byte(b), command, b"q"), 10);
                    if let Some(t) = l.next_deadline() {
                        l.tick(t);
                    }
                }
            }
        }
    }

    // --- Framesammler (Empfang) und Probeversuch (Senden) ----------------

    fn data_of(out: &[LinkOutput]) -> Vec<Vec<u8>> {
        out.iter()
            .filter_map(|o| match o {
                LinkOutput::Data(d) => Some(d.clone()),
                _ => None,
            })
            .collect()
    }

    /// Beispiel des Nutzers: 5 Pakete (N(S) 0..4), Paket 3 und 5 (N(S) 2
    /// und 4) gehen verloren. 1–2 erscheinen sofort, 4 wird zurückgehalten,
    /// REJ für 3; kommt 3, erscheinen 3 und 4 in Folge, Bestätigung „ab 5“.
    #[test]
    fn collector_users_example_no_holes() {
        let mut l = connected_link();
        let out = l.receive(&i_from_peer(0, 0, b"1"), 1);
        assert_eq!(data_of(&out), vec![b"1".to_vec()]);
        let out = l.receive(&i_from_peer(1, 0, b"2"), 2);
        assert_eq!(data_of(&out), vec![b"2".to_vec()]);
        // Paket 3 verloren, 4 kommt: zurückgehalten, nichts ausgegeben, REJ 2.
        let out = l.receive(&i_from_peer(3, 0, b"4"), 3);
        assert!(data_of(&out).is_empty());
        assert_eq!(tx(&out), vec![Control::REJ { nr: 2, pf: false }]);
        assert!(debug_contains(&out, "zurückgehalten"));
        // Paket 3 kommt (Wiederholung): 3 und 4 in Folge.
        let out = l.receive(&i_from_peer(2, 0, b"3"), 10);
        assert_eq!(data_of(&out), vec![b"3".to_vec(), b"4".to_vec()]);
        assert!(debug_contains(&out, "Lücke gefüllt"));
        assert!(debug_contains(
            &out,
            "wenn die Gegenstelle nur diesen Frame wiederholt"
        ));
        // Wiederholung der Reihe nach (Go-back-N, V(S) zurückgesetzt): 4 kommt
        // noch in derselben Aussendung. Nicht doppelt, kein REJ, Bestätigung
        // folgt ihren Wiederholungen (hamterm bis 0.6.5 bestätigte sofort alles,
        // ein TNC meldete FRMR).
        let out = l.receive(&i_from_peer(3, 0, b"4"), 20);
        assert!(data_of(&out).is_empty());
        assert!(tx(&out).is_empty(), "kein REJ");
        assert!(debug_contains(&out, "der Reihe nach"));
        let out = l.tick(l.next_deadline().unwrap());
        assert_eq!(tx(&out), vec![Control::RR { nr: 4, pf: false }]);
        let out = l.receive(&i_from_peer(4, 0, b"5"), 30);
        assert_eq!(data_of(&out), vec![b"5".to_vec()]);
    }

    /// Wunsch des Nutzers: Wiederholt die Gegenstelle nur den fehlenden Frame
    /// (V(S) behalten), bestätigt hamterm nach Ablauf der Wartezeit bis zum
    /// letzten lückenlos gesammelten Frame. T2 sendet vorher kein RR 2.
    #[test]
    fn collector_acks_collected_when_only_gap_repeated() {
        let mut l = connected_link();
        for ns in 0..2u8 {
            l.receive(&i_from_peer(ns, 0, &[ns]), 1);
        }
        l.receive(&i_from_peer(3, 0, &[3]), 2); // REJ 2
        l.receive(&i_from_peer(4, 0, &[4]), 3);
        let out = l.receive(&i_from_peer(2, 0, &[2]), 10);
        assert_eq!(data_of(&out).len(), 3);
        // Wartezeit bei 1200 Bd, Paclen 256: T2 + (256 + 20) × 8,8 / 1,2 + 300.
        let wait = super::T2_MS + 276 * 8_800 / 1200 + 300;
        assert_eq!(l.next_deadline(), Some(10 + super::T2_MS));
        assert!(
            tx(&l.tick(10 + super::T2_MS)).is_empty(),
            "kein vorsichtiges RR"
        );
        assert_eq!(l.next_deadline(), Some(10 + wait));
        let out = l.tick(10 + wait);
        assert_eq!(tx(&out), vec![Control::RR { nr: 5, pf: false }]);
        assert!(debug_contains(&out, "nur den fehlenden Frame wiederholt"));
    }

    /// Mitschnitt 2026-12-04: Nach dem Lückenfüller kommt ein neuer Frame
    /// hinter der nächsten Lücke, hamterm sendet REJ mit N(R) = V(R). Die
    /// offene Entscheidung des Sammlers darf danach kein zweites RR mit
    /// derselben N(R) hinterherschicken.
    #[test]
    fn collector_no_second_ack_after_rej() {
        let mut l = connected_link();
        l.receive(&i_from_peer(0, 0, &[0]), 1);
        l.receive(&i_from_peer(2, 0, &[2]), 2); // REJ 1
        let out = l.receive(&i_from_peer(1, 0, &[1]), 10);
        assert_eq!(data_of(&out), vec![vec![1], vec![2]]);
        let out = l.receive(&i_from_peer(4, 0, &[4]), 20);
        assert_eq!(tx(&out), vec![Control::REJ { nr: 3, pf: false }]);
        let out = l.tick(20 + 60_000);
        assert!(tx(&out).is_empty(), "kein zweites RR: {:?}", tx(&out));
    }

    /// Zwei Lücken (N(S) 1 und 3 fehlen): Kommt 1, wird nur bis 2 ausgegeben
    /// und bestätigt (N(R)=3), nie über die zweite Lücke hinweg bis 4.
    #[test]
    fn collector_never_acks_across_second_gap() {
        let mut l = connected_link();
        l.receive(&i_from_peer(0, 0, &[0]), 1);
        l.receive(&i_from_peer(2, 0, &[2]), 2); // REJ 1
        l.receive(&i_from_peer(4, 0, &[4]), 3);
        let out = l.receive(&i_from_peer(1, 0, &[1]), 10);
        assert_eq!(data_of(&out), vec![vec![1], vec![2]]);
        let out = l.tick(10 + 10_000);
        assert_eq!(tx(&out), vec![Control::RR { nr: 3, pf: false }]);
        // 3 kommt: 3 und 4 aus dem Sammler, danach Bestätigung bis 5.
        let out = l.receive(&i_from_peer(3, 0, &[3]), 20_000);
        assert_eq!(data_of(&out), vec![vec![3], vec![4]]);
        let out = l.tick(20_000 + 10_000);
        assert_eq!(tx(&out), vec![Control::RR { nr: 5, pf: false }]);
    }

    /// Sicherheitsnetz: Antwortet die Gegenstelle auf die volle Bestätigung
    /// mit FRMR, baut hamterm neu auf und bestätigt auf dieser Verbindung
    /// danach nur noch vorsichtig.
    #[test]
    fn collector_falls_back_after_frmr() {
        let mut l = connected_link();
        l.receive(&i_from_peer(0, 0, &[0]), 1);
        l.receive(&i_from_peer(2, 0, &[2]), 2); // REJ 1
        l.receive(&i_from_peer(1, 0, &[1]), 10);
        let out = l.tick(10 + 10_000);
        assert_eq!(tx(&out), vec![Control::RR { nr: 3, pf: false }]);
        let frmr = peer_frame(Control::FRMR { f: false }, false, &[]);
        let out = l.receive(&frmr, 10_100);
        assert!(debug_contains(&out, "nur noch bis zu ihren Wiederholungen"));
        assert_eq!(tx(&out), vec![Control::SABM { p: true }]);
        l.receive(&peer_frame(Control::UA { f: true }, false, &[]), 10_200);
        assert_eq!(l.state(), LinkState::Connected);
        // Nächste Lücke: nur noch bis zu dem, was die Gegenstelle gesendet hat.
        l.receive(&i_from_peer(0, 0, &[10]), 20_000);
        l.receive(&i_from_peer(2, 0, &[12]), 20_001);
        let out = l.receive(&i_from_peer(1, 0, &[11]), 20_010);
        assert_eq!(data_of(&out).len(), 2);
        let out = l.tick(l.next_deadline().unwrap());
        assert_eq!(tx(&out), vec![Control::RR { nr: 2, pf: false }]);
        // Ein FRMR ohne vorherige volle Bestätigung bleibt wie bisher folgenlos.
        let out = l.receive(&frmr, 40_000);
        assert!(tx(&out).is_empty());
        assert_eq!(l.state(), LinkState::Connected);
    }

    /// Probeversuch: Kommt genau der per REJ angeforderte Frame mit P=1, hat
    /// die Gegenstelle V(S) nicht zurückgesetzt – sofort bis zum letzten
    /// gesammelten Frame bestätigen („RR5“ im Beispiel des Nutzers).
    #[test]
    fn collector_probe_acks_all_collected() {
        let mut l = connected_link();
        l.receive(&i_from_peer(0, 0, b"1"), 1);
        l.receive(&i_from_peer(1, 0, b"2"), 2);
        l.receive(&i_from_peer(3, 0, b"4"), 3); // REJ 2
        let probe = peer_frame(
            Control::I {
                ns: 2,
                nr: 0,
                p: true,
            },
            true,
            b"3",
        );
        let out = l.receive(&probe, 10);
        assert_eq!(data_of(&out), vec![b"3".to_vec(), b"4".to_vec()]);
        assert_eq!(tx(&out), vec![Control::RR { nr: 4, pf: true }]);
    }

    /// Wiederholung mit kleinerem Fenster (V(S) zurückgesetzt) gegen einen
    /// Sammler: nie eine Bestätigung über das hinaus, was die Gegenstelle
    /// nach dem Zurücksetzen gesendet hat (Hänger aus der Simulation).
    #[test]
    fn collector_never_acks_beyond_rewound_sender() {
        let mut l = connected_link();
        for ns in 0..5u8 {
            l.receive(&i_from_peer(ns, 0, &[ns]), 1);
        }
        // 5 fehlt, 6, 7, 0 werden gesammelt.
        for ns in [6u8, 7, 0] {
            l.receive(&i_from_peer(ns, 0, &[ns + 10]), 2);
        }
        // Gegenstelle wiederholt nur 5 und 6 (Fenster 2): Bestätigung bis 6, dann 7.
        let out = l.receive(&i_from_peer(5, 0, &[5]), 3);
        assert_eq!(data_of(&out).len(), 4);
        let out = l.receive(&i_from_peer(6, 0, &[16]), 4);
        assert!(data_of(&out).is_empty());
        let out = l.tick(l.next_deadline().unwrap());
        assert_eq!(tx(&out), vec![Control::RR { nr: 7, pf: false }]);
        // Abfrage der Gegenstelle: Antwort ebenso nur bis 7.
        let out = l.receive(&peer_frame(Control::RR { nr: 0, pf: true }, true, &[]), 500);
        assert_eq!(tx(&out), vec![Control::RR { nr: 7, pf: true }]);
        // Neuer Frame hinter V(R) zeigt: die Gegenstelle ist weiter – volle Bestätigung.
        l.receive(&i_from_peer(7, 0, &[17]), 600);
        l.receive(&i_from_peer(0, 0, &[10]), 601);
        let out = l.receive(&i_from_peer(1, 0, &[21]), 602);
        assert_eq!(data_of(&out), vec![vec![21]]);
        let out = l.tick(l.next_deadline().unwrap());
        assert_eq!(tx(&out), vec![Control::RR { nr: 2, pf: false }]);
    }

    /// Sender: Nach einer Wiederholung mit kleinerem Fenster gilt eine N(R)
    /// bis zum höchsten früher gesendeten Frame (sammelnde Gegenstelle).
    #[test]
    fn sender_accepts_ack_of_frames_sent_before_rewind() {
        let mut l = link_with_connected(LinkParams {
            paclen: 1,
            maxframe: 4,
            ..Default::default()
        });
        let (id, out) = l.send(b"abcd", 0);
        assert_eq!(ns_list(&out), vec![0, 1, 2, 3]);
        // T1 → Abfrage, Antwort F mit N(R)=0 → Wiederholung im halben Fenster.
        let t = l.next_deadline().unwrap();
        l.tick(t);
        let out = l.receive(&rr_response_f(0), t + 10);
        assert_eq!(ns_list(&out), vec![0, 1]);
        // Die Gegenstelle hatte 1–3 gesammelt und bestätigt alles.
        let out = l.receive(&rr_from_peer(4), t + 20);
        assert_eq!(delivered(&out), vec![id]);
        assert!(debug_contains(&out, "früher gesendete"));
        assert_eq!(l.stats().unacked, 0);
    }

    /// Modulo 8: Nach 7 angenommenen Frames geht unsere Bestätigung
    /// verloren, die Gegenstelle wiederholt N(S)=0 – das sieht aus wie
    /// „N(S)=7 fehlt, 0 da“. Die Wiederholung gleicht dem angenommenen Frame 0
    /// und darf nie zurückgehalten und später als neuer Frame ausgegeben werden.
    #[test]
    fn collector_never_holds_old_repeat() {
        let mut l = connected_link();
        for ns in 0..7u8 {
            l.receive(&i_from_peer(ns, 0, &[ns]), 1);
        }
        let out = l.receive(&i_from_peer(0, 0, &[0]), 2);
        assert!(data_of(&out).is_empty());
        assert!(debug_contains(&out, "gleicht schon Angenommenem"));
        // Danach der echte Frame 7 und der neue Frame 0 (Inhalt 8).
        let out = l.receive(&i_from_peer(7, 0, &[7]), 3);
        assert_eq!(data_of(&out), vec![vec![7]]);
        let out = l.receive(&i_from_peer(0, 0, &[8]), 4);
        assert_eq!(data_of(&out), vec![vec![8]]);
    }

    /// Verspätete Kopie (Digi-Echo) eines Frames der alten Sitzung nach
    /// einem Neuaufbau: nie zurückgehalten.
    #[test]
    fn collector_ignores_copy_from_before_reset() {
        let mut l = connected_link();
        l.receive(&i_from_peer(0, 0, b"a"), 1);
        l.receive(&i_from_peer(1, 0, b"b"), 2);
        l.receive(&peer_frame(Control::SABM { p: true }, true, &[]), 3);
        // Kopie von N(S)=1 „b“ kommt nach dem Neuaufbau an.
        let out = l.receive(&i_from_peer(1, 0, b"b"), 4);
        assert!(debug_contains(&out, "gleicht schon Angenommenem"));
        let out = l.receive(&i_from_peer(0, 0, b"x"), 5);
        assert_eq!(data_of(&out), vec![b"x".to_vec()]);
    }

    /// Nach vielen Frames hält der Sammler neue Frames hinter einer Lücke.
    #[test]
    fn collector_holds_after_many_frames() {
        let mut l = connected_link();
        for ns in 0..7u8 {
            l.receive(&i_from_peer(ns, 0, &[ns]), 1);
        }
        // N(S)=7 verloren, 0 und 1 (neue Inhalte) kommen: zurückgehalten.
        let out = l.receive(&i_from_peer(0, 0, &[8]), 301);
        assert!(data_of(&out).is_empty());
        assert!(debug_contains(&out, "zurückgehalten"));
        l.receive(&i_from_peer(1, 0, &[9]), 302);
        let out = l.receive(&i_from_peer(7, 0, &[7]), 400);
        assert_eq!(data_of(&out), vec![vec![7], vec![8], vec![9]]);
    }

    /// Ein Neuaufbau durch die Gegenstelle verwirft Zurückgehaltenes.
    #[test]
    fn collector_cleared_on_peer_reset() {
        let mut l = connected_link();
        l.receive(&i_from_peer(1, 0, b"alt"), 1);
        l.receive(&peer_frame(Control::SABM { p: true }, true, &[]), 2);
        let out = l.receive(&i_from_peer(0, 0, b"neu0"), 3);
        assert_eq!(data_of(&out), vec![b"neu0".to_vec()]);
        let out = l.receive(&i_from_peer(1, 0, b"neu1"), 4);
        assert_eq!(data_of(&out), vec![b"neu1".to_vec()]);
    }

    /// Sendeseite: Die Antwort auf den Probeversuch reicht über die Lücke
    /// hinaus → nichts weiter wiederholen; die Gegenstelle gilt als sammelnd.
    #[test]
    fn probe_detects_collecting_peer() {
        let mut l = link_with_connected(LinkParams {
            paclen: 1,
            ..Default::default()
        });
        let (id, out) = l.send(b"abcd", 0);
        assert_eq!(ns_list(&out), vec![0, 1, 2, 3]);
        let out = l.receive(
            &peer_frame(Control::REJ { nr: 1, pf: false }, false, &[]),
            100,
        );
        assert_eq!(
            tx(&out),
            vec![Control::I {
                ns: 1,
                nr: 0,
                p: true
            }]
        );
        // Gegenstelle hatte 2 und 3 gesammelt: N(R)=4.
        let out = l.receive(&rr_response_f(4), 200);
        assert!(i_frames(&out).is_empty());
        assert_eq!(delivered(&out), vec![id]);
        assert!(debug_contains(&out, "sammelt"));
        assert_eq!(l.state(), LinkState::Connected);
        assert_eq!(l.stats().retries, 1);
    }

    /// Zweimal keine Lücke übersprungen → für diese Verbindung wieder
    /// vollständig ab N(R) wiederholen.
    #[test]
    fn probe_falls_back_after_two_misses() {
        let mut l = link_with_connected(LinkParams {
            paclen: 1,
            maxframe: 3,
            ..Default::default()
        });
        let mut va = 0u8;
        let mut t = 0;
        for round in 0..3 {
            t += 1000;
            let (_, out) = l.send(b"xyz", t);
            assert_eq!(i_frames(&out).len(), 3, "Runde {round}");
            let rej = peer_frame(Control::REJ { nr: va, pf: false }, false, &[]);
            let out = l.receive(&rej, t + 100);
            if round < 2 {
                assert_eq!(ns_list(&out), vec![va], "Runde {round}: Probe");
                // Gegenstelle sammelt nicht: N(R) nur bis zum Probeframe.
                let out = l.receive(&rr_response_f((va + 1) & 7), t + 200);
                assert_eq!(ns_list(&out), vec![(va + 1) & 7, (va + 2) & 7]);
            } else {
                // Rückfall: alles ab N(R) sofort.
                assert_eq!(ns_list(&out), vec![va, (va + 1) & 7, (va + 2) & 7]);
            }
            va = (va + 3) & 7;
            l.receive(&rr_from_peer(va), t + 300);
        }
    }

    /// Ein REJ als Kommando mit P=1 wird mit RR F=1 beantwortet, danach
    /// folgt der Probeversuch.
    #[test]
    fn rej_command_with_poll_answered_then_probe() {
        let mut l = link_with_connected(LinkParams {
            paclen: 1,
            ..Default::default()
        });
        l.send(b"abc", 0);
        let out = l.receive(
            &peer_frame(Control::REJ { nr: 0, pf: true }, true, &[]),
            100,
        );
        assert_eq!(
            tx(&out),
            vec![
                Control::RR { nr: 0, pf: true },
                Control::I {
                    ns: 0,
                    nr: 0,
                    p: true
                }
            ]
        );
    }

    /// Verbindet zwei Links (A ruft B) und tauscht Frames aus; `drop`
    /// entscheidet je I-Frame-Aussendung von A (gezählt ab 1), ob sie
    /// verloren geht. Liefert die bei B ausgegebenen Daten und die Zahl der
    /// I-Frame-Aussendungen von A.
    fn pair_transfer(payload: &[u8], drop: impl Fn(u32) -> bool) -> (Vec<u8>, u32) {
        let params = LinkParams {
            paclen: 1,
            maxframe: 7,
            ..Default::default()
        };
        let mut a = Link::new(cs("OE5DXL"), cs("OE2WAO-1"), vec![], params.clone());
        let sabm = frames(&a.connect(0)).remove(0);
        let (mut b, out_b) = Link::accept(&sabm, cs("OE2WAO-1"), params, 0);
        for f in frames(&out_b) {
            a.receive(&f, 1);
        }
        assert_eq!(a.state(), LinkState::Connected);
        let mut i_sent = 0u32;
        let mut from_a = |out: Vec<LinkOutput>, to_b: &mut Vec<Frame>| {
            for f in frames(&out) {
                if matches!(f.control, Control::I { .. }) {
                    i_sent += 1;
                    if drop(i_sent) {
                        continue;
                    }
                }
                to_b.push(f);
            }
        };
        let mut received = Vec::new();
        let mut to_b: Vec<Frame> = Vec::new();
        let mut to_a: Vec<Frame> = Vec::new();
        let (_, out) = a.send(payload, 10);
        from_a(out, &mut to_b);
        let mut now = 20;
        for _ in 0..5000 {
            if received.len() >= payload.len() && to_a.is_empty() && to_b.is_empty() {
                break;
            }
            if to_a.is_empty() && to_b.is_empty() {
                now = [a.next_deadline(), b.next_deadline()]
                    .into_iter()
                    .flatten()
                    .min()
                    .unwrap_or(now + 100)
                    .max(now + 1);
                let out = a.tick(now);
                from_a(out, &mut to_b);
                let out = b.tick(now);
                received.extend(data_of(&out).concat());
                to_a.extend(frames(&out));
                continue;
            }
            now += 10;
            for f in std::mem::take(&mut to_b) {
                let out = b.receive(&f, now);
                received.extend(data_of(&out).concat());
                to_a.extend(frames(&out));
            }
            for f in std::mem::take(&mut to_a) {
                let out = a.receive(&f, now);
                from_a(out, &mut to_b);
            }
        }
        (received, i_sent)
    }

    /// hamterm gegen hamterm über eine Strecke mit Verlusten: Alles kommt
    /// genau einmal und in Reihenfolge an.
    #[test]
    fn hamterm_pair_lossy_link_delivers_in_order() {
        let payload: Vec<u8> = (0..60u8).collect();
        for every in [3u32, 4, 5, 7] {
            let (received, i_sent) = pair_transfer(&payload, |n| n % every == 0);
            assert_eq!(
                received, payload,
                "Verlust jede {every}.: vollständig, in Reihenfolge"
            );
            assert!(i_sent < 200, "jede {every}.: {i_sent} I-Frames");
        }
    }

    /// Einzelner Verlust mitten im Schub: Der Sammler hält die Frames
    /// dahinter, der Probeversuch wiederholt nur den fehlenden.
    #[test]
    fn hamterm_pair_single_loss_repeats_only_missing_frame() {
        let payload: Vec<u8> = (0..7u8).collect();
        // 3. Aussendung (N(S)=2) geht verloren.
        let (received, i_sent) = pair_transfer(&payload, |n| n == 3);
        assert_eq!(received, payload);
        // 7 Frames + 1 Wiederholung (Go-back-N bräuchte 7 + 5).
        assert_eq!(i_sent, 8);
    }
}
