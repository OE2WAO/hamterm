//! Verbindungsverwaltung: Auf- und Abbau (SABM/UA/DISC/DM), T1/N2 mit
//! Backoff, T3-Abfrage. I-Frames und RR/RNR/REJ verarbeitet `data.rs`.

use super::rtt::{DIGI_BYTES, FRAME_OVERHEAD};
use super::{DisconnectReason, Link, LinkOutput, LinkState};
use crate::{Address, Control, Digi, Frame};

/// Das Kommando, das unter T1/N2 wiederholt wird.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Pending {
    Sabm,
    Disc,
    Poll,
}

impl Pending {
    fn name(self) -> &'static str {
        match self {
            Pending::Sabm => "SABM",
            Pending::Disc => "DISC",
            Pending::Poll => "Abfrage",
        }
    }
}

pub(super) fn debug(out: &mut Vec<LinkOutput>, msg: String) {
    out.push(LinkOutput::Debug(msg));
}

impl Link {
    // --- Hilfsfunktionen ---

    pub(super) fn frame(&self, control: Control, command: bool) -> Frame {
        Frame {
            addr: Address {
                dest: self.remote.clone(),
                src: self.local.clone(),
                digis: self
                    .via
                    .iter()
                    .map(|c| Digi {
                        call: c.clone(),
                        repeated: false,
                    })
                    .collect(),
                command,
            },
            control,
            pid: None,
            info: Vec::new(),
        }
    }

    fn transmit(&mut self, control: Control, command: bool, out: &mut Vec<LinkOutput>) {
        let frame = self.frame(control, command);
        self.transmit_frame(frame, out);
    }

    /// Sendet einen fertigen Frame. Jeder Frame mit N(R) (I, RR, RNR, REJ)
    /// bestätigt V(R) und macht eine ausstehende verzögerte Bestätigung (T2)
    /// überflüssig.
    pub(super) fn transmit_frame(&mut self, frame: Frame, out: &mut Vec<LinkOutput>) {
        if matches!(
            frame.control,
            Control::I { .. } | Control::RR { .. } | Control::RNR { .. } | Control::REJ { .. }
        ) {
            self.t2 = None;
        }
        if let Control::I { nr, .. }
        | Control::RR { nr, .. }
        | Control::RNR { nr, .. }
        | Control::REJ { nr, .. } = frame.control
        {
            if nr != 0 {
                self.nr_sent = true;
            }
            // Bestätigung bis V(R) ist hinaus: Die Entscheidung nach einem
            // Lückenfüller ist damit erledigt (sonst folgte ein zweites RR
            // mit derselben N(R), z. B. kurz nach einem REJ).
            if nr == self.vr {
                self.gap_ack = None;
            }
        }
        self.stats.tx_frames += 1;
        out.push(LinkOutput::Transmit(frame));
    }

    /// Antwort (C-Bit = Antwort) senden.
    pub(super) fn respond(&mut self, control: Control, out: &mut Vec<LinkOutput>) {
        self.transmit(control, false, out);
    }

    pub(super) fn set_state(&mut self, state: LinkState, out: &mut Vec<LinkOutput>) {
        if self.state != state {
            self.state = state;
            out.push(LinkOutput::State(state));
        }
    }

    pub(super) fn n2(&self) -> u8 {
        self.params.n2.max(1)
    }

    /// Aussendungen eines SABM beim Verbindungsaufbau: ein Viertel von N2,
    /// aufgerundet (N2 = 10 → 3).
    fn sabm_tries(&self) -> u8 {
        self.n2().div_ceil(4)
    }

    /// Aussendungen eines DISC beim lokalen Trennen: die Hälfte von N2,
    /// aufgerundet (N2 = 10 → 5). Der Nutzer will die Verbindung beenden;
    /// bleibt jedes DISC unbeantwortet, gilt sie als lokal getrennt
    /// (`Closed(Local)`), nicht als Zeitüberschreitung.
    fn disc_tries(&self) -> u8 {
        self.n2().div_ceil(2)
    }

    /// On-Air-Länge eines Kommandos bzw. einer Antwort ohne Info-Feld.
    pub(super) fn command_bytes(&self) -> u64 {
        FRAME_OVERHEAD + DIGI_BYTES * self.via.len() as u64
    }

    /// Aktueller T1-Wert für die gerade unbestätigten Byte (ohne solche die
    /// Länge eines Kommandos), ohne Verdopplung bei Wiederholungen.
    ///
    /// Vor der ersten Messung `min(t1_init_ms × (2 × Digis + 1), t1_max_ms)`,
    /// danach `clamp(Vorhersage + 4 × Abweichung, t1_min_ms, t1_max_ms)`
    /// aus dem Laufzeit-Modell.
    pub(super) fn t1_ms(&self) -> u64 {
        let bytes = match self.outstanding_bytes() {
            0 => self.command_bytes(),
            n => n,
        };
        match (self.rtt.predict(bytes), self.rtt.dev_ms()) {
            (Some(p), Some(dev)) => p
                .saturating_add(dev.saturating_mul(4))
                .max(self.params.t1_min_ms)
                .min(self.params.t1_max_ms),
            _ => {
                let hops = 2 * self.via.len() as u64 + 1;
                self.params
                    .t1_init_ms
                    .saturating_mul(hops)
                    .min(self.params.t1_max_ms)
            }
        }
    }

    /// Startet T1. Bei Wiederholungen eines Kommandos (Versuch n >= 2)
    /// verdoppelt sich die Wartezeit je Versuch: `min(T1 * 2^(n-1), t1_max)`.
    /// Karn mit Backoff: Die erreichte Verdopplung bleibt auch für folgende
    /// Aussendungen in Kraft, bis eine gültige Messung kommt.
    pub(super) fn start_t1(&mut self, now: u64) {
        let base = self.t1_ms();
        let shift = u32::from(self.tries.saturating_sub(1)).max(self.t1_backoff);
        self.t1_backoff = shift;
        let ms = if shift == 0 {
            base
        } else {
            let shift = shift.min(32);
            base.saturating_mul(1u64 << shift)
                .min(self.params.t1_max_ms)
                .max(base)
        };
        self.t1 = Some(now.saturating_add(ms));
        self.t1_started = now;
        self.t1_len = ms;
        self.t1_rested = 0;
    }

    pub(super) fn start_t3(&mut self, now: u64) {
        self.t3 = Some(now.saturating_add(self.params.t3_ms));
    }

