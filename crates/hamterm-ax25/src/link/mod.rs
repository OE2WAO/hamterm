//! AX.25-Verbindungsmodus (Link). Zeitlos: `now_ms` wird von außen übergeben,
//! Ergebnisse kommen als `LinkOutput`-Liste zurück.
//!
//! Reihenfolge der Ausgaben: `Debug` → `Transmit` → `Reset`/`Closed` → `State`.
//! Beim Schließen kommt also immer zuerst `Closed(grund)`, dann
//! `State(Disconnected)`. Anstehende I-Frames werden am Ende jedes Aufrufs
//! gesendet (also ggf. nach `State(Connected)`).

use std::collections::VecDeque;

use crate::{Callsign, Control, Frame};

mod connect;
mod data;
pub use data::T2_MS;

/// Längste Ruhe von T1 bei belegtem Kanal (DCD) am Stück, gleich der
/// längsten Sendung der Soundkarte. Bei Dauerträger (Rauschen, offene
/// Rauschsperre) läuft T1 danach wieder, sonst hinge die Verbindung.
pub const DCD_HOLD_MAX_MS: u64 = 20_000;

/// Längste Wartezeit T1 samt Ruhen bei belegtem Kanal, gleich dem höchsten
/// einstellbaren `t1_max_ms`.
const T1_TOTAL_MAX_MS: u64 = 30_000;
mod rtt;

/// Einstellbare Link-Parameter.
#[derive(Clone, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(default))]
pub struct LinkParams {
    pub paclen: usize,
    pub maxframe: u8,
    /// Maximale Anzahl Aussendungen eines Kommandos (Erstversuch eingeschlossen).
    pub n2: u8,
    pub t1_init_ms: u64,
    pub t1_min_ms: u64,
    pub t1_max_ms: u64,
    pub t3_ms: u64,
    /// Funk-Datenrate in Baud (z. B. 300, 1200, 9600; bei der Soundkarte die
    /// Baud des Modems): Startwert der Zeit je Byte
    /// im Laufzeit-Modell für T1, bis Messwerte vorliegen.
    pub radio_baud: u32,
}

/// Vorgabe der Funk-Datenrate.
pub const DEFAULT_RADIO_BAUD: u32 = 1200;

impl Default for LinkParams {
    fn default() -> Self {
        LinkParams {
            paclen: 256,
            maxframe: 4,
            n2: 10,
            t1_init_ms: 3000,
            t1_min_ms: 1000,
            t1_max_ms: 30000,
            t3_ms: 180_000,
            radio_baud: DEFAULT_RADIO_BAUD,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum LinkState {
    Disconnected,
    Connecting,
    Connected,
    TimerRecovery,
    Disconnecting,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum DisconnectReason {
    Local,
    Remote,
    Timeout,
    Refused,
}

/// Kennung eines mit `send` übergebenen Datenblocks.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct SendId(pub u64);

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LinkOutput {
    Transmit(Frame),
    Data(Vec<u8>),
    State(LinkState),
    Closed(DisconnectReason),
    /// Alle Frames des `send`-Aufrufs wurden von der Gegenstelle bestätigt.
    ///
    /// **Nicht garantiert**, wenn ein veraltetes oder doppeltes
    /// SABM-Datagramm (z. B. AXUDP, Mehrwegeempfang) die Gegenstelle während
    /// der Übertragung zurücksetzt und deren UA verloren geht: Dann können
    /// Bestätigungen der neuen Sitzung (Folgenummern modulo 8) alte Frames
    /// scheinbar bestätigen. In diesem Fall meldet nur die Gegenstelle
    /// `Reset`.
    ///
    /// Ebenfalls nicht garantiert nach einem eigenen Neuaufbau (`Reset` auf
    /// dieser Seite), wenn ein veraltetes oder doppeltes UA der Gegenstelle
    /// als Antwort auf den neuen SABM genommen wird, bevor die Gegenstelle
    /// diesen SABM erhalten hat. Dann wurde der Reset aber gemeldet.
    /// Siehe `docs/bekannte-einschraenkungen.md`.
    Delivered(SendId),
    /// Die Verbindung wurde während des Datenaustauschs neu aufgebaut:
    /// SABM der Gegenstelle, nachdem sie eigene Daten bestätigt oder ein
    /// I-Frame in Folge geliefert hatte, oder UA der Gegenstelle, nachdem
    /// eine Bestätigung die Verbindung überquert haben kann (sie hat unsere
    /// I-Frames bestätigt, oder wir haben N(R) ≠ 0 gesendet). Im Zweifel
    /// wird neu aufgebaut; ein doppelter SABM kann daher einen unnötigen
    /// `Reset` auslösen. Daten rund um den Reset können doppelt ankommen oder
    /// fehlen; unbestätigte eigene Daten werden erneut gesendet.
    ///
    /// Setzt ein veraltetes oder doppeltes SABM-Datagramm die Gegenstelle
    /// zurück und geht deren UA verloren, meldet **nur die Gegenstelle**
    /// `Reset`; diese Seite erfährt davon nichts, und ihr `Delivered` ist
    /// dann nicht verlässlich (siehe `docs/bekannte-einschraenkungen.md`).
    Reset,
    Debug(String),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(default))]
pub struct LinkStats {
    pub tx_frames: u32,
    pub rx_frames: u32,
    pub retries: u32,
    /// Geglättete Umlaufzeit (nur Messungen ohne Wiederholung, Karn).
    pub rtt_ms: Option<u64>,
    /// Nutzdaten-Bytes, einmal pro I-Frame beim ersten Aussenden (ohne Wiederholungen).
    pub tx_bytes: u64,
    /// Nutzdaten-Bytes aller in Folge angenommenen I-Frames.
    pub rx_bytes: u64,
    // --- Momentaufnahme des Links (nur über `Link::stats` gefüllt) ---
    /// T1 in ms für die gerade unbestätigten Byte (ohne Verdopplung bei
    /// Wiederholungen): vor der ersten Messung `t1_init_ms` je Teilstrecke,
    /// danach aus dem Laufzeit-Modell.
    pub t1_ms: u64,
    /// Laufzeit-Modell: Grundzeit in ms (`None` vor der ersten Messung).
    pub rtt_base_ms: Option<u64>,
    /// Laufzeit-Modell: Zeit je Byte auf der Strecke in µs.
    pub rtt_per_byte_us: Option<u32>,
    /// Laufzeit-Modell: mittlere Abweichung der Messungen in ms.
    pub rtt_dev_ms: Option<u64>,
    /// T1 (Wiederholung) läuft gerade.
    pub t1_running: bool,
    /// T2 (verzögerte Bestätigung) in ms.
    pub t2_ms: u64,
    /// T2 läuft gerade.
    pub t2_running: bool,
    /// T3 (Leerlauf-Abfrage) in ms.
    pub t3_ms: u64,
    /// Aussendungen des laufenden Kommandos bzw. der Abfrage (0 = keines offen).
    pub tries: u8,
    /// Höchstzahl Aussendungen (N2).
    pub n2: u8,
    /// Gesendete, noch unbestätigte I-Frames.
    pub unacked: u8,
    /// Wartende, noch nicht gesendete I-Frames.
    pub queued: u32,
    /// Eingestellte Fenstergröße (MAXFRAME).
    pub maxframe: u8,
    /// Wirksames Fenster (nach Verlust verkleinert, höchstens `maxframe`).
    pub window: u8,
    /// Höchstlänge des Info-Felds (PACLEN).
    pub paclen: u32,
    /// Die Gegenstelle meldet „belegt“ (RNR).
    pub peer_busy: bool,
}

#[derive(Debug)]
pub struct Link {
    local: Callsign,
    remote: Callsign,
    via: Vec<Callsign>,
    params: LinkParams,
    state: LinkState,
    stats: LinkStats,
    /// Sendefolgevariable V(S).
    vs: u8,
    /// Empfangsfolgevariable V(R).
    vr: u8,
    /// Bestätigungsvariable V(A).
    va: u8,
    /// Ablaufzeitpunkt T1 (Wiederholung), falls aktiv; ohne Ruhe bei DCD
    /// (siehe `t1_due`).
    t1: Option<u64>,
    /// Startzeitpunkt des laufenden T1.
    t1_started: u64,
    /// Dauer des laufenden T1 und wie lange er schon ruhte (belegter Kanal).
    t1_len: u64,
    t1_rested: u64,
    /// Kanal belegt (DCD) seit; T1 ruht währenddessen (`channel_busy`).
    dcd_since: Option<u64>,
    /// Ablaufzeitpunkt T3 (Leerlauf-Abfrage), falls aktiv.
    t3: Option<u64>,
    /// Aussendungen des laufenden Kommandos (SABM, DISC oder Abfrage).
    tries: u8,
    /// Zeitpunkt der ersten Aussendung für die RTT-Messung; `None` nach
    /// einer Wiederholung (Karn).
    rtt_start: Option<u64>,
    /// Sendepuffer: vorn die gesendeten, unbestätigten Frames (N(S) = V(A)…),
    /// dahinter die noch nicht gesendeten.
    txq: VecDeque<data::Chunk>,
    /// Nächste zu vergebende `SendId`.
    next_id: u64,
    /// Ablaufzeitpunkt T2 (verzögerte Bestätigung), falls aktiv.
    t2: Option<u64>,
    /// Gegenstelle meldet „belegt“ (RNR).
    peer_busy: bool,
    /// REJ für die aktuelle Lücke bereits gesendet („REJ exception“).
    rej_sent: bool,
    /// RTT-Messung über einen I-Frame: (N(S), Sendezeit, Byte auf der
    /// Strecke beim Aussenden); `None` nach einer Wiederholung (Karn).
    rtt_iframe: Option<(u8, u64, u64)>,
    /// Laufzeit-Modell für T1 (bleibt über Sitzungen erhalten wie `rtt_ms`).
    rtt: rtt::RttModel,
    /// Karn mit Backoff: Verdopplungen (Exponent), die nach einer
    /// Wiederholung in Kraft bleiben, bis eine gültige Messung kommt.
    t1_backoff: u32,
    /// Wirksames Sendefenster (1..=MAXFRAME), halbiert bei Verlust.
    cwnd: u8,
    /// Verlustereignis läuft (bereits halbiert, noch keine Bestätigung).
    cwnd_loss: bool,
    /// Die Gegenstelle hat in dieser Sitzung eigene I-Frames bestätigt
    /// (V(A) ist vorgerückt).
    peer_acked: bool,
    /// In dieser Sitzung wurde ein I-Frame in Folge angenommen (auch ohne
    /// Inhalt).
    iframe_in_seq: bool,
    /// Wir haben in dieser Sitzung einen Frame mit N(R) ≠ 0 gesendet (I, RR,
    /// RNR, REJ), also Daten der Gegenstelle bestätigt.
    nr_sent: bool,
    /// Framesammler: intakte I-Frames außer Folge, je N(S). Sie erscheinen
    /// erst, wenn alle davor angekommen sind (nie mit Lücke).
    rx_hold: [Option<Vec<u8>>; 8],
    /// Inhalt des zuletzt in Folge angenommenen I-Frames je N(S). Eine
    /// Wiederholung oder eine verspätete Kopie eines schon angenommenen
    /// Frames gleicht ihm und wird nie zurückgehalten. Bleibt über einen
    /// Neuaufbau erhalten (Kopien der alten Sitzung).
    rx_last: [Option<Vec<u8>>; 8],
    /// Probeversuch nach REJ läuft: N(S) des allein wiederholten Frames.
    probe: Option<u8>,
    /// Sammelt die Gegenstelle Frames außer Folge? `None` = noch unbekannt.
    peer_collects: Option<bool>,
    /// Probeversuche ohne Hinweis aufs Sammeln (ab 2 gilt: sammelt nicht).
    probe_misses: u8,
    /// N(R), die wir senden. Meist V(R); nach dem Ausgeben gesammelter
    /// Frames nur so weit, wie die Gegenstelle nachweislich gesendet hat:
    /// Hat sie V(S) zurückgesetzt (Wiederholung mit kleinerem Fenster),
    /// wäre eine Bestätigung darüber hinaus für sie ungültig.
    rx_ack: u8,
    /// N(R) unseres letzten REJ: Kommt genau dieser Frame mit P=1
    /// (Probeversuch), hat die Gegenstelle V(S) nicht zurückgesetzt.
    rej_nr: Option<u8>,
    /// Höchstes V(S) seit dem letzten Zurücksetzen von V(S) auf V(A) (eigene
    /// Wiederholung): Bestätigt eine sammelnde Gegenstelle Frames, die wir
    /// vor der Wiederholung schon gesendet hatten, ist das gültig.
    vs_high: u8,
    /// Lücke gefüllt, die lückenlos gesammelten Frames dahinter noch nicht
    /// bestätigt: (V(R) danach, Zeitpunkt der Entscheidung). Kommt bis dahin
    /// keine weitere Wiederholung, hat die Gegenstelle nur den fehlenden Frame
    /// wiederholt und V(S) behalten: dann bis V(R) bestätigen.
    gap_ack: Option<(u8, u64)>,
    /// Zeitpunkt der letzten so gesendeten Bestätigung (Sicherheitsnetz).
    gap_ack_sent: Option<u64>,
    /// Die Gegenstelle hat eine solche Bestätigung abgelehnt (FRMR oder
    /// Neuaufbau kurz danach): für diese Verbindung nur noch bestätigen, was
    /// sie nach ihrer Wiederholung gesendet hat. Bleibt über einen Neuaufbau
    /// erhalten.
    peer_rewinds: bool,
}

impl Link {
    pub fn new(local: Callsign, remote: Callsign, via: Vec<Callsign>, params: LinkParams) -> Link {
        let cwnd = params.maxframe.clamp(1, 7);
        let rtt = rtt::RttModel::for_radio_baud(params.radio_baud);
        Link {
            local,
            remote,
            via,
            params,
            state: LinkState::Disconnected,
            stats: LinkStats::default(),
            vs: 0,
            vr: 0,
            va: 0,
            t1: None,
            t1_started: 0,
            t1_len: 0,
            t1_rested: 0,
            dcd_since: None,
            t3: None,
            tries: 0,
            rtt_start: None,
            txq: VecDeque::new(),
            next_id: 0,
            t2: None,
            peer_busy: false,
            rej_sent: false,
            rtt_iframe: None,
            rtt,
            t1_backoff: 0,
            cwnd,
            cwnd_loss: false,
            peer_acked: false,
            iframe_in_seq: false,
            nr_sent: false,
            rx_hold: Default::default(),
            rx_last: Default::default(),
            probe: None,
            peer_collects: None,
            probe_misses: 0,
            rx_ack: 0,
            rej_nr: None,
            vs_high: 0,
            gap_ack: None,
            gap_ack_sent: None,
            peer_rewinds: false,
        }
    }

    pub fn state(&self) -> LinkState {
        self.state
    }

    /// Höchstlänge des Info-Felds je I-Frame (siehe [`Self::set_params`]).
    pub fn paclen(&self) -> usize {
        self.params.paclen
    }

    /// Geltende Parameter.
    pub fn params(&self) -> &LinkParams {
        &self.params
    }

    /// Neue Parameter bei laufender Verbindung; sie bleibt bestehen.
    ///
    /// - `paclen` gilt für ab jetzt übergebene Daten; schon Eingereihtes geht
    ///   in der alten Länge hinaus.
    /// - `maxframe`: War das Fenster voll offen, öffnet es bis zum neuen Wert
    ///   (und sendet Wartendes gleich); nach einem Verlust wächst es wie sonst.
    ///   Schon gesendete Frames über einem kleineren Fenster bleiben gültig.
    /// - `n2` zählt ab dem nächsten Ablauf von T1.
    /// - T1: Ein laufender Zeitgeber endet spätestens nach dem neuen
    ///   `t1_max_ms`, sonst gelten die Werte ab dem nächsten Start; die
    ///   gemessene Laufzeit bleibt.
    /// - T3 zählt weiter ab der letzten Aktivität, mit der neuen Frist.
    pub fn set_params(&mut self, params: LinkParams, now_ms: u64) -> Vec<LinkOutput> {
        let mut out = Vec::new();
        if params == self.params {
            return out;
        }
        let open = self.window() == self.max_window() && !self.cwnd_loss;
        let old_t3 = self.params.t3_ms;
        self.params = params;
        let max = self.max_window();
        self.cwnd = if open { max } else { self.cwnd.min(max) };
        if let Some(t) = self.t1 {
            let max = self.params.t1_max_ms;
            self.t1_len = self.t1_len.min(max);
            let latest = self.t1_started.saturating_add(self.t1_rested);
            self.t1 = Some(t.min(latest.saturating_add(max)));
        }
        if let Some(t) = self.t3 {
            let since = t.saturating_sub(old_t3);
            self.t3 = Some(since.saturating_add(self.params.t3_ms));
        }
        self.push_iframes(now_ms, &mut out);
        out
    }

    /// Zähler plus Momentaufnahme der Zeitgeber und des Sendefensters.
    pub fn stats(&self) -> LinkStats {
        let unacked = self.outstanding();
        LinkStats {
            t1_ms: self.t1_ms(),
            t1_running: self.t1.is_some(),
            t2_ms: data::T2_MS,
            t2_running: self.t2.is_some(),
            t3_ms: self.params.t3_ms,
            tries: self.tries,
            n2: self.n2(),
            unacked,
            queued: u32::try_from(self.txq.len())
                .unwrap_or(u32::MAX)
                .saturating_sub(u32::from(unacked)),
            maxframe: self.max_window(),
            window: self.window(),
            paclen: u32::try_from(self.params.paclen).unwrap_or(u32::MAX),
            peer_busy: self.peer_busy,
            rtt_base_ms: self.rtt.base_ms(),
            rtt_per_byte_us: self.rtt.per_byte_us(),
            rtt_dev_ms: self.rtt.dev_ms(),
            ..self.stats
        }
    }

    pub fn local(&self) -> &Callsign {
        &self.local
    }

    pub fn remote(&self) -> &Callsign {
        &self.remote
    }

    /// Digipeater auf dem Weg zur Gegenstelle.
    pub fn via(&self) -> &[Callsign] {
        &self.via
    }

    /// Baut die Verbindung auf (SABM). Wirkungslos außer im Zustand `Disconnected`.
    pub fn connect(&mut self, now_ms: u64) -> Vec<LinkOutput> {
        let mut out = Vec::new();
        self.on_connect(now_ms, &mut out);
        out
    }

    /// Baut die Verbindung ab (DISC). Im Zustand `Disconnected` ohne Ausgabe.
    pub fn disconnect(&mut self, now_ms: u64) -> Vec<LinkOutput> {
        let mut out = Vec::new();
        self.on_disconnect(now_ms, &mut out);
        out
    }

    /// Trennt sofort: ein DISC (ohne Wiederholung) und lokal getrennt, ohne
    /// auf UA zu warten. Im Zustand `Disconnecting` nur lokal getrennt, im
    /// Zustand `Disconnected` ohne Ausgabe.
    pub fn disconnect_now(&mut self) -> Vec<LinkOutput> {
        let mut out = Vec::new();
        self.on_disconnect_now(&mut out);
        out
    }

    /// Übergibt Daten zur Übertragung. Sie werden sofort in Frames zu je
    /// `paclen` Bytes geteilt; `Delivered(id)` folgt, sobald alle bestätigt
    /// sind. Vor dem Verbindungsaufbau wird gepuffert; beim Schließen des
    /// Links werden ungesendete/unbestätigte Daten verworfen (kein
    /// `Delivered`).
    pub fn send(&mut self, data: &[u8], now_ms: u64) -> (SendId, Vec<LinkOutput>) {
        let mut out = Vec::new();
        let id = self.on_send(data, self.params.paclen, &mut out);
        self.push_iframes(now_ms, &mut out);
        (id, out)
    }

    /// Wie `send`, aber ungeteilt in einem Frame, auch über `paclen` hinaus.
    /// Nur für kurze Marken, deren Framegrenzen zählen.
    pub fn send_whole(&mut self, data: &[u8], now_ms: u64) -> (SendId, Vec<LinkOutput>) {
        let mut out = Vec::new();
        let id = self.on_send(data, data.len(), &mut out);
        self.push_iframes(now_ms, &mut out);
        (id, out)
    }

    /// Verarbeitet einen Frame der Gegenstelle. Die Zuordnung zum Link
    /// (Rufzeichen) ist Aufgabe des Aufrufers.
    pub fn receive(&mut self, frame: &Frame, now_ms: u64) -> Vec<LinkOutput> {
        let mut out = Vec::new();
        self.on_receive(frame, now_ms, &mut out);
        self.push_iframes(now_ms, &mut out);
        out
    }

    /// Bearbeitet alle Timer, die bis `now_ms` (einschließlich) abgelaufen sind.
    pub fn tick(&mut self, now_ms: u64) -> Vec<LinkOutput> {
        let mut out = Vec::new();
        self.on_tick(now_ms, &mut out);
        self.push_iframes(now_ms, &mut out);
        out
    }

    /// Der Port meldet, dass er einen Frame dieser Verbindung jetzt wirklich
    /// gesendet hat (Soundkarte: Frames warten, solange der Kanal belegt ist).
    /// Läuft T1 und wartet es auf diesen Frame (I-Frame oder Kommando mit P),
    /// beginnt T1 jetzt neu. So folgt keine weitere Abfrage, bevor die erste
    /// überhaupt gesendet ist.
    pub fn frame_sent(&mut self, control: Control, command: bool, now_ms: u64) {
        if self.t1.is_none() || !command {
            return;
        }
        let awaited = match control {
            Control::I { .. } => true,
            Control::RR { pf, .. } | Control::RNR { pf, .. } | Control::REJ { pf, .. } => pf,
            Control::SABM { p } | Control::SABME { p } | Control::DISC { p } => p,
            _ => false,
        };
        if awaited {
            self.start_t1(now_ms);
        }
    }

    /// Der Port meldet, ob der Kanal belegt ist (DCD). Solange er belegt ist,
    /// ruht T1, höchstens [`DCD_HOLD_MAX_MS`] ab Beginn der Belegung: Die
    /// Gegenstelle sendet gerade (meist die Antwort), eine Abfrage käme
    /// ohnehin erst danach hinaus und erhöhte nur Versuche und Backoff.
    /// Über viele Belegungen zusammen begrenzt (`t1_rest`).
    pub fn channel_busy(&mut self, busy: bool, now_ms: u64) {
        if busy {
            self.dcd_since.get_or_insert(now_ms);
            return;
        }
        let Some(since) = self.dcd_since.take() else {
            return;
        };
        if let Some(t1) = self.t1 {
            let rest = self.t1_rest(since, now_ms);
            self.t1 = Some(t1.saturating_add(rest));
            self.t1_rested = self.t1_rested.saturating_add(rest);
        }
    }

    /// Ruhezeit des laufenden T1 in der Belegung ab `since` bis `until`:
    /// ab dem späteren von Belegung und T1-Start, höchstens bis
    /// `since + DCD_HOLD_MAX_MS`. Ruhte T1 über mehrere Belegungen schon so
    /// lange, wie er dauert, ruht er nicht weiter: Das ist fremder Verkehr,
    /// nicht die Antwort. Samt Ruhen dauert T1 nie länger als
    /// `T1_TOTAL_MAX_MS`.
    fn t1_rest(&self, since: u64, until: u64) -> u64 {
        if self.t1_rested >= self.t1_len {
            return 0;
        }
        let from = since.max(self.t1_started);
        let end = until.min(since.saturating_add(DCD_HOLD_MAX_MS));
        let latest = self.t1_started.saturating_add(T1_TOTAL_MAX_MS);
        let left = latest.saturating_sub(self.t1.unwrap_or(latest));
        end.saturating_sub(from).min(left)
    }

    /// Wirksamer Ablaufzeitpunkt von T1: bei belegtem Kanal um die
    /// (höchstmögliche) Ruhe verschoben, solange sie noch nicht vorbei ist.
    fn t1_due(&self) -> Option<u64> {
        let t1 = self.t1?;
        match self.dcd_since {
            Some(since) if t1 > since.max(self.t1_started) => {
                Some(t1.saturating_add(self.t1_rest(since, u64::MAX)))
            }
            _ => Some(t1),
        }
    }

    /// `true`, solange übergebene Daten noch nicht gesendet oder noch nicht
    /// bestätigt sind (z. B. um vor einem sanften Trennen zu warten).
    pub fn has_pending_data(&self) -> bool {
        !self.txq.is_empty()
    }

    /// Nächster Zeitpunkt, an dem `tick` aufgerufen werden muss.
    pub fn next_deadline(&self) -> Option<u64> {
        [
            self.t1_due(),
            self.t2,
            self.t3,
            self.gap_ack.map(|(_, t)| t),
        ]
        .into_iter()
        .flatten()
        .min()
    }

    /// Nimmt eine eingehende Verbindung an. `remote` ist die Quelle des SABM,
    /// der Rückweg die Digipeater des SABM in umgekehrter Reihenfolge.
    /// Ist der Frame kein SABM, bleibt der Link getrennt und der Frame wird
    /// wie im Zustand `Disconnected` beantwortet.
    pub fn accept(
        incoming_sabm: &Frame,
        local: Callsign,
        params: LinkParams,
        now_ms: u64,
    ) -> (Link, Vec<LinkOutput>) {
        let via = incoming_sabm
            .addr
            .digis
            .iter()
            .rev()
            .map(|d| d.call.clone())
            .collect();
        let mut link = Link::new(local, incoming_sabm.addr.src.clone(), via, params);
        let mut out = Vec::new();
        link.on_accept(incoming_sabm, now_ms, &mut out);
        (link, out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn new_link_is_disconnected() {
        let l = Link::new(
            Callsign::parse("DL1ABC-1").unwrap(),
            Callsign::parse("DB0XYZ").unwrap(),
            vec![],
            LinkParams::default(),
        );
        assert_eq!(l.state(), LinkState::Disconnected);
        assert_eq!(l.stats().tx_frames, 0);
        assert_eq!(l.next_deadline(), None);
        assert_eq!(LinkParams::default().paclen, 256);
    }
}