    /// Setzt Folgenummern und Datenzustand zurück. Der Sendepuffer bleibt
    /// erhalten (wird nach dem (Neu-)Aufbau ab N(S)=0 gesendet).
    fn reset_vars(&mut self) {
        self.vs = 0;
        self.vr = 0;
        self.va = 0;
        self.t2 = None;
        self.peer_busy = false;
        self.rej_sent = false;
        self.rtt_iframe = None;
        self.peer_acked = false;
        self.nr_sent = false;
        self.iframe_in_seq = false;
        self.rx_hold = Default::default();
        self.probe = None;
        self.peer_collects = None;
        self.probe_misses = 0;
        self.rx_ack = 0;
        self.rej_nr = None;
        self.vs_high = 0;
        self.gap_ack = None;
        self.gap_ack_sent = None;
        // Neuaufbau: Fenster wieder auf den eingestellten Wert.
        self.cwnd = self.max_window();
        self.cwnd_loss = false;
    }

    /// Eine Bestätigung kann die Verbindung überquert haben: Die
    /// Gegenstelle hat eigene I-Frames bestätigt (V(A) vorgerückt), oder wir
    /// haben einen Frame mit N(R) ≠ 0 gesendet. Erst dann gilt ein UA im
    /// Zustand `Connected` als Zurücksetzen der Gegenstelle (→ Neuaufbau);
    /// vorher ist es eine verspätete oder doppelte Antwort auf den eigenen
    /// SABM.
    ///
    /// Eigene Bestätigungen zählen, weil die Gegenstelle damit V(A)
    /// vorgerückt haben kann: Setzt sie dann zurück und sendet ihren Rest ab
    /// N(S)=0, passen ihre Folgenummern nicht mehr zu unserem V(R), und
    /// Ignorieren könnte Daten still verlieren. Ob unsere Bestätigung sie vor
    /// ihrem UA erreicht hat, wissen wir nicht; im Zweifel lieber ein
    /// gemeldeter, unnötiger `Reset` als ein stiller Verlust.
    fn ack_crossed(&self) -> bool {
        self.peer_acked || self.nr_sent
    }

    /// Die Sitzung hat Spuren hinterlassen, die ein Zurücksetzen verfälscht:
    /// V(A) ist vorgerückt oder ein I-Frame wurde in Folge angenommen.
    fn session_progressed(&self) -> bool {
        self.peer_acked || self.iframe_in_seq
    }

    fn command_frame(&self, pending: Pending) -> Control {
        match pending {
            Pending::Sabm => Control::SABM { p: true },
            Pending::Disc => Control::DISC { p: true },
            Pending::Poll => Control::RR {
                nr: self.rx_ack,
                pf: true,
            },
        }
    }

    /// Erste Aussendung eines Kommandos unter T1/N2.
    fn send_first(&mut self, pending: Pending, now: u64, out: &mut Vec<LinkOutput>) {
        self.tries = 1;
        self.rtt_start = Some(now);
        let c = self.command_frame(pending);
        self.transmit(c, true, out);
        self.start_t1(now);
    }

    /// Wiederholung nach T1-Ablauf.
    fn send_retry(&mut self, pending: Pending, now: u64, out: &mut Vec<LinkOutput>) {
        self.tries += 1;
        self.stats.retries += 1;
        self.rtt_start = None;
        let c = self.command_frame(pending);
        self.transmit(c, true, out);
        self.start_t1(now);
    }

    /// Übernimmt einen RTT-Messwert über ein Kommando (SABM, DISC, Abfrage),
    /// falls keine Wiederholung dazwischen lag.
    pub(super) fn sample_rtt(&mut self, now: u64) {
        if let Some(start) = self.rtt_start.take() {
            self.add_rtt_sample(self.command_bytes(), now.saturating_sub(start));
        }
    }

    /// Nimmt eine Messung ins Laufzeit-Modell (`bytes` auf der Strecke) und
    /// glättet die angezeigte Umlaufzeit: erste Messung direkt, dann
    /// `(7*rtt+neu)/8`.
    pub(super) fn add_rtt_sample(&mut self, bytes: u64, sample: u64) {
        self.rtt.sample(bytes, sample);
        self.t1_backoff = 0;
        self.stats.rtt_ms = Some(match self.stats.rtt_ms {
            None => sample,
            Some(rtt) => rtt.saturating_mul(7).saturating_add(sample) / 8,
        });
    }

    pub(super) fn enter_connected(&mut self, now: u64, out: &mut Vec<LinkOutput>) {
        self.t1 = None;
        self.tries = 0;
        self.rtt_start = None;
        self.start_t3(now);
        self.set_state(LinkState::Connected, out);
    }

    /// Schließt den Link: `Closed(reason)`, danach `State(Disconnected)`.
    /// Ungesendete und unbestätigte Daten werden verworfen (kein `Delivered`).
    fn close(&mut self, reason: DisconnectReason, out: &mut Vec<LinkOutput>) {
        self.t1 = None;
        self.t3 = None;
        self.tries = 0;
        self.rtt_start = None;
        self.reset_vars();
        if !self.txq.is_empty() {
            debug(
                out,
                format!(
                    "{} ungesendete/unbestätigte Frames verworfen",
                    self.txq.len()
                ),
            );
            self.txq.clear();
        }
        out.push(LinkOutput::Closed(reason));
        self.set_state(LinkState::Disconnected, out);
    }

    // --- Ereignisse ---

    pub(super) fn on_connect(&mut self, now: u64, out: &mut Vec<LinkOutput>) {
        if self.state != LinkState::Disconnected {
            debug(
                out,
                format!("Verbindungsaufbau ignoriert: Zustand {:?}", self.state),
            );
            return;
        }
        self.reset_vars();
        debug(
            out,
            format!(
                "Verbindungsaufbau zu {} → SABM Versuch 1/{}",
                self.remote,
                self.sabm_tries()
            ),
        );
        self.send_first(Pending::Sabm, now, out);
        self.set_state(LinkState::Connecting, out);
    }

    /// Lokales Trennen.
    ///
    /// - `Connected`/`TimerRecovery`: DISC unter T1, höchstens N2/2
    ///   (aufgerundet) Aussendungen.
    /// - `Connecting` (noch kein UA): ein DISC, sofort lokal getrennt. Ein
    ///   verspätetes UA/DM wird danach im Zustand `Disconnected` ignoriert;
    ///   hat die Gegenstelle die Verbindung doch angenommen, beendet sie
    ///   unser DISC.
    /// - `Disconnecting` (erneutes Trennen): sofort lokal getrennt, ohne
    ///   weiter auf UA/DM zu warten.
    pub(super) fn on_disconnect(&mut self, now: u64, out: &mut Vec<LinkOutput>) {
        match self.state {
            LinkState::Disconnected => {}
            LinkState::Disconnecting => {
                debug(
                    out,
                    format!(
                        "Erneutes Trennen → Verbindung zu {} lokal getrennt, ohne auf UA zu warten",
                        self.remote
                    ),
                );
                self.close(DisconnectReason::Local, out);
            }
            LinkState::Connecting => {
                debug(
                    out,
                    format!(
                        "Verbindungsaufbau zu {} abgebrochen → DISC, lokal getrennt",
                        self.remote
                    ),
                );
                let c = self.command_frame(Pending::Disc);
                self.transmit(c, true, out);
                self.close(DisconnectReason::Local, out);
            }
            LinkState::Connected | LinkState::TimerRecovery => {
                debug(
                    out,
                    format!(
                        "Verbindungsabbau zu {} → DISC Versuch 1/{}",
                        self.remote,
                        self.disc_tries()
                    ),
                );
                self.t3 = None;
                self.send_first(Pending::Disc, now, out);
                self.set_state(LinkState::Disconnecting, out);
            }
        }
    }

    /// Hartes Trennen: in jedem verbundenen Zustand (auch im Aufbau) genau
    /// ein DISC und sofort lokal getrennt; im Zustand `Disconnecting` ohne
    /// weiteres DISC lokal getrennt.
    pub(super) fn on_disconnect_now(&mut self, out: &mut Vec<LinkOutput>) {
        match self.state {
            LinkState::Disconnected => {}
            LinkState::Disconnecting => {
                debug(
                    out,
                    format!(
                        "Sofort trennen → Verbindung zu {} lokal getrennt, ohne auf UA zu warten",
                        self.remote
                    ),
                );
                self.close(DisconnectReason::Local, out);
            }
            LinkState::Connecting | LinkState::Connected | LinkState::TimerRecovery => {
                debug(
                    out,
                    format!("Sofort trennen → DISC an {}, lokal getrennt", self.remote),
                );
                let c = self.command_frame(Pending::Disc);
                self.transmit(c, true, out);
                self.close(DisconnectReason::Local, out);
            }
        }
    }

    pub(super) fn on_tick(&mut self, now: u64, out: &mut Vec<LinkOutput>) {
        if self.t1_due().is_some_and(|t| t <= now) {
            self.t1 = None;
            self.on_t1(now, out);
        }
        if self.gap_ack.is_some_and(|(_, t)| t <= now) {
            self.on_gap_ack(now, out);
        }
        if self.t2.is_some_and(|t| t <= now) {
            self.t2 = None;
            self.on_t2(out);
        }
        if self.t3.is_some_and(|t| t <= now) {
            self.t3 = None;
            self.on_t3(now, out);
        }
    }

    fn on_t1(&mut self, now: u64, out: &mut Vec<LinkOutput>) {
        let pending = match self.state {
            LinkState::Connecting => Pending::Sabm,
            LinkState::Disconnecting => Pending::Disc,
            LinkState::TimerRecovery => Pending::Poll,
            LinkState::Connected => {
                // Unbestätigte I-Frames oder Gegenstelle belegt → abfragen.
                debug(
                    out,
                    format!(
                        "T1 abgelaufen → Abfrage ({} unbestätigte I-Frames)",
                        self.outstanding()
                    ),
                );
                self.rtt_iframe = None;
                if self.outstanding() > 0 {
                    self.window_loss(out);
                }
                self.send_first(Pending::Poll, now, out);
                self.set_state(LinkState::TimerRecovery, out);
                return;
            }
            LinkState::Disconnected => return,
        };
        let n2 = match pending {
            Pending::Sabm => self.sabm_tries(),
            Pending::Disc => self.disc_tries(),
            Pending::Poll => self.n2(),
        };
        if self.tries >= n2 && pending == Pending::Disc {
            debug(
                out,
                format!(
                    "T1 abgelaufen → DISC nach {n2} Versuchen unbeantwortet, Verbindung zu {} lokal getrennt",
                    self.remote
                ),
            );
            self.close(DisconnectReason::Local, out);
        } else if self.tries >= n2 {
            debug(
                out,
                format!(
                    "T1 abgelaufen → {} nach {} Versuchen unbeantwortet, Verbindung verloren",
                    pending.name(),
                    n2
                ),
            );
            match pending {
                // DISC statt DM: Die Gegenstelle soll die Verbindung
                // ebenfalls abbauen, falls sie uns nur nicht hört.
                Pending::Poll => {
                    let c = self.command_frame(Pending::Disc);
                    self.transmit(c, true, out);
                }
                // Kam nur unsere Richtung an, stünde die Verbindung bei der
                // Gegenstelle sonst offen: ein DISC räumt sie ab.
                Pending::Sabm => {
                    debug(out, format!("DISC an {} zum Aufräumen", self.remote));
                    let c = self.command_frame(Pending::Disc);
                    self.transmit(c, true, out);
                }
                Pending::Disc => {}
            }
            self.close(DisconnectReason::Timeout, out);
        } else {
            debug(
                out,
                format!(
                    "T1 abgelaufen → {} Versuch {}/{}",
                    pending.name(),
                    self.tries + 1,
                    n2
                ),
            );
            self.send_retry(pending, now, out);
        }
    }

    fn on_t3(&mut self, now: u64, out: &mut Vec<LinkOutput>) {
        if self.state != LinkState::Connected {
            return;
        }
        if self.t1.is_some() {
            // T1 läuft (Daten unterwegs) und übernimmt die Überwachung.
            self.start_t3(now);
            return;
        }
        debug(out, "T3 abgelaufen → Abfrage".to_string());
        self.send_first(Pending::Poll, now, out);
        self.set_state(LinkState::TimerRecovery, out);
    }

    pub(super) fn on_accept(&mut self, frame: &Frame, now: u64, out: &mut Vec<LinkOutput>) {
        match frame.control {
            Control::SABM { p } => {
                self.stats.rx_frames += 1;
                debug(out, format!("Verbindung von {} angenommen", self.remote));
                self.respond(Control::UA { f: p }, out);
                self.enter_connected(now, out);
            }
            _ => self.on_receive(frame, now, out),
        }
    }

    pub(super) fn on_receive(&mut self, frame: &Frame, now: u64, out: &mut Vec<LinkOutput>) {
        self.stats.rx_frames += 1;
        if self.state == LinkState::Connected {
            // Jeder empfangene Frame setzt T3 zurück.
            self.start_t3(now);
        }
        match self.state {
            LinkState::Disconnected => self.rx_disconnected(frame, out),
            LinkState::Connecting => self.rx_connecting(frame, now, out),
            LinkState::Connected | LinkState::TimerRecovery => self.rx_connected(frame, now, out),
            LinkState::Disconnecting => self.rx_disconnecting(frame, out),
        }
    }

    fn rx_disconnected(&mut self, frame: &Frame, out: &mut Vec<LinkOutput>) {
        match frame.control {
            Control::DISC { p } => {
                debug(out, "DISC ohne Verbindung → DM".to_string());
                self.respond(Control::DM { f: p }, out);
            }
            Control::SABM { p } => {
                // Annahme neuer Verbindungen läuft über `Link::accept`.
                debug(out, "SABM ohne Annahme → DM".to_string());
                self.respond(Control::DM { f: p }, out);
            }
            c if frame.addr.command && c.pf_bit() => {
                debug(out, "Kommando mit P ohne Verbindung → DM".to_string());
                self.respond(Control::DM { f: true }, out);
            }
            _ => {}
        }
    }

    fn rx_connecting(&mut self, frame: &Frame, now: u64, out: &mut Vec<LinkOutput>) {
        match frame.control {
            Control::UA { .. } => {
                self.sample_rtt(now);
                debug(out, format!("Verbunden mit {}", self.remote));
                self.enter_connected(now, out);
            }
            Control::DM { f: true } => {
                debug(out, format!("{} lehnt die Verbindung ab (DM)", self.remote));
                self.close(DisconnectReason::Refused, out);
            }
            // DM ohne F ist keine Antwort auf unser SABM (Entscheidung R8).
            Control::DM { f: false } => {}
            Control::SABM { p } => {
                debug(out, "SABM-Kollision → UA, verbunden".to_string());
                self.respond(Control::UA { f: p }, out);
                self.enter_connected(now, out);
            }
            Control::DISC { p } => {
                debug(out, "DISC während Verbindungsaufbau → DM".to_string());
                self.respond(Control::DM { f: p }, out);
            }
            _ => {}
        }
    }

    fn rx_connected(&mut self, frame: &Frame, now: u64, out: &mut Vec<LinkOutput>) {
        let command = frame.addr.command;
        match frame.control {
            Control::SABM { p } => {
                let was_active = self.session_progressed();
                self.check_gap_ack_rejected("SABM", now, out);
                if was_active {
                    debug(
                        out,
                        format!(
                            "Gegenstelle setzt Verbindung zurück (SABM): V(S)={} V(R)={} V(A)={} → 0",
                            self.vs, self.vr, self.va
                        ),
                    );
                } else {
                    debug(
                        out,
                        "SABM der Gegenstelle ohne bisherigen Datenfortschritt → UA, neue Sitzung"
                            .to_string(),
                    );
                }
                self.reset_vars();
                self.respond(Control::UA { f: p }, out);
                if was_active {
                    out.push(LinkOutput::Reset);
                }
                self.enter_connected(now, out);
            }
            Control::UA { .. } if !self.ack_crossed() => {
                debug(
                    out,
                    "UA vor der ersten Bestätigung: verspätete Antwort auf eigenen SABM, ignoriert"
                        .to_string(),
                );
            }
            Control::UA { .. } => {
                // AX.25 2.2 DL-ERROR C/D: Verbindung neu aufbauen. Unbestätigte
                // Frames bleiben vorn im Sendepuffer und gehen nach dem neuen
                // UA ab N(S)=0 erneut hinaus.
                debug(
                    out,
                    format!(
                        "Unerwartetes UA von {} (Gegenstelle zurückgesetzt?) → Neuaufbau, SABM Versuch 1/{}, {} unbestätigte Frames werden wiederholt",
                        self.remote,
                        self.sabm_tries(),
                        self.outstanding()
                    ),
                );
                self.reset_vars();
                self.t3 = None;
                self.send_first(Pending::Sabm, now, out);
                out.push(LinkOutput::Reset);
                self.set_state(LinkState::Connecting, out);
            }
            Control::DISC { p } => {
                debug(out, "Gegenstelle hat getrennt".to_string());
                self.respond(Control::UA { f: p }, out);
                self.close(DisconnectReason::Remote, out);
            }
            Control::DM { .. } => {
                debug(out, "Gegenstelle hat getrennt (DM)".to_string());
                self.close(DisconnectReason::Remote, out);
            }
            Control::I { ns, nr, p } => self.rx_iframe(frame, ns, nr, p, now, out),
            Control::RR { .. } | Control::RNR { .. } | Control::REJ { .. } => {
                self.rx_supervisory(frame.control, command, now, out)
            }
            Control::FRMR { .. } if self.check_gap_ack_rejected("FRMR", now, out) => {
                // AX.25 2.0: Wer FRMR empfängt, baut die Verbindung neu auf.
                debug(
                    out,
                    format!(
                        "FRMR von {} → Neuaufbau, SABM Versuch 1/{}, {} unbestätigte Frames werden wiederholt",
                        self.remote,
                        self.sabm_tries(),
                        self.outstanding()
                    ),
                );
                self.reset_vars();
                self.t3 = None;
                self.send_first(Pending::Sabm, now, out);
                out.push(LinkOutput::Reset);
                self.set_state(LinkState::Connecting, out);
            }
            // FRMR sonst, UI, Unbekanntes: ignoriert.
            _ => {}
        }
    }

    fn rx_disconnecting(&mut self, frame: &Frame, out: &mut Vec<LinkOutput>) {
        match frame.control {
            Control::UA { .. } | Control::DM { .. } => {
                debug(out, format!("Verbindung zu {} getrennt", self.remote));
                self.close(DisconnectReason::Local, out);
            }
            Control::DISC { p } => {
                debug(out, "DISC-Kreuzung → UA, getrennt".to_string());
                self.respond(Control::UA { f: p }, out);
                self.close(DisconnectReason::Local, out);
            }
            c if frame.addr.command && c.pf_bit() => {
                self.respond(Control::DM { f: true }, out);
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::link::*;
    use crate::{Address, Callsign, Control, Digi, Frame};

    fn cs(s: &str) -> Callsign {
        Callsign::parse(s).unwrap()
    }

    fn link_with(params: LinkParams) -> Link {
        Link::new(cs("OE2WAO-1"), cs("OE5DXL"), vec![], params)
    }

    fn link() -> Link {
        link_with(LinkParams::default())
    }

    /// Verbunden bei t=0 (UA sofort, RTT 0).
    fn connected_with(params: LinkParams) -> Link {
        let mut l = link_with(params);
        l.connect(0);
        l.receive(&from_peer(Control::UA { f: true }), 0);
        assert_eq!(l.state(), LinkState::Connected);
        l
    }

    fn connected_link() -> Link {
        connected_with(LinkParams::default())
    }

    fn peer_frame(control: Control, command: bool) -> Frame {
        Frame {
            addr: Address {
                dest: cs("OE2WAO-1"),
                src: cs("OE5DXL"),
                digis: vec![],
                command,
            },
            control,
            pid: None,
            info: vec![],
        }
    }

    /// Frame der Gegenstelle; Kommando/Antwort nach üblicher Verwendung
    /// (RR/RNR/REJ gelten hier als Antwort, z. B. auf eine Abfrage).
    fn from_peer(control: Control) -> Frame {
        let command = matches!(
            control,
            Control::SABM { .. } | Control::SABME { .. } | Control::DISC { .. } | Control::I { .. }
        );
        peer_frame(control, command)
    }

    fn sabm_from(call: &str) -> Frame {
        Frame {
            addr: Address {
                dest: cs("OE2WAO-1"),
                src: cs(call),
                digis: vec![],
                command: true,
            },
            control: Control::SABM { p: true },
            pid: None,
            info: vec![],
        }
    }

    fn frames(out: &[LinkOutput]) -> Vec<Frame> {
        out.iter()
            .filter_map(|o| match o {
                LinkOutput::Transmit(f) => Some(f.clone()),
                _ => None,
            })
            .collect()
    }

    fn tx(out: &[LinkOutput]) -> Vec<Control> {
        frames(out).into_iter().map(|f| f.control).collect()
    }

    fn has_debug(out: &[LinkOutput]) -> bool {
        out.iter().any(|o| matches!(o, LinkOutput::Debug(_)))
    }

    // --- Tests aus dem Brief ---

    #[test]
    fn connect_sends_sabm_and_ua_connects() {
        let mut l = link();
        assert_eq!(tx(&l.connect(0)), vec![Control::SABM { p: true }]);
        assert_eq!(l.state(), LinkState::Connecting);
        let out = l.receive(&from_peer(Control::UA { f: true }), 400);
        assert!(out.contains(&LinkOutput::State(LinkState::Connected)));
        assert_eq!(l.stats().rtt_ms, Some(400));
    }

    /// Zählt SABM-Aussendungen bis zum Ende des Aufbaus; gibt die Ausgabe
    /// des letzten Ticks zurück.
    fn run_failed_connect(l: &mut Link) -> (usize, Vec<LinkOutput>) {
        let mut sabms = tx(&l.connect(0)).len();
        let mut last = vec![];
        while l.state() == LinkState::Connecting {
            let now = l.next_deadline().unwrap();
            last = l.tick(now);
            sabms += tx(&last)
                .iter()
                .filter(|c| matches!(c, Control::SABM { .. }))
                .count();
        }
        (sabms, last)
    }

    #[test]
    fn sabm_tries_are_quarter_of_n2_then_disc() {
        // N2 = 10 → 3 SABM, danach ein DISC zum Aufräumen.
        let mut l = link();
        let (sabms, last) = run_failed_connect(&mut l);
        assert_eq!(sabms, 3);
        assert_eq!(tx(&last), vec![Control::DISC { p: true }]);
        assert!(frames(&last)[0].addr.command);
        assert_eq!(l.state(), LinkState::Disconnected);
        assert!(last.contains(&LinkOutput::Closed(DisconnectReason::Timeout)));
        assert!(last.contains(&LinkOutput::State(LinkState::Disconnected)));
        assert_eq!(l.stats().retries, 2);
        assert_eq!(l.next_deadline(), None);
        // Aufgerundet: N2 1..4 → 1, 5..8 → 2, 9 → 3.
        for (n2, want) in [(1, 1), (3, 1), (4, 1), (5, 2), (8, 2), (9, 3)] {
            let mut l = link_with(LinkParams {
                n2,
                ..Default::default()
            });
            assert_eq!(run_failed_connect(&mut l).0, want, "N2 = {n2}");
        }
    }

    #[test]
    fn late_answers_after_cleanup_disc_ignored() {
        for late in [Control::UA { f: true }, Control::DM { f: true }] {
            let mut l = link();
            run_failed_connect(&mut l);
            let out = l.receive(&from_peer(late), 1_000_000);
            assert_eq!(tx(&out), vec![]);
            assert_eq!(l.state(), LinkState::Disconnected);
        }
    }

    #[test]
    fn dm_answer_means_refused() {
        let mut l = link();
        l.connect(0);
        let out = l.receive(&from_peer(Control::DM { f: true }), 50);
        assert!(out.contains(&LinkOutput::Closed(DisconnectReason::Refused)));
        assert_eq!(l.state(), LinkState::Disconnected);
    }

    #[test]
    fn dm_without_final_ignored_while_connecting() {
        // Entscheidung R8: nur DM F=1 ist eine Ablehnung.
        let mut l = link();
        l.connect(0);
        let out = l.receive(&from_peer(Control::DM { f: false }), 50);
        assert_eq!(out, vec![]);
        assert_eq!(l.state(), LinkState::Connecting);
        assert_eq!(l.next_deadline(), Some(3000));
    }

    #[test]
    fn retry_backoff_doubles_t1() {
        // Entscheidung R7: T1_retry = min(T1 * 2^(Versuch-1), t1_max).
        // T1 = 3000, Max 30000; N2 = 20 → 5 SABM-Aussendungen
        let mut l = link_with(LinkParams {
            n2: 20,
            ..Default::default()
        });
        l.connect(0);
        let mut deadlines = vec![l.next_deadline().unwrap()];
        for _ in 0..4 {
            l.tick(*deadlines.last().unwrap());
            deadlines.push(l.next_deadline().unwrap());
        }
        // Abstände 3000, 6000, 12000, 24000, dann begrenzt auf 30000
        assert_eq!(deadlines, vec![3000, 9000, 21_000, 45_000, 75_000]);
        // ebenso für DISC und Abfrage
        let mut l = connected_link(); // RTT 0 → T1 1000
        l.disconnect(0);
        l.tick(1000);
        assert_eq!(l.next_deadline(), Some(3000));
        let mut l = connected_link();
        l.tick(180_000);
        l.tick(181_000);
        assert_eq!(l.next_deadline(), Some(183_000));
        l.tick(183_000);
        assert_eq!(l.next_deadline(), Some(187_000));
    }

    #[test]
    fn local_disconnect_disc_ua() {
        let mut l = connected_link();
        assert_eq!(tx(&l.disconnect(10)), vec![Control::DISC { p: true }]);
        assert_eq!(l.state(), LinkState::Disconnecting);
        assert!(l
            .receive(&from_peer(Control::UA { f: true }), 60)
            .contains(&LinkOutput::Closed(DisconnectReason::Local)));
        assert_eq!(l.state(), LinkState::Disconnected);
    }

    #[test]
    fn remote_disc_answered_with_ua() {
        let mut l = connected_link();
        let out = l.receive(&from_peer(Control::DISC { p: true }), 10);
        assert_eq!(tx(&out), vec![Control::UA { f: true }]);
        assert!(out.contains(&LinkOutput::Closed(DisconnectReason::Remote)));
        assert_eq!(l.state(), LinkState::Disconnected);
    }

    #[test]
    fn t3_idle_poll() {
        let mut l = connected_link(); // verbunden bei t=0
        assert_eq!(l.next_deadline(), Some(180_000));
        let out = l.tick(180_000);
        assert_eq!(tx(&out), vec![Control::RR { nr: 0, pf: true }]);
        assert!(frames(&out)[0].addr.command);
        assert_eq!(l.state(), LinkState::TimerRecovery);
    }

    #[test]
    fn peer_silent_while_connected_times_out() {
        let mut l = connected_link();
        let mut polls = tx(&l.tick(180_000)).len();
        let mut last = vec![];
        while l.state() == LinkState::TimerRecovery {
            let now = l.next_deadline().unwrap();
            last = l.tick(now);
            polls += tx(&last)
                .iter()
                .filter(|c| matches!(c, Control::RR { pf: true, .. }))
                .count();
        }
        assert_eq!(polls, 10);
        let disc = frames(&last);
        assert_eq!(disc.len(), 1);
        assert_eq!(disc[0].control, Control::DISC { p: true });
        assert!(disc[0].addr.command);
        assert!(last.contains(&LinkOutput::Closed(DisconnectReason::Timeout)));
        assert!(last.contains(&LinkOutput::State(LinkState::Disconnected)));
        assert_eq!(l.state(), LinkState::Disconnected);
        assert_eq!(l.next_deadline(), None);
    }

    #[test]
    fn accept_incoming_sabm() {
        let (l, out) = Link::accept(&sabm_from("OE5DXL"), cs("OE2WAO-1"), Default::default(), 0);
        assert_eq!(tx(&out), vec![Control::UA { f: true }]);
        assert_eq!(l.state(), LinkState::Connected);
        assert_eq!(l.remote(), &cs("OE5DXL"));
        assert_eq!(l.local(), &cs("OE2WAO-1"));
        assert_eq!(l.next_deadline(), Some(180_000));
    }

    #[test]
    fn adaptive_t1() {
        // vor dem ersten Messwert: T1 = t1_init
        let mut l = link();
        l.connect(0);
        assert_eq!(l.next_deadline(), Some(3000));
        // nach UA bei 400 ms: erste Messung, Abweichung 400 / 2 = 200 →
        // T1 = clamp(400 + 4 × 200, 1000, 30000) = 1200 ms
        l.receive(&from_peer(Control::UA { f: true }), 400);
        assert_eq!(l.stats().t1_ms, 1200);
        l.disconnect(1000);
        assert_eq!(l.next_deadline(), Some(2200));
    }

    // --- Verbindliche Entscheidungen ---

    #[test]
    fn t1_clamped_to_min_and_max() {
        let mut l = link();
        l.connect(0);
        l.receive(&from_peer(Control::UA { f: true }), 100); // 100 + 4*50 = 300 → 1000
        l.disconnect(0);
        assert_eq!(l.next_deadline(), Some(1000));

        let mut l = link();
        l.connect(0);
        l.receive(&from_peer(Control::UA { f: true }), 20_000); // 20000 + 4*10000 → 30000
        l.disconnect(20_000);
        assert_eq!(l.next_deadline(), Some(50_000));
    }

    #[test]
    fn rtt_is_smoothed_after_first_sample() {
        let mut l = link();
        l.connect(0);
        l.receive(&from_peer(Control::UA { f: true }), 400);
        // T3-Abfrage bei 180400, Antwort 800 ms später
        l.tick(180_400);
        let out = l.receive(&from_peer(Control::RR { nr: 0, pf: true }), 181_200);
        assert!(out.contains(&LinkOutput::State(LinkState::Connected)));
        assert_eq!(l.stats().rtt_ms, Some((7 * 400 + 800) / 8));
    }

    #[test]
    fn karn_no_rtt_sample_after_retransmission() {
        let mut l = link();
        l.connect(0);
        let t = l.next_deadline().unwrap();
        assert_eq!(tx(&l.tick(t)), vec![Control::SABM { p: true }]);
        l.receive(&from_peer(Control::UA { f: true }), t + 200);
        assert_eq!(l.state(), LinkState::Connected);
        let s = l.stats();
        assert_eq!(s.rtt_ms, None);
        assert_eq!(
            (s.rtt_base_ms, s.rtt_per_byte_us, s.rtt_dev_ms),
            (None, None, None)
        );
    }

    #[test]
    fn t1_before_sample_scales_with_digis() {
        // Vor der ersten Messung: t1_init je Teilstrecke hin und zurück,
        // 3000 × (2 × 2 + 1) = 15000 ms.
        let mut l = Link::new(
            cs("OE2WAO-1"),
            cs("OE5DXL"),
            vec![cs("OE2XZR-1"), cs("OE5XBL")],
            LinkParams::default(),
        );
        assert_eq!(l.stats().t1_ms, 15_000);
        l.connect(0);
        assert_eq!(l.stats().t1_ms, 15_000);
        assert_eq!(l.next_deadline(), Some(15_000));
        // begrenzt auf t1_max
        let l = Link::new(
            cs("OE2WAO-1"),
            cs("OE5DXL"),
            vec![cs("OE2XZR-1"), cs("OE5XBL"), cs("OE5XOL")],
            LinkParams::default(),
        );
        assert_eq!(l.stats().t1_ms, 21_000);
        let l = Link::new(
            cs("OE2WAO-1"),
            cs("OE5DXL"),
            vec![cs("OE2XZR-1"); 5],
            LinkParams::default(),
        );
        assert_eq!(l.stats().t1_ms, 30_000);
    }

    #[test]
    fn poll_answer_returns_to_connected_and_restarts_t3() {
        let mut l = connected_link();
        l.tick(180_000);
        let out = l.receive(&from_peer(Control::RR { nr: 0, pf: true }), 180_500);
        assert!(out.contains(&LinkOutput::State(LinkState::Connected)));
        assert_eq!(l.state(), LinkState::Connected);
        assert_eq!(l.next_deadline(), Some(180_500 + 180_000));
        // RNR F=1 beendet die Abfrage ebenfalls, aber die Gegenstelle ist
        // belegt: T1 läuft weiter (Task 5), damit erneut abgefragt wird.
        let mut l = connected_link();
        l.tick(180_000);
        let out = l.receive(&from_peer(Control::RNR { nr: 0, pf: true }), 180_500);
        assert!(out.contains(&LinkOutput::State(LinkState::Connected)));
        assert_eq!(l.next_deadline(), Some(180_500 + 1000));
    }

    #[test]
    fn poll_answer_without_f_does_not_end_recovery() {
        let mut l = connected_link();
        l.tick(180_000);
        l.receive(&from_peer(Control::RR { nr: 0, pf: false }), 180_100);
        assert_eq!(l.state(), LinkState::TimerRecovery);
    }

    #[test]
    fn any_frame_resets_t3() {
        let mut l = connected_link();
        let out = l.receive(
            &peer_frame(
                Control::I {
                    ns: 0,
                    nr: 0,
                    p: false,
                },
                true,
            ),
            5000,
        );
        assert_eq!(tx(&out), vec![]);
        // Seit Task 5: verzögerte Bestätigung (T2) des I-Frames zuerst.
        assert_eq!(l.next_deadline(), Some(5200));
        assert_eq!(tx(&l.tick(5200)), vec![Control::RR { nr: 1, pf: false }]);
        assert_eq!(l.next_deadline(), Some(5000 + 180_000));
        l.receive(&from_peer(Control::RR { nr: 0, pf: false }), 6000);
        assert_eq!(l.next_deadline(), Some(6000 + 180_000));
        assert_eq!(tx(&l.tick(100_000)), vec![]);
        assert_eq!(l.state(), LinkState::Connected);
    }

    #[test]
    fn disc_while_disconnected_answered_with_dm() {
        let mut l = link();
        let out = l.receive(&from_peer(Control::DISC { p: true }), 10);
        let f = frames(&out);
        assert_eq!(tx(&out), vec![Control::DM { f: true }]);
        assert!(!f[0].addr.command);
        assert_eq!(l.state(), LinkState::Disconnected);
        assert!(!out.iter().any(|o| matches!(o, LinkOutput::State(_))));
        // zweiter DISC nach getrennter Verbindung (realer XNet-Fall)
        let mut l = connected_link();
        l.receive(&from_peer(Control::DISC { p: true }), 10);
        let out = l.receive(&from_peer(Control::DISC { p: true }), 20);
        assert_eq!(tx(&out), vec![Control::DM { f: true }]);
    }

    #[test]
    fn sabm_while_connected_resets_link() {
        let mut l = connected_link();
        let out = l.receive(&from_peer(Control::SABM { p: true }), 1000);
        assert_eq!(tx(&out), vec![Control::UA { f: true }]);
        assert_eq!(l.state(), LinkState::Connected);
        assert!(has_debug(&out));
        assert!(!out.iter().any(|o| matches!(o, LinkOutput::State(_))));
        // T3-Abfrage danach mit N(R) = 0
        assert_eq!(l.next_deadline(), Some(181_000));
        assert_eq!(tx(&l.tick(181_000)), vec![Control::RR { nr: 0, pf: true }]);
    }

    #[test]
    fn sabm_during_timer_recovery_resets_to_connected() {
        let mut l = connected_link();
        l.tick(180_000);
        let out = l.receive(&from_peer(Control::SABM { p: true }), 180_100);
        assert_eq!(tx(&out), vec![Control::UA { f: true }]);
        assert!(out.contains(&LinkOutput::State(LinkState::Connected)));
        assert_eq!(l.next_deadline(), Some(180_100 + 180_000));
    }

    #[test]
    fn sabm_collision_while_connecting() {
        let mut l = link();
        l.connect(0);
        let out = l.receive(&from_peer(Control::SABM { p: true }), 100);
        assert_eq!(tx(&out), vec![Control::UA { f: true }]);
        assert!(out.contains(&LinkOutput::State(LinkState::Connected)));
        assert_eq!(l.state(), LinkState::Connected);
    }

    #[test]
    fn disconnect_while_connecting_and_disconnected() {
        let mut l = link();
        assert_eq!(l.disconnect(0), vec![]);
        l.connect(0);
        // Abbruch des Verbindungsaufbaus: ein DISC, sofort lokal getrennt
        let out = l.disconnect(100);
        assert_eq!(tx(&out), vec![Control::DISC { p: true }]);
        assert!(frames(&out)[0].addr.command);
        assert_eq!(l.state(), LinkState::Disconnected);
        assert!(out.contains(&LinkOutput::Closed(DisconnectReason::Local)));
        assert!(out.contains(&LinkOutput::State(LinkState::Disconnected)));
        assert!(!out.contains(&LinkOutput::State(LinkState::Disconnecting)));
        assert_eq!(l.next_deadline(), None);
    }

    #[test]
    fn late_ua_or_dm_after_aborted_connect_is_ignored() {
        for late in [Control::UA { f: true }, Control::DM { f: true }] {
            let mut l = link();
            l.connect(0);
            l.disconnect(100);
            let out = l.receive(&from_peer(late), 200);
            assert_eq!(tx(&out), vec![]);
            assert!(!out.iter().any(|o| matches!(o, LinkOutput::State(_))));
            assert_eq!(l.state(), LinkState::Disconnected);
            assert_eq!(l.next_deadline(), None);
        }
    }

    #[test]
    fn second_disconnect_closes_at_once() {
        let mut l = connected_link();
        l.disconnect(10);
        assert_eq!(l.state(), LinkState::Disconnecting);
        let out = l.disconnect(20);
        assert_eq!(tx(&out), vec![]);
        assert!(out.contains(&LinkOutput::Closed(DisconnectReason::Local)));
        assert_eq!(l.state(), LinkState::Disconnected);
        assert_eq!(l.next_deadline(), None);
        // verspätetes UA ändert nichts mehr
        let out = l.receive(&from_peer(Control::UA { f: true }), 30);
        assert_eq!(out, vec![]);
        assert_eq!(l.state(), LinkState::Disconnected);
    }

    #[test]
    fn disconnect_now_sends_one_disc_and_closes() {
        // Verbunden mit unbestätigten Daten: ein DISC, sofort lokal getrennt.
        let mut l = connected_link();
        l.send(b"offen", 5);
        let out = l.disconnect_now();
        assert_eq!(tx(&out), vec![Control::DISC { p: true }]);
        assert!(out.contains(&LinkOutput::Closed(DisconnectReason::Local)));
        assert!(!out.contains(&LinkOutput::State(LinkState::Disconnecting)));
        assert_eq!(l.state(), LinkState::Disconnected);
        assert_eq!(l.next_deadline(), None);
        // UA danach ändert nichts mehr
        let out = l.receive(&from_peer(Control::UA { f: true }), 30);
        assert_eq!(out, vec![]);
        // Beim Warten auf UA: kein weiteres DISC, lokal getrennt.
        let mut l = connected_link();
        l.disconnect(10);
        let out = l.disconnect_now();
        assert_eq!(tx(&out), vec![]);
        assert!(out.contains(&LinkOutput::Closed(DisconnectReason::Local)));
        assert_eq!(l.state(), LinkState::Disconnected);
        // Getrennt: nichts.
        assert_eq!(l.disconnect_now(), vec![]);
    }

    #[test]
    fn disc_retry_ends_local_after_half_n2() {
        // N2 = 10 (Standard) → DISC höchstens fünfmal
        let mut l = connected_link(); // RTT 0 → T1 1000
        let mut discs = tx(&l.disconnect(10)).len();
        let mut last = vec![];
        let mut now = 10;
        while l.state() == LinkState::Disconnecting {
            now = l.next_deadline().unwrap();
            last = l.tick(now);
            discs += tx(&last).len();
        }
        assert_eq!(discs, 5);
        assert_eq!(now, 10 + 1000 + 2000 + 4000 + 8000 + 16_000);
        assert!(last.contains(&LinkOutput::Closed(DisconnectReason::Local)));
        assert_eq!(l.state(), LinkState::Disconnected);
    }

    #[test]
    fn disc_retry_respects_smaller_n2() {
        // Hälfte aufgerundet: N2 = 1 → 1, 2 → 1, 3 → 2, 7 → 4.
        for (n2, want) in [(1, 1), (2, 1), (3, 2), (7, 4)] {
            let mut l = connected_with(LinkParams {
                n2,
                ..Default::default()
            });
            let mut discs = tx(&l.disconnect(10)).len();
            let mut last = vec![];
            while l.state() == LinkState::Disconnecting {
                let now = l.next_deadline().unwrap();
                last = l.tick(now);
                discs += tx(&last).len();
            }
            assert_eq!(discs, want, "N2 = {n2}");
            assert!(last.contains(&LinkOutput::Closed(DisconnectReason::Local)));
        }
    }

    #[test]
    fn dm_while_connected_is_remote_close() {
        let mut l = connected_link();
        let out = l.receive(&from_peer(Control::DM { f: false }), 10);
        assert_eq!(tx(&out), vec![]);
        assert!(out.contains(&LinkOutput::Closed(DisconnectReason::Remote)));
        assert_eq!(l.state(), LinkState::Disconnected);
    }

    #[test]
    fn closed_comes_before_state_disconnected() {
        let mut l = connected_link();
        let out = l.receive(&from_peer(Control::DISC { p: true }), 10);
        let closed = out
            .iter()
            .position(|o| matches!(o, LinkOutput::Closed(_)))
            .unwrap();
        let state = out
            .iter()
            .position(|o| *o == LinkOutput::State(LinkState::Disconnected))
            .unwrap();
        assert!(closed < state);
    }

    #[test]
    fn response_pf_echoes_command_p() {
        let mut l = connected_link();
        let out = l.receive(&from_peer(Control::DISC { p: false }), 10);
        assert_eq!(tx(&out), vec![Control::UA { f: false }]);
        let mut l = link();
        let out = l.receive(&from_peer(Control::DISC { p: false }), 10);
        assert_eq!(tx(&out), vec![Control::DM { f: false }]);
    }

    #[test]
    fn peer_poll_answered_with_rr_final() {
        let mut l = connected_link();
        let out = l.receive(&peer_frame(Control::RR { nr: 0, pf: true }, true), 10);
        let f = frames(&out);
        assert_eq!(tx(&out), vec![Control::RR { nr: 0, pf: true }]);
        assert!(!f[0].addr.command);
        assert_eq!(l.state(), LinkState::Connected);
    }

    #[test]
    fn addressing_and_command_bits() {
        let mut l = Link::new(
            cs("OE2WAO-1"),
            cs("OE5DXL"),
            vec![cs("OE2XZR-1"), cs("OE5XBL")],
            LinkParams::default(),
        );
        let f = frames(&l.connect(0)).remove(0);
        assert_eq!(f.addr.src, cs("OE2WAO-1"));
        assert_eq!(f.addr.dest, cs("OE5DXL"));
        assert!(f.addr.command);
        assert_eq!(
            f.addr.digis,
            vec![
                Digi {
                    call: cs("OE2XZR-1"),
                    repeated: false
                },
                Digi {
                    call: cs("OE5XBL"),
                    repeated: false
                }
            ]
        );
        assert_eq!(f.pid, None);
    }

    #[test]
    fn accept_uses_reversed_digi_path() {
        let mut sabm = sabm_from("OE5DXL");
        sabm.addr.digis = vec![
            Digi {
                call: cs("OE5XBL"),
                repeated: true,
            },
            Digi {
                call: cs("OE2XZR-1"),
                repeated: true,
            },
        ];
        let (_, out) = Link::accept(&sabm, cs("OE2WAO-1"), Default::default(), 0);
        let f = frames(&out).remove(0);
        assert!(!f.addr.command);
        assert_eq!(f.addr.dest, cs("OE5DXL"));
        let path: Vec<_> = f
            .addr
            .digis
            .iter()
            .map(|d| (d.call.clone(), d.repeated))
            .collect();
        assert_eq!(path, vec![(cs("OE2XZR-1"), false), (cs("OE5XBL"), false)]);
    }

    #[test]
    fn accept_non_sabm_stays_disconnected() {
        let disc = peer_frame(Control::DISC { p: true }, true);
        let (l, out) = Link::accept(&disc, cs("OE2WAO-1"), Default::default(), 0);
        assert_eq!(l.state(), LinkState::Disconnected);
        assert_eq!(tx(&out), vec![Control::DM { f: true }]);
    }

    #[test]
    fn stats_count_frames() {
        let mut l = connected_link(); // 1 SABM tx, 1 UA rx
        l.receive(&from_peer(Control::RR { nr: 0, pf: false }), 5);
        let s = l.stats();
        assert_eq!((s.tx_frames, s.rx_frames, s.retries), (1, 2, 0));
    }

    #[test]
    fn tick_and_deadline_when_idle() {
        let mut l = link();
        assert_eq!(l.next_deadline(), None);
        assert_eq!(l.tick(1_000_000), vec![]);
        let mut l = link();
        l.connect(0);
        assert_eq!(tx(&l.tick(2999)), vec![]); // T1 noch nicht fällig
    }

    #[test]
    fn connect_emits_state_and_debug() {
        let mut l = link();
        let out = l.connect(0);
        assert!(out.contains(&LinkOutput::State(LinkState::Connecting)));
        assert!(has_debug(&out));
    }

    #[test]
    fn receive_never_panics_in_any_state() {
        let setups: Vec<fn() -> Link> = vec![
            link,
            || {
                let mut l = link();
                l.connect(0);
                l
            },
            connected_link,
            || {
                let mut l = connected_link();
                l.tick(180_000);
                l
            },
            || {
                let mut l = connected_link();
                l.disconnect(0);
                l
            },
        ];
        for setup in setups {
            for b in 0..=255u8 {
                for command in [true, false] {
                    let mut l = setup();
                    l.receive(&peer_frame(Control::from_byte(b), command), 10);
                    let _ = l.next_deadline();
                }
            }
        }
    }
}
