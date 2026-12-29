//! Port-Thread Soundkarte: Ton → Rahmen und Rahmen → getastete Aussendung.
//! Ein Thread führt einen Soundkanal mit einem oder mehreren Modems; jedes
//! Modem ist nach außen ein eigener Port wie die anderen ([`PortHandle`]).
//!
//! Ablauf in einem eigenen Thread: Tongerät öffnen, dann PTT öffnen und
//! sofort ausschalten, `Up` an alle Modem-Ports. Das Tongerät zuerst, weil
//! das Öffnen einer seriellen Schnittstelle RTS/DTR kurz setzen kann (Linux):
//! Fehlt das Tongerät, soll das nicht alle 2 s beim Wiederholen geschehen.
//! Danach im Wechsel Eingang lesen (höchstens [`READ_STEP`]) → alle
//! Demodulatoren → `Frame` an den Port des jeweiligen Modems, alle 200 ms
//! `Audio` an alle (DCD des Kanals = ODER aller Modems), und wartende Frames
//! nach p-Persistenz senden. Jede Aussendung gehört genau einem Modem
//! (reihum das nächste mit Wartendem), mit dessen TXDelay, TXTail und Pegel;
//! `Sent` und `Transmit` gehen nur an dessen Port. Beim Einreihen werden
//! Rückmeldungen derselben Verbindung zusammengefasst (siehe `merge`, je
//! Modem), jeder gesendete Frame wird vor dem Durchgang als `Sent` gemeldet.
//! Ein Sendedurchgang schreibt die Tonwerte in kleinen Happen (höchstens
//! [`WRITE_LEAD`] voraus, bzw. den vom Gerät verlangten Mindestvorlauf bei
//! großen Ausgabeblöcken), damit ein Abbruch (Sendezeit, Schließen,
//! Gerätefehler) jederzeit möglich ist; der Eingang wird währenddessen
//! verworfen, nach PTT aus noch für die Eingangslatenz des Geräts (mindestens
//! [`RX_DISCARD`]), weil das eigene Signal gepuffert verspätet ankommen kann.
//!
//! Sicherheit: PTT darf nie an bleiben. Jeder Weg aus dem Sendedurchgang
//! schaltet PTT aus, bevor er weitergeht; zusätzlich schaltet die Sitzung
//! beim Verlassen (Gerätefehler, Beenden) aus, und das PTT-Objekt schaltet im
//! `Drop` aus. Gerätefehler → `Down` an alle Modem-Ports, Warteschlangen
//! aller Modems verworfen, alle 2 s neu öffnen, dann wieder `Up` an alle.
//!
//! Schließen (die Sender aller Modem-Ports verworfen; solange einer offen
//! ist, läuft der Kanal weiter): Wartende Frames, z. B. DISC beim
//! Programmende, gehen mit normalem Kanalzugriff noch hinaus, insgesamt
//! höchstens [`SOUNDCARD_DRAIN_MAX`] ab dem Schließen – die Frist bricht auch
//! einen laufenden Durchgang ab (die Engine wartet beim Programmende nicht
//! länger; danach endet der Prozess, ohne dass `Drop` die PTT ausschaltet). Was nicht mehr
//! hinausgeht, wird mit `Dropped` gemeldet; dann PTT aus, Ende.

use std::collections::VecDeque;
use std::io;
use std::time::{Duration, Instant};

use hamterm_modem::{
    fx25, new_modem, Demodulator, Fx25Stats, ModemMode, ModemParams, Modulator, RxFrame,
};
use tokio::sync::mpsc::error::{TryRecvError, TrySendError};
use tokio::sync::{mpsc, watch};

use super::access::{AccessDecision, ChannelAccess};
use super::audio::{AudioIo, AudioOpener, PttOpener};
use super::ptt::{Ptt, PttConfig};
use crate::axudp::{LiveParams, PortError, PortEvent, PortHandle, PortId, RAW_CAP};
use crate::kiss::TncParams;

/// Welcher Kanal des Tongeräts genutzt wird.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(rename_all = "snake_case"))]
pub enum AudioChannel {
    #[default]
    Mono,
    Left,
    Right,
}

/// Ein Modem auf dem Soundkanal; nach außen ein eigener Port.
#[derive(Clone, Debug, PartialEq)]
pub struct ModemPortConfig {
    pub id: PortId,
    pub modem: ModemParams,
    /// Sendepegel 0–100.
    pub tx_level: u8,
    pub txdelay_ms: u16,
    pub txtail_ms: u16,
    /// Fehlerkorrektur beim Senden (FX.25): 16, 32 oder 64 Prüfbyte, 0 = aus.
    pub fx25: u8,
}

impl ModemPortConfig {
    /// Sendepegel als Spitzenwert 0.0–1.0.
    fn level(&self) -> f32 {
        f32::from(self.tx_level.min(100)) / 100.0
    }
}

/// Ein Soundkanal: Tongerät, Kanal, PTT und Kanalzugriff, gemeinsam für
/// alle Modems darauf.
#[derive(Clone, Debug, PartialEq)]
pub struct SoundcardConfig {
    pub input_device: String,
    pub output_device: String,
    pub channel: AudioChannel,
    pub ptt: PttConfig,
    /// Kanalzugriff: Persistenz, Slottime, Vollduplex. TXDelay und TXTail
    /// gelten je Modem ([`ModemPortConfig`]); die Werte hier werden nicht
    /// verwendet.
    pub tnc: TncParams,
    /// Modems auf diesem Kanal, je ein Port; das erste ist der Grundport.
    pub modems: Vec<ModemPortConfig>,
}

/// Harte Obergrenze eines Sendedurchgangs.
pub const MAX_TX: Duration = Duration::from_secs(20);
/// Abstand der Versuche, Tongerät und PTT nach einem Fehler neu zu öffnen.
pub const SOUNDCARD_REOPEN: Duration = Duration::from_secs(2);
/// Abstand der Pegelmeldungen.
pub const LEVEL_INTERVAL: Duration = Duration::from_millis(200);
/// Höchstens so lange gehen beim Schließen (Port aus, Programmende) wartende
/// Frames noch hinaus, ab dem Schließen gerechnet; ein laufender Durchgang
/// wird an dieser Frist abgebrochen. Kürzer als bei KISS seriell
/// (`TX_DRAIN_MAX`): Die PTT muss aus sein, bevor die Engine beim
/// Programmende aufhört zu warten (5 s, Test
/// `soundcard_exit_keyed_time_fits_exit_wait` in `hamterm-app`).
pub const SOUNDCARD_DRAIN_MAX: Duration = Duration::from_millis(3_500);
/// Eingang nach PTT aus verwerfen, wenn das Gerät keine (größere)
/// Eingangslatenz meldet: Während des Sendens Aufgenommenes kann wegen der
/// Pufferung im Gerät erst nach PTT aus ankommen.
pub const RX_DISCARD: Duration = Duration::from_millis(100);

/// Zeiten des Ports; nur für Tests von den Vorgaben abweichend.
#[doc(hidden)]
#[derive(Clone, Copy, Debug)]
pub struct SoundcardTiming {
    pub max_tx: Duration,
    pub reopen: Duration,
    pub level_interval: Duration,
    /// Höchstens so lange werden beim Schließen wartende Frames noch gesendet.
    pub tx_drain_max: Duration,
    /// Eingang nach PTT aus mindestens so lange verwerfen (länger, wenn das
    /// Gerät eine größere Eingangslatenz meldet).
    pub rx_discard: Duration,
}

impl Default for SoundcardTiming {
    fn default() -> Self {
        Self {
            max_tx: MAX_TX,
            reopen: SOUNDCARD_REOPEN,
            level_interval: LEVEL_INTERVAL,
            tx_drain_max: SOUNDCARD_DRAIN_MAX,
            rx_discard: RX_DISCARD,
        }
    }
}

/// Startet den Kanal-Thread mit den angegebenen Öffnern für Tongerät und
/// PTT. Ein Handle je Modem, in der Reihenfolge von `cfg.modems`.
pub async fn spawn_soundcard_with(
    cfg: SoundcardConfig,
    audio: AudioOpener,
    ptt: PttOpener,
) -> Vec<PortHandle> {
    spawn_soundcard_timed(cfg, audio, ptt, SoundcardTiming::default()).await
}

/// Wie [`spawn_soundcard_with`], mit eigenen Zeiten (für Tests).
#[doc(hidden)]
pub async fn spawn_soundcard_timed(
    cfg: SoundcardConfig,
    audio: AudioOpener,
    ptt: PttOpener,
    timing: SoundcardTiming,
) -> Vec<PortHandle> {
    spawn_thread(cfg, timing, audio, ptt).0
}

fn spawn_thread(
    mut cfg: SoundcardConfig,
    timing: SoundcardTiming,
    audio: AudioOpener,
    ptt: PttOpener,
) -> (Vec<PortHandle>, Option<std::thread::JoinHandle<()>>) {
    let Some(first) = cfg.modems.first().map(|m| m.id) else {
        // Ohne Modem gibt es keinen Port.
        return (Vec::new(), None);
    };
    let mut handles = Vec::new();
    let mut slots = Vec::new();
    for m in std::mem::take(&mut cfg.modems) {
        let (tx, out) = mpsc::channel::<Vec<u8>>(64);
        let (ev, rx) = mpsc::channel::<PortEvent>(64);
        // Persistenz, Slottime und Vollduplex gelten je Kanal: Maßgeblich
        // sind die Werte am Grundport (erstes Modem).
        let (live, live_rx) = watch::channel(LiveParams {
            tnc: Some(TncParams {
                txdelay_ms: m.txdelay_ms,
                txtail_ms: m.txtail_ms,
                ..cfg.tnc
            }),
            tx_level: m.tx_level,
        });
        handles.push(PortHandle {
            id: m.id,
            tx,
            rx,
            live: Some(live),
        });
        slots.push(Slot {
            cfg: m,
            live: live_rx,
            out,
            out_closed: false,
            ev,
            pending: VecDeque::new(),
        });
    }
    let ev_err: Vec<mpsc::Sender<PortEvent>> = slots.iter().map(|s| s.ev.clone()).collect();
    let spawned = std::thread::Builder::new()
        .name(format!("soundcard-{}", first.0))
        .spawn(move || run(cfg, slots, timing, audio, ptt));
    let thread = match spawned {
        Ok(t) => Some(t),
        Err(e) => {
            for ev in ev_err {
                let _ = ev.try_send(PortEvent::Error(PortError::Io(format!(
                    "Port-Thread lässt sich nicht starten: {e}"
                ))));
            }
            None
        }
    };
    (handles, thread)
}

/// Höchste Wartezeit eines Leseaufrufs; bestimmt auch, wie schnell
/// gesendete Frames, das Beenden und die Sendezeitgrenze bemerkt werden.
pub const READ_STEP: Duration = Duration::from_millis(10);
/// So weit schreibt ein Sendedurchgang den Tonwerten voraus (ab PTT an
/// gerechnet). Klein, damit nach einem Abbruch kaum Ton nachläuft.
pub const WRITE_LEAD: Duration = Duration::from_millis(100);
/// Nachlauf nach der Ausgabe des letzten Tonwerts, bevor PTT ausgeht.
pub const PTT_TAIL: Duration = Duration::from_millis(20);
/// Nach einem empfangenen Rahmen (bei FX.25 nach dem Blockende) so lange nicht senden: Der AX.25-Kern
/// bestätigt erst nach T2; seine Bestätigung des letzten Rahmens einer
/// fremden Sendung soll die wartende ersetzen (`merge`), statt dass die alte
/// beim Abfallen der DCD sofort und die neue als zweite Sendung hinausgeht.
/// Gilt für den ganzen Kanal (Empfang an irgendeinem Modem); nicht bei
/// Vollduplex.
pub const ACK_SETTLE: Duration = Duration::from_millis(hamterm_ax25::T2_MS + 100);
/// Untergrenze der Pegelmeldung (Stille).
const LEVEL_FLOOR_DBFS: f32 = -100.0;
/// Schritt beim Warten auf freien Platz im Ereignis-Puffer bzw. beim Wiederöffnen.
const POLL_STEP: Duration = Duration::from_millis(10);

/// Warum eine Sitzung endet.
enum Flow {
    /// Kanal beenden (Ereignis-Empfänger aller Modems verworfen, oder alle
    /// Sender geschlossen und wartende Frames gesendet bzw. verworfen).
    End,
    /// Gerät verloren oder nicht zu öffnen, mit Grund; neu öffnen.
    Lost(String),
}

/// Ausgang eines Sendedurchgangs.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Played {
    Done,
    /// Nach der Sendezeitgrenze abgebrochen.
    Cut,
    /// Beim Schließen an der Frist (`tx_drain_max`) abgebrochen.
    Closed,
}

/// Bitrate des Modems (für die Schätzung der Tondauer beim Bündeln).
fn bit_rate(params: ModemParams) -> u32 {
    params.baud.max(1)
}

/// Tondauer eines Frames (ohne FCS) samt einem Flag danach, mit Bitstopfen
/// und – je nach `fx25` – Fehlerkorrektur.
fn frame_air_time(params: ModemParams, frame: &[u8], fx25: u8) -> Duration {
    let bits = fx25::air_bits(frame, fx25);
    Duration::from_secs_f64(bits as f64 / f64::from(bit_rate(params)))
}

/// Spitzenwert als dBFS, begrenzt auf [`LEVEL_FLOOR_DBFS`]…0.
fn dbfs(peak: f32) -> f32 {
    if peak <= 0.0 {
        return LEVEL_FLOOR_DBFS;
    }
    (20.0 * peak.log10()).clamp(LEVEL_FLOOR_DBFS, 0.0)
}

/// Kleiner Zufallsgenerator (xorshift32) für den Kanalzugriff.
struct XorShift(u32);

impl XorShift {
    fn from_time() -> Self {
        let seed = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0x9E37_79B9, |d| d.subsec_nanos() ^ d.as_secs() as u32);
        Self(seed | 1)
    }

    fn next_u8(&mut self) -> u8 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        self.0 = x;
        (x >> 24) as u8
    }
}

/// Dauer, für die der Eingang nach PTT aus verworfen wird.
/// Gemeldete Eingangslatenz, mindestens aber `fallback` (manche Geräte
/// melden zu wenig, weil Puffer im Funkgerät/USB-Codec nicht mitzählen).
fn rx_discard_window(reported: Option<Duration>, fallback: Duration) -> Duration {
    reported.map_or(fallback, |l| l.max(fallback))
}

fn read_lost(e: io::Error) -> Flow {
    Flow::Lost(format!("Lesefehler am Tongerät: {e} – Gerät getrennt?"))
}

fn write_lost(e: io::Error) -> Flow {
    Flow::Lost(format!("Schreibfehler am Tongerät: {e} – Gerät getrennt?"))
}

/// Ein Modem des Kanals mit seinem Port nach außen.
struct Slot {
    cfg: ModemPortConfig,
    /// Im Betrieb geänderte Werte (siehe [`Port::take_live`]).
    live: watch::Receiver<LiveParams>,
    out: mpsc::Receiver<Vec<u8>>,
    /// Alle Sender dieses Modem-Ports geschlossen.
    out_closed: bool,
    ev: mpsc::Sender<PortEvent>,
    /// Zu sendende Frames (ohne FCS).
    pending: VecDeque<Vec<u8>>,
}

/// Modulator und Demodulator eines Modems.
struct ModemDev {
    modulator: Box<dyn Modulator>,
    demod: Box<dyn Demodulator>,
}

/// Geöffnete Geräte einer Sitzung; `modems` in der Reihenfolge der Slots.
struct Dev {
    io: Box<dyn AudioIo>,
    ptt: Box<dyn Ptt>,
    modems: Vec<ModemDev>,
    /// Modem passt nicht zur Abtastrate: kein `Up`, der Port meldet den Fehler.
    unfit: Vec<bool>,
    rate: u32,
}

impl Dev {
    /// DCD des Kanals: irgendein Modem hört ein Signal.
    fn dcd(&self) -> bool {
        self.modems.iter().any(|m| m.demod.dcd())
    }
}

struct Port {
    /// Kanal (Gerät, PTT, Zugriff); die Modems stehen in `slots`.
    cfg: SoundcardConfig,
    timing: SoundcardTiming,
    slots: Vec<Slot>,
    /// Ab diesem Modem wird das nächste mit Wartendem gesucht (reihum).
    next_tx: usize,
    rng: XorShift,
    /// Zuletzt gemeldeter Öffnungsfehler (gleicher Fehler nicht alle 2 s erneut).
    last_open_error: Option<String>,
    /// Alle Sender geschlossen: wartende Frames bis zu diesem Zeitpunkt
    /// noch senden (normaler Kanalzugriff), dann enden.
    closing: Option<Instant>,
}

fn run(
    cfg: SoundcardConfig,
    slots: Vec<Slot>,
    timing: SoundcardTiming,
    audio: AudioOpener,
    ptt: PttOpener,
) {
    let mut port = Port {
        cfg,
        timing,
        slots,
        next_tx: 0,
        rng: XorShift::from_time(),
        last_open_error: None,
        closing: None,
    };
    loop {
        if port.all_gone() {
            return;
        }
        let reason = match port.open_and_run(&audio, &ptt) {
            Flow::End => return,
            Flow::Lost(reason) => reason,
        };
        // Nach einem Ausfall nichts Liegengebliebenes nachsenden, bei
        // keinem Modem.
        port.clear_pending();
        if port
            .emit_all(|| PortEvent::Down {
                reason: reason.clone(),
            })
            .is_err()
        {
            return;
        }
        // Wiederöffnen erst nach der Frist; gesendete Frames werden
        // verworfen, Beenden bleibt währenddessen möglich.
        let deadline = Instant::now() + port.timing.reopen;
        loop {
            if port.all_gone() || port.discard_waiting().is_err() {
                return;
            }
            let now = Instant::now();
            if now >= deadline {
                break;
            }
            std::thread::sleep(POLL_STEP.min(deadline - now));
        }
    }
}

impl Port {
    /// Öffnet erst das Tongerät, dann die PTT (und schaltet sie sofort aus),
    /// und führt die Sitzung. Bei Rückkehr ist die PTT aus und geschlossen.
    fn open_and_run(&mut self, audio: &AudioOpener, ptt: &PttOpener) -> Flow {
        let io = match audio() {
            Ok(io) => io,
            Err(e) => return self.open_failed(format!("Tongerät lässt sich nicht öffnen: {e}")),
        };
        let rate = io.sample_rate();
        if rate == 0 {
            return self.open_failed("Tongerät meldet keine Abtastrate".into());
        }
        let mut ptt = match ptt() {
            Ok(p) => p,
            Err(e) => {
                let text = if self.cfg.ptt.kind == super::ptt::PttKind::Cm108 {
                    super::cm108::cm108_open_error(&e, cfg!(unix))
                } else {
                    match crate::kiss_serial::open_error(&self.cfg.ptt.device, &e, cfg!(unix)) {
                        PortError::Device(t) => format!("PTT: {t}"),
                        other => format!("PTT: {other:?}"),
                    }
                };
                return self.open_failed(text);
            }
        };
        if let Err(e) = ptt.set(false) {
            // Sofort schließen (Drop versucht noch einmal auszuschalten),
            // bevor `open_failed` womöglich auf Platz im Puffer wartet.
            drop(ptt);
            return self.open_failed(format!(
                "PTT an {} lässt sich nicht schalten: {e}",
                self.cfg.ptt.label()
            ));
        }
        self.last_open_error = None;
        // FSK braucht mindestens 4 Abtastwerte je Bit; sonst bliebe das Modem
        // ohne Hinweis taub. Meldung nur an dessen Port (Status Fehler, kein
        // `Up`), der Kanal läuft weiter.
        let mut unfit = vec![false; self.slots.len()];
        for i in 0..self.slots.len() {
            let m = self.slots[i].cfg.modem;
            if matches!(m.mode, ModemMode::Fsk { .. }) && u64::from(rate) < 4 * u64::from(m.baud) {
                let text = format!(
                    "Abtastrate {rate} Hz reicht für FSK {} Bd nicht (mindestens {} Hz nötig)",
                    m.baud,
                    4 * u64::from(m.baud)
                );
                unfit[i] = true;
                if let Err(flow) = self.emit_to(i, PortEvent::Error(PortError::Modem(text))) {
                    return flow;
                }
            }
        }
        self.take_live();
        let modems = self
            .slots
            .iter()
            .map(|s| {
                let (mut modulator, demod) = new_modem(s.cfg.modem, rate, s.cfg.level());
                modulator.set_fx25(s.cfg.fx25);
                ModemDev { modulator, demod }
            })
            .collect();
        let mut dev = Dev {
            io,
            ptt,
            modems,
            unfit,
            rate,
        };
        let flow = match self.session(&mut dev) {
            Err(flow) => flow,
            Ok(never) => match never {},
        };
        // Sicherheitsnetz: auf jedem Weg aus der Sitzung PTT aus (danach
        // schaltet auch das Verwerfen von `dev` noch einmal aus).
        let _ = dev.ptt.set(false);
        flow
    }

    /// Öffnen gescheitert: Fehler an alle Modem-Ports melden (nur bei neuem Text).
    fn open_failed(&mut self, text: String) -> Flow {
        if self.last_open_error.as_deref() != Some(text.as_str()) {
            self.last_open_error = Some(text.clone());
            if self
                .emit_all(|| PortEvent::Error(PortError::Device(text.clone())))
                .is_err()
            {
                return Flow::End;
            }
        }
        Flow::Lost(text)
    }

    /// Empfangen, melden und bei wartenden Frames senden, bis zum Ende oder
    /// einem Gerätefehler.
    fn session(&mut self, d: &mut Dev) -> Result<std::convert::Infallible, Flow> {
        let fit: Vec<usize> = (0..self.slots.len()).filter(|&i| !d.unfit[i]).collect();
        for i in fit {
            self.emit_to(i, PortEvent::Up)?;
        }
        let mut access = ChannelAccess::new(self.cfg.tnc);
        let mut buf: Vec<f32> = Vec::with_capacity(d.rate as usize / 10);
        // Empfangene Rahmen je Modem.
        let mut frames: Vec<Vec<RxFrame>> = d.modems.iter().map(|_| Vec::new()).collect();
        // Schon gemeldete Rahmen mit falscher Prüfsumme je Modem.
        let mut bad_seen = vec![0u64; d.modems.len()];
        let mut fx25_seen = vec![Fx25Stats::default(); d.modems.len()];
        let mut peak = 0.0f32;
        let mut next_level = Instant::now() + self.timing.level_interval;
        // Kanalzugriff: nächster Versuch nicht vor diesem Zeitpunkt.
        let mut retry_at: Option<Instant> = None;
        // Nach PTT aus: Eingang aus Lesevorgängen, die vor diesem Zeitpunkt
        // beginnen, verwerfen (eigenes Signal, verspätet geliefert).
        let mut mute_until: Option<Instant> = None;
        // Nach einem empfangenen Rahmen: nicht vor diesem Zeitpunkt senden
        // ([`ACK_SETTLE`]).
        let mut settle_until: Option<Instant> = None;
        loop {
            self.take_waiting()?;
            // Nach dem Abholen der Frames: Was nach einer Änderung eingereiht
            // wurde, geht sicher mit den neuen Werten hinaus.
            if self.take_live() {
                access.set(self.cfg.tnc);
                retry_at = None;
                for (m, s) in d.modems.iter_mut().zip(&self.slots) {
                    m.modulator.set_level(s.cfg.level());
                }
            }
            if self.all_gone() {
                return Err(Flow::End);
            }
            if let Some(deadline) = self.closing {
                if !self.has_pending() {
                    return Err(Flow::End);
                }
                if Instant::now() >= deadline {
                    self.give_up("Kanal belegt, Zeit zum Senden abgelaufen");
                    return Err(Flow::End);
                }
            }
            buf.clear();
            let read_start = Instant::now();
            d.io.read(&mut buf, READ_STEP).map_err(read_lost)?;
            match mute_until {
                Some(t) if read_start < t => buf.clear(),
                Some(_) => mute_until = None,
                None => {}
            }
            peak = buf.iter().fold(peak, |m, v| m.max(v.abs()));
            // Jeder Lesevorgang geht an alle Demodulatoren.
            let mut heard = false;
            for (m, out) in d.modems.iter_mut().zip(frames.iter_mut()) {
                let blocks = m.demod.fx25_stats().frames;
                m.demod.process(&buf, out);
                // Ein FX.25-Block läuft nach dem Rahmen noch weiter (Füllung,
                // Prüfbyte): die Wartezeit zählt ab seinem Ende, sonst ginge
                // die Antwort hinaus, während die Gegenstelle noch umschaltet.
                heard |= !out.is_empty() || m.demod.fx25_stats().frames != blocks;
            }
            if heard && !self.cfg.tnc.full_duplex {
                settle_until = Some(Instant::now() + ACK_SETTLE);
            }
            for (i, out) in frames.iter_mut().enumerate() {
                for f in out.drain(..) {
                    self.emit_to(
                        i,
                        PortEvent::FrameMeasured {
                            raw: f.data,
                            quality: f.quality,
                            level_dbfs: f.level_dbfs,
                            txdelay_ms: f.txdelay_ms,
                        },
                    )?;
                }
            }
            let now = Instant::now();
            if now >= next_level {
                let (level_dbfs, dcd) = (dbfs(peak), d.dcd());
                self.report_all(|| PortEvent::Audio { level_dbfs, dcd })?;
                for (i, seen) in bad_seen.iter_mut().enumerate() {
                    let total = d.modems[i].demod.bad_frames();
                    let new = total.saturating_sub(*seen);
                    *seen = total;
                    if new > 0 {
                        self.emit_to(i, PortEvent::BadFrames(new.min(u32::MAX.into()) as u32))?;
                    }
                }
                for (i, seen) in fx25_seen.iter_mut().enumerate() {
                    let total = d.modems[i].demod.fx25_stats();
                    let frames = total.frames.saturating_sub(seen.frames) as u32;
                    let rescued = total.rescued.saturating_sub(seen.rescued) as u32;
                    *seen = total;
                    if frames > 0 {
                        self.emit_to(i, PortEvent::Fx25 { frames, rescued })?;
                    }
                }
                peak = 0.0;
                next_level = now + self.timing.level_interval;
            }
            if !self.has_pending()
                || retry_at.is_some_and(|t| now < t)
                || settle_until.is_some_and(|t| now < t)
            {
                continue;
            }
            match access.decide(d.dcd(), self.rng.next_u8()) {
                AccessDecision::Transmit => {
                    retry_at = None;
                    let Some(i) = self.next_ready() else {
                        continue;
                    };
                    self.next_tx = (i + 1) % self.slots.len();
                    self.transmit(d, i)?;
                    // Pegel des eigenen Signals nicht melden.
                    peak = 0.0;
                    let window = rx_discard_window(d.io.input_latency(), self.timing.rx_discard);
                    mute_until = Some(Instant::now() + window);
                }
                AccessDecision::WaitFor(t) => retry_at = Some(now + t),
            }
        }
    }

    /// Übernimmt im Betrieb geänderte Werte in die Konfiguration; `true`,
    /// wenn es welche gab.
    fn take_live(&mut self) -> bool {
        let mut any = false;
        for (i, s) in self.slots.iter_mut().enumerate() {
            if !s.live.has_changed().unwrap_or(false) {
                continue;
            }
            any = true;
            let new = *s.live.borrow_and_update();
            s.cfg.tx_level = new.tx_level;
            if let Some(t) = new.tnc {
                s.cfg.txdelay_ms = t.txdelay_ms;
                s.cfg.txtail_ms = t.txtail_ms;
                if i == 0 {
                    self.cfg.tnc = t;
                }
            }
        }
        any
    }

    /// Das nächste Modem mit Wartendem, reihum ab `next_tx`.
    fn next_ready(&self) -> Option<usize> {
        let n = self.slots.len();
        (0..n)
            .map(|k| (self.next_tx + k) % n)
            .find(|&i| !self.slots[i].pending.is_empty())
    }

    fn has_pending(&self) -> bool {
        self.slots.iter().any(|s| !s.pending.is_empty())
    }

    fn clear_pending(&mut self) {
        for s in &mut self.slots {
            s.pending.clear();
        }
    }

    /// Die Ereignis-Empfänger aller Modem-Ports sind verworfen.
    fn all_gone(&self) -> bool {
        self.slots.iter().all(|s| s.ev.is_closed())
    }

    /// Wartende Frames von Modem `i` für einen Durchgang: weitere, solange
    /// die geschätzte Tondauer `limit` nicht erreicht. Mindestens einer,
    /// außer beim Schließen (dann muss auch der erste in die Restzeit passen).
    fn take_batch(&mut self, i: usize, limit: Duration, at_least_one: bool) -> Vec<Vec<u8>> {
        let slot = &mut self.slots[i];
        let m = &slot.cfg;
        let mut total = Duration::from_millis(u64::from(m.txdelay_ms) + u64::from(m.txtail_ms));
        let mut batch = Vec::new();
        while let Some(f) = slot.pending.front() {
            let t = total + frame_air_time(m.modem, f, m.fx25);
            if (!batch.is_empty() || !at_least_one) && t >= limit {
                break;
            }
            total = t;
            batch.extend(slot.pending.pop_front());
        }
        batch
    }

    /// Ein Sendedurchgang von Modem `i`. PTT ist bei Rückkehr auf jedem Weg aus.
    fn transmit(&mut self, d: &mut Dev, i: usize) -> Result<(), Flow> {
        let batch = match self.closing {
            None => self.take_batch(i, self.timing.max_tx, true),
            Some(deadline) => {
                let left = deadline.saturating_duration_since(Instant::now());
                self.take_batch(i, self.timing.max_tx.min(left), false)
            }
        };
        if batch.is_empty() {
            // Nur beim Schließen: Der Durchgang dieses Modems passt nicht
            // mehr (z. B. lange TXDelay). Nur dessen Frames verwerfen; die
            // anderen Modems kommen danach noch dran.
            self.give_up_slot(i, "Zeit zum Senden reicht nicht mehr");
            return Ok(());
        }
        let m = self.slots[i].cfg.clone();
        let samples = d.modems[i]
            .modulator
            .modulate(&batch, m.txdelay_ms, m.txtail_ms);
        // Vor dem Einschalten melden: `emit` kann warten, das darf nie bei
        // gedrückter PTT geschehen. `Sent`: was tatsächlich hinausgeht
        // (nach dem Zusammenfassen), für den Monitor.
        for f in &batch {
            self.emit_to(i, PortEvent::Sent(f.clone()))?;
        }
        self.emit_to(i, PortEvent::Transmit(true))?;
        let played = match d.ptt.set(true) {
            Ok(()) => self.play(d, &samples),
            Err(e) => Err(Flow::Lost(format!(
                "PTT lässt sich nicht einschalten: {e} – Gerät getrennt?"
            ))),
        };
        // PTT aus – auf jedem Weg, vor allem anderen.
        let off = d.ptt.set(false);
        // Eigenes Signal nicht dekodieren: bis jetzt Eingegangenes verwerfen,
        // bei allen Modems.
        let mut scratch = Vec::new();
        let drained = d.io.read(&mut scratch, Duration::ZERO);
        for m in &mut d.modems {
            m.demod.reset();
        }
        // Anzeige auch nach Fehlern zurücksetzen (Fehler hier sind zweitrangig).
        let shown = self.emit_to(i, PortEvent::Transmit(false));
        let played = played?;
        if let Err(e) = off {
            return Err(Flow::Lost(format!(
                "PTT lässt sich nicht ausschalten: {e} – Gerät getrennt?"
            )));
        }
        drained.map_err(read_lost)?;
        shown?;
        if played == Played::Closed {
            let raw = batch
                .first()
                .map(|f| f[..f.len().min(RAW_CAP)].to_vec())
                .unwrap_or_default();
            let _ = self.report_to(
                i,
                PortEvent::Dropped {
                    reason: format!(
                        "Sendung beim Schließen abgebrochen ({} Frame(s)): Zeit zum Senden abgelaufen",
                        batch.len()
                    ),
                    raw,
                },
            );
            self.give_up("Zeit zum Senden abgelaufen");
            return Err(Flow::End);
        }
        if played == Played::Cut {
            self.emit_to(
                i,
                PortEvent::Error(PortError::Device(format!(
                    "Sendezeit überschritten – Sendung nach {} s abgebrochen",
                    self.timing.max_tx.as_secs_f32()
                ))),
            )?;
        }
        Ok(())
    }

    /// Schreibt die Tonwerte in kleinen Happen (höchstens [`WRITE_LEAD`]
    /// voraus) und wartet, bis alles ausgegeben ist, plus [`PTT_TAIL`].
    /// Der Eingang wird dabei verworfen. Bricht an der Sendezeitgrenze ab,
    /// nach dem Schließen auch an dessen Frist.
    fn play(&mut self, d: &mut Dev, samples: &[f32]) -> Result<Played, Flow> {
        let start = Instant::now();
        let rate = f64::from(d.rate);
        let mut pos = 0usize;
        let mut scratch: Vec<f32> = Vec::new();
        let mut drained_at: Option<Instant> = None;
        loop {
            let now = Instant::now();
            let elapsed = now - start;
            match drained_at {
                Some(t) if now - t >= PTT_TAIL => return Ok(Played::Done),
                Some(_) => {}
                None if elapsed >= self.timing.max_tx => return Ok(Played::Cut),
                None => {}
            }
            self.take_waiting()?;
            if self.all_gone() {
                return Err(Flow::End);
            }
            // Nach dem Schließen begrenzt die Frist auch den laufenden
            // Durchgang: Die Engine wartet nicht länger auf den Thread.
            if drained_at.is_none() && self.closing.is_some_and(|t| Instant::now() >= t) {
                return Ok(Played::Closed);
            }
            if pos < samples.len() {
                // Holt das Gerät in großen Blöcken ab, muss mindestens ein
                // Block bereitliegen (sonst Lücken mitten im Rahmen).
                let lead = WRITE_LEAD.max(d.io.min_write_lead());
                let due = ((elapsed + lead).as_secs_f64() * rate) as usize;
                let end = due.min(samples.len());
                if end > pos {
                    d.io.write(&samples[pos..end]).map_err(write_lost)?;
                    pos = end;
                }
            } else if drained_at.is_none() && d.io.pending_output().is_zero() {
                drained_at = Some(Instant::now());
            }
            // Eingang verwerfen; wartet zugleich bis zum nächsten Schritt.
            scratch.clear();
            d.io.read(&mut scratch, READ_STEP).map_err(read_lost)?;
        }
    }

    /// Übernimmt gesendete Frames aller Modems. Sind die Sender aller
    /// Modem-Ports geschlossen, beginnt das Schließen: wartende Frames gehen
    /// noch hinaus, höchstens `tx_drain_max` lang (wie bei KISS seriell vor
    /// der Ausstiegsfolge).
    fn take_waiting(&mut self) -> Result<(), Flow> {
        for s in &mut self.slots {
            loop {
                match s.out.try_recv() {
                    Ok(frame) => super::merge::enqueue(&mut s.pending, frame),
                    Err(TryRecvError::Empty) => break,
                    Err(TryRecvError::Disconnected) => {
                        s.out_closed = true;
                        break;
                    }
                }
            }
        }
        if self.closing.is_none() && self.slots.iter().all(|s| s.out_closed) {
            self.closing = Some(Instant::now() + self.timing.tx_drain_max);
        }
        Ok(())
    }

    /// Ohne Gerät: gesendete Frames verwerfen. `Err(End)`: alle Sender
    /// geschlossen (ohne Gerät gibt es nichts mehr zu senden).
    fn discard_waiting(&mut self) -> Result<(), Flow> {
        self.take_waiting()?;
        self.clear_pending();
        if self.closing.is_some() {
            return Err(Flow::End);
        }
        Ok(())
    }

    /// Schließen: restliche Frames aller Modems verwerfen, mit Hinweis an
    /// das jeweilige Modem.
    fn give_up(&mut self, why: &str) {
        for i in 0..self.slots.len() {
            self.give_up_slot(i, why);
        }
    }

    /// Schließen: restliche Frames von Modem `i` verwerfen, mit Hinweis.
    fn give_up_slot(&mut self, i: usize, why: &str) {
        let pending = &mut self.slots[i].pending;
        let Some(first) = pending.front() else {
            return;
        };
        let raw = first[..first.len().min(RAW_CAP)].to_vec();
        let reason = format!(
            "{} wartende(s) Frame(s) beim Schließen nicht gesendet: {why}",
            pending.len()
        );
        pending.clear();
        let _ = self.report_to(i, PortEvent::Dropped { reason, raw });
    }

    /// Meldet ein Ereignis an Modem `i`, ohne es zu verlieren; bei vollem
    /// Puffer wird in kurzen Schritten gewartet (nie bei gedrückter PTT
    /// aufgerufen). Ist der Empfänger dieses Modems verworfen, geht das
    /// Ereignis verloren; `Err(End)` erst, wenn alle verworfen sind.
    fn emit_to(&mut self, i: usize, event: PortEvent) -> Result<(), Flow> {
        let mut event = event;
        loop {
            match self.slots[i].ev.try_send(event) {
                Ok(()) => return Ok(()),
                Err(TrySendError::Closed(_)) => return self.gone_check(),
                Err(TrySendError::Full(e)) => {
                    event = e;
                    self.take_waiting()?;
                    std::thread::sleep(POLL_STEP);
                }
            }
        }
    }

    /// Wie [`Self::emit_to`], an alle Modem-Ports.
    fn emit_all(&mut self, event: impl Fn() -> PortEvent) -> Result<(), Flow> {
        for i in 0..self.slots.len() {
            self.emit_to(i, event())?;
        }
        Ok(())
    }

    /// Meldung an Modem `i`, die bei vollem Puffer verworfen wird (Pegel,
    /// Hinweise beim Schließen).
    fn report_to(&self, i: usize, event: PortEvent) -> Result<(), Flow> {
        match self.slots[i].ev.try_send(event) {
            Err(TrySendError::Closed(_)) => self.gone_check(),
            _ => Ok(()),
        }
    }

    /// Wie [`Self::report_to`], an alle Modem-Ports.
    fn report_all(&self, event: impl Fn() -> PortEvent) -> Result<(), Flow> {
        for i in 0..self.slots.len() {
            self.report_to(i, event())?;
        }
        Ok(())
    }

    /// `Err(End)`, wenn kein Modem-Port mehr Ereignisse annimmt.
    fn gone_check(&self) -> Result<(), Flow> {
        if self.all_gone() {
            Err(Flow::End)
        } else {
            Ok(())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::axudp::PortError;
    use crate::soundcard::audio::{sim_air, sim_air_loopback, sim_air_shared, AudioIo, SimAudio};
    use crate::soundcard::ptt::Ptt;
    use std::io;
    use std::sync::{Arc, Mutex};
    use std::time::Instant;
    use tokio::time::timeout;

    const RATE: u32 = 48_000;

    /// FSK 9600 Bd mit G3RUH-Scrambler.
    const FSK9600: ModemParams = ModemParams {
        mode: hamterm_modem::ModemMode::Fsk { scrambler: true },
        baud: 9600,
    };

    fn modem(id: u32, params: ModemParams) -> ModemPortConfig {
        ModemPortConfig {
            id: PortId(id),
            modem: params,
            tx_level: 50,
            txdelay_ms: 50,
            txtail_ms: 10,
            fx25: 0,
        }
    }

    /// Kanal mit den angegebenen Modems (Ports `id`, `id + 1`, …).
    fn cfg_modems(id: u32, params: &[ModemParams]) -> SoundcardConfig {
        SoundcardConfig {
            input_device: "sim".into(),
            output_device: "sim".into(),
            channel: AudioChannel::Mono,
            ptt: PttConfig::default(),
            tnc: TncParams {
                txdelay_ms: 50,
                persist: 255,
                slottime_ms: 10,
                txtail_ms: 10,
                full_duplex: false,
            },
            modems: params.iter().zip(id..).map(|(p, i)| modem(i, *p)).collect(),
        }
    }

    fn cfg(id: u32) -> SoundcardConfig {
        cfg_modems(id, &[ModemParams::AFSK1200])
    }

    fn fast() -> SoundcardTiming {
        SoundcardTiming {
            max_tx: MAX_TX,
            reopen: Duration::from_millis(100),
            level_interval: LEVEL_INTERVAL,
            tx_drain_max: SOUNDCARD_DRAIN_MAX,
            rx_discard: RX_DISCARD,
        }
    }

    /// Protokoll der Test-PTT: (Zeitpunkt, an).
    type PttLog = Arc<Mutex<Vec<(Instant, bool)>>>;

    /// Test-PTT. Schaltet im `Drop` absichtlich **nicht** aus: Die Tests
    /// sollen zeigen, dass der Port-Thread selbst ausschaltet.
    struct TestPtt(PttLog);

    impl Ptt for TestPtt {
        fn set(&mut self, on: bool) -> io::Result<()> {
            self.0.lock().unwrap().push((Instant::now(), on));
            Ok(())
        }
    }

    #[derive(Default)]
    struct AudioLog {
        opened: usize,
        /// (Zeitpunkt, Anzahl Werte) je `write`.
        writes: Vec<(Instant, usize)>,
        /// Eingang verzögert liefern (wie ein Gerät mit Eingangspuffer);
        /// wird auch als Eingangslatenz gemeldet.
        input_delay: Option<Duration>,
        /// Zeitpunkt, zu dem alles bisher Geschriebene ausgegeben ist.
        playout_end: Option<Instant>,
        fail_write: bool,
    }

    /// Sim-Tongerät mit Protokoll und Fehlereinspeisung.
    struct LogAudio {
        inner: SimAudio,
        log: Arc<Mutex<AudioLog>>,
        /// Bei `input_delay`: gelesen, aber noch nicht „angekommen“.
        delayed: VecDeque<(Instant, f32)>,
    }

    impl AudioIo for LogAudio {
        fn sample_rate(&self) -> u32 {
            self.inner.sample_rate()
        }
        fn read(&mut self, out: &mut Vec<f32>, timeout: Duration) -> io::Result<()> {
            let Some(delay) = self.log.lock().unwrap().input_delay else {
                return self.inner.read(out, timeout);
            };
            let mut fresh = Vec::new();
            self.inner.read(&mut fresh, timeout)?;
            let now = Instant::now();
            self.delayed
                .extend(fresh.into_iter().map(|v| (now + delay, v)));
            while self.delayed.front().is_some_and(|(t, _)| *t <= now) {
                out.extend(self.delayed.pop_front().map(|(_, v)| v));
            }
            Ok(())
        }
        fn input_latency(&self) -> Option<Duration> {
            self.log.lock().unwrap().input_delay
        }
        fn write(&mut self, samples: &[f32]) -> io::Result<()> {
            let mut log = self.log.lock().unwrap();
            if log.fail_write {
                return Err(io::Error::other("Gerät entfernt"));
            }
            self.inner.write(samples)?;
            let now = Instant::now();
            log.writes.push((now, samples.len()));
            log.playout_end = Some(now + self.inner.pending_output());
            Ok(())
        }
        fn pending_output(&self) -> Duration {
            self.inner.pending_output()
        }
    }

    struct Station {
        /// Erstes Modem (Grundport).
        h: PortHandle,
        /// Weitere Modems des Kanals.
        more: Vec<PortHandle>,
        thread: std::thread::JoinHandle<()>,
        ptt: PttLog,
        audio: Arc<Mutex<AudioLog>>,
    }

    fn station_with(
        c: SoundcardConfig,
        sim: SimAudio,
        timing: SoundcardTiming,
        ptt_fails: bool,
    ) -> Station {
        let ptt: PttLog = Arc::default();
        let audio: Arc<Mutex<AudioLog>> = Arc::default();
        let (p, a) = (ptt.clone(), audio.clone());
        let audio_opener: AudioOpener = Box::new(move || {
            a.lock().unwrap().opened += 1;
            Ok(Box::new(LogAudio {
                inner: sim.clone(),
                log: a.clone(),
                delayed: VecDeque::new(),
            }) as Box<dyn AudioIo>)
        });
        let ptt_opener: PttOpener = Box::new(move || {
            if ptt_fails {
                return Err(io::Error::new(io::ErrorKind::ResourceBusy, "belegt"));
            }
            Ok(Box::new(TestPtt(p.clone())) as Box<dyn Ptt>)
        });
        let (hs, t) = spawn_thread(c, timing, audio_opener, ptt_opener);
        let mut hs = hs.into_iter();
        Station {
            h: hs.next().expect("kein Modem"),
            more: hs.collect(),
            thread: t.expect("Thread nicht gestartet"),
            ptt,
            audio,
        }
    }

    fn station(c: SoundcardConfig, sim: SimAudio) -> Station {
        station_with(c, sim, fast(), false)
    }

    /// Wartet auf ein Ereignis, für das `pred` gilt; alle Ereignisse bis
    /// dahin (inkl.) landen mit Zeitpunkt in `seen`.
    async fn wait_for(
        s: &mut Station,
        seen: &mut Vec<(Instant, PortEvent)>,
        within: Duration,
        pred: impl Fn(&PortEvent) -> bool,
    ) -> Instant {
        wait_on(&mut s.h, seen, within, pred).await
    }

    /// Wie [`wait_for`], für ein bestimmtes Handle.
    async fn wait_on(
        h: &mut PortHandle,
        seen: &mut Vec<(Instant, PortEvent)>,
        within: Duration,
        pred: impl Fn(&PortEvent) -> bool,
    ) -> Instant {
        let deadline = Instant::now() + within;
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            let ev = timeout(left, h.rx.recv())
                .await
                .unwrap_or_else(|_| panic!("Ereignis bleibt aus; bisher: {seen:?}"))
                .expect("Kanal geschlossen");
            // Die Messwerte prüft nur `first_frame_carries_txdelay`.
            let ev = match ev {
                PortEvent::FrameMeasured { raw, .. } => PortEvent::Frame(raw),
                e => e,
            };
            let now = Instant::now();
            let hit = pred(&ev);
            seen.push((now, ev));
            if hit {
                return now;
            }
        }
    }

    /// Sammelt Ereignisse für `dur`.
    async fn collect(s: &mut Station, seen: &mut Vec<(Instant, PortEvent)>, dur: Duration) {
        let deadline = Instant::now() + dur;
        while let Ok(Some(ev)) = timeout(
            deadline.saturating_duration_since(Instant::now()),
            s.h.rx.recv(),
        )
        .await
        {
            let ev = match ev {
                PortEvent::FrameMeasured { raw, .. } => PortEvent::Frame(raw),
                e => e,
            };
            seen.push((Instant::now(), ev));
        }
    }

    async fn up(s: &mut Station) {
        wait_for(s, &mut Vec::new(), Duration::from_secs(2), |e| {
            *e == PortEvent::Up
        })
        .await;
    }

    fn frame(n: usize, seed: u8) -> Vec<u8> {
        (0..n).map(|i| (i as u8).wrapping_mul(29) ^ seed).collect()
    }

    fn is_frame(e: &PortEvent) -> bool {
        matches!(e, PortEvent::Frame(_))
    }

    fn ptt_log(s: &Station) -> Vec<(Instant, bool)> {
        s.ptt.lock().unwrap().clone()
    }

    /// Mit FX.25 gesendet: Der Frame kommt einmal an und wird gezählt; ohne
    /// FX.25 gesendete zählen nicht. Die Antwort beginnt erst eine Pause nach
    /// dem Ende des Blocks, sonst verpasst sie die umschaltende Gegenstelle.
    #[tokio::test]
    async fn fx25_frame_is_received_once_and_counted() {
        let (a, b) = sim_air(RATE);
        let mut ca = cfg(1);
        ca.modems[0].fx25 = 32;
        let (mut a, mut b) = (station(ca, a), station(cfg(2), b));
        up(&mut a).await;
        up(&mut b).await;
        let f = frame(60, 0x15);
        a.h.tx.send(f.clone()).await.unwrap();
        let (mut got, mut counted) = (0, None);
        let deadline = Instant::now() + Duration::from_secs(3);
        while counted.is_none() {
            let left = deadline.saturating_duration_since(Instant::now());
            match timeout(left, b.h.rx.recv()).await.expect("keine Zählung") {
                Some(PortEvent::FrameMeasured { raw, .. }) => {
                    assert_eq!(raw, f);
                    got += 1;
                }
                Some(PortEvent::Fx25 { frames, rescued }) => counted = Some((frames, rescued)),
                Some(PortEvent::BadFrames(n)) => panic!("{n} gestörte Frames gezählt"),
                Some(_) => {}
                None => panic!("Kanal geschlossen"),
            }
        }
        assert_eq!((got, counted), (1, Some((1, 0))));
        // Gegenrichtung ohne FX.25: kein Zähler.
        b.h.tx.send(f.clone()).await.unwrap();
        // (B sendet erst nach `ACK_SETTLE`; nach dem Frame noch zwei Meldungen abwarten.)
        let mut end = Instant::now() + Duration::from_secs(5);
        let mut back = 0;
        while let Ok(ev) =
            timeout(end.saturating_duration_since(Instant::now()), a.h.rx.recv()).await
        {
            match ev.expect("Kanal geschlossen") {
                PortEvent::FrameMeasured { .. } => {
                    back += 1;
                    end = Instant::now() + 2 * LEVEL_INTERVAL;
                }
                PortEvent::Fx25 { .. } => panic!("ohne FX.25 gesendet"),
                _ => {}
            }
        }
        assert_eq!(back, 1);
        let a_off = ptt_log(&a).last().expect("A hat nicht gesendet").0;
        let b_on = ptt_log(&b)
            .iter()
            .find(|e| e.1)
            .expect("B hat nicht gesendet")
            .0;
        let gap = b_on.saturating_duration_since(a_off);
        assert!(
            gap >= ACK_SETTLE - Duration::from_millis(150),
            "nur {gap:?} Pause"
        );
    }

    /// Die Sendezeit rechnet mit dem ganzen FX.25-Block.
    #[test]
    fn air_time_includes_fx25() {
        let ms =
            |len, fx25| frame_air_time(ModemParams::AFSK1200, &vec![0x55; len], fx25).as_millis();
        // RR: 15 Byte + FCS + Flag gegen Kennung 8, Daten 32, Prüfbyte 16, Flag 1
        assert_eq!(ms(15, 0), 120);
        assert_eq!(ms(15, 16), 380);
        // Passt in keinen Block: wie ohne FX.25
        assert_eq!(ms(272, 16), ms(272, 0));
    }

    #[tokio::test]
    async fn first_frame_carries_txdelay() {
        let (a, b) = sim_air(RATE);
        let mut ca = cfg(1);
        ca.modems[0].txdelay_ms = 300;
        let (mut a, mut b) = (station(ca, a), station(cfg(2), b));
        up(&mut a).await;
        up(&mut b).await;
        let f = frame(60, 0x15);
        // Zwei Rahmen in einem Durchgang: nur der erste trägt eine TXDelay.
        a.h.tx.send(f.clone()).await.unwrap();
        a.h.tx.send(f.clone()).await.unwrap();
        let deadline = Instant::now() + Duration::from_secs(4);
        let mut first = true;
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            match timeout(left, b.h.rx.recv()).await.expect("kein Rahmen") {
                Some(PortEvent::FrameMeasured {
                    raw,
                    quality,
                    level_dbfs,
                    txdelay_ms,
                }) => {
                    assert_eq!(raw, f);
                    assert!(quality >= 80, "Q {quality}");
                    assert!((-60.0..=0.0).contains(&level_dbfs), "{level_dbfs} dBFS");
                    if !first {
                        assert_eq!(txdelay_ms, None);
                        break;
                    }
                    first = false;
                    let ms = txdelay_ms.expect("TXDelay fehlt");
                    assert!((260..=325).contains(&ms), "{ms} ms");
                }
                Some(PortEvent::Frame(_)) => panic!("Rahmen ohne Messwerte"),
                Some(_) => {}
                None => panic!("Kanal geschlossen"),
            }
        }
    }

    #[tokio::test]
    async fn frame_crosses_sim_air() {
        let (a, b) = sim_air(RATE);
        let (mut a, mut b) = (station(cfg(1), a), station(cfg(2), b));
        up(&mut a).await;
        up(&mut b).await;
        let f = frame(60, 0x11);
        a.h.tx.send(f.clone()).await.unwrap();
        let mut seen = Vec::new();
        wait_for(&mut b, &mut seen, Duration::from_secs(3), is_frame).await;
        assert_eq!(seen.last().unwrap().1, PortEvent::Frame(f));
    }

    #[tokio::test]
    async fn ptt_wraps_audio() {
        let (a, _b) = sim_air(RATE);
        let mut a = station(cfg(1), a);
        up(&mut a).await;
        a.h.tx.send(frame(60, 1)).await.unwrap();
        wait_for(&mut a, &mut Vec::new(), Duration::from_secs(3), |e| {
            *e == PortEvent::Transmit(false)
        })
        .await;
        let log = ptt_log(&a);
        // Beim Öffnen aus, dann genau ein Durchgang.
        assert_eq!(
            log.iter().map(|(_, on)| *on).collect::<Vec<_>>(),
            [false, true, false],
            "{log:?}"
        );
        let (on_at, off_at) = (log[1].0, log[2].0);
        let audio = a.audio.lock().unwrap();
        let first_write = audio.writes.first().expect("nichts geschrieben").0;
        assert!(on_at <= first_write, "PTT erst nach dem ersten Tonwert an");
        let end = audio.playout_end.unwrap();
        assert!(off_at >= end, "PTT aus, bevor alles ausgegeben war");
        assert!(off_at - end < Duration::from_millis(100));
    }

    #[tokio::test]
    async fn transmit_events_in_order() {
        let (a, _b) = sim_air(RATE);
        let mut a = station(cfg(1), a);
        up(&mut a).await;
        let mut seen = Vec::new();
        for i in 0..2 {
            a.h.tx.send(frame(30, i)).await.unwrap();
            wait_for(&mut a, &mut seen, Duration::from_secs(3), |e| {
                *e == PortEvent::Transmit(false)
            })
            .await;
        }
        let tx: Vec<bool> = seen
            .iter()
            .filter_map(|(_, e)| match e {
                PortEvent::Transmit(on) => Some(*on),
                _ => None,
            })
            .collect();
        assert_eq!(tx, [true, false, true, false]);
    }

    #[tokio::test]
    async fn own_audio_not_decoded() {
        let (a, b) = sim_air_loopback(RATE);
        let (mut a, mut b) = (station(cfg(1), a), station(cfg(2), b));
        up(&mut a).await;
        up(&mut b).await;
        let f = frame(60, 7);
        a.h.tx.send(f.clone()).await.unwrap();
        let mut seen = Vec::new();
        wait_for(&mut a, &mut seen, Duration::from_secs(3), |e| {
            *e == PortEvent::Transmit(false)
        })
        .await;
        collect(&mut a, &mut seen, Duration::from_millis(400)).await;
        assert!(!seen.iter().any(|(_, e)| is_frame(e)), "{seen:?}");
        // Gegenprobe: das Signal war dekodierbar.
        let mut seen_b = Vec::new();
        wait_for(&mut b, &mut seen_b, Duration::from_secs(1), is_frame).await;
        assert_eq!(seen_b.last().unwrap().1, PortEvent::Frame(f));
    }

    /// Tongerät, das die Ausgabe wie ein Treiber mit großen Perioden in
    /// Blöcken von `block` abholt (Fehlendes wird als Stille abgeholt: eine
    /// Lücke, wenn danach noch Werte kommen). Getrieben von den Aufrufen des Port-Threads (≤ 10 ms);
    /// jeder Block wird [`BLOCK_EARLY`] vor dem Ende des vorigen abgeholt,
    /// damit die Wiedergabe trotz dieser Unschärfe lückenlos bleibt.
    struct BlockAudio {
        inner: SimAudio,
        block: Duration,
        next_pull: Instant,
        queue: VecDeque<f32>,
        /// Zeitpunkt des letzten Abholens mit echten Werten.
        last_pull: Arc<Mutex<Option<Instant>>>,
        /// Lücken: Block zu kurz, danach kamen doch noch Werte.
        gaps: Arc<Mutex<usize>>,
        started: bool,
        starved: bool,
        /// Zeitpunkt, zu dem der zuletzt abgeholte echte Wert gespielt ist.
        data_end: Option<Instant>,
    }

    impl BlockAudio {
        fn pull(&mut self) {
            let now = Instant::now();
            let n = (self.block.as_secs_f64() * f64::from(self.inner.sample_rate())) as usize;
            while now + BLOCK_EARLY >= self.next_pull {
                self.next_pull += self.block;
                let have = self.queue.len().min(n);
                if have == 0 {
                    // Leerlauf: Stille abholen (die Wiedergabe läuft lückenlos
                    // weiter); eine Aussendung ist vorbei.
                    self.inner.write(&vec![0.0; n]).unwrap();
                    self.started = false;
                    self.starved = false;
                }
                if have > 0 {
                    if self.starved {
                        // Nach einem zu kurzen Block kamen noch Werte: Lücke.
                        *self.gaps.lock().unwrap() += 1;
                    }
                    self.started = true;
                    let mut chunk: Vec<f32> = self.queue.drain(..have).collect();
                    let real = self.inner.pending_output()
                        + Duration::from_secs_f64(
                            have as f64 / f64::from(self.inner.sample_rate()),
                        );
                    chunk.resize(n, 0.0);
                    self.inner.write(&chunk).unwrap();
                    self.data_end = Some(now + real);
                    *self.last_pull.lock().unwrap() = Some(now);
                }
                if have < n && self.started {
                    self.starved = true;
                }
            }
        }
    }

    impl AudioIo for BlockAudio {
        fn sample_rate(&self) -> u32 {
            self.inner.sample_rate()
        }
        fn read(&mut self, out: &mut Vec<f32>, timeout: Duration) -> io::Result<()> {
            self.pull();
            self.inner.read(out, timeout)?;
            self.pull();
            Ok(())
        }
        fn write(&mut self, samples: &[f32]) -> io::Result<()> {
            self.pull();
            self.queue.extend(samples);
            Ok(())
        }
        fn pending_output(&self) -> Duration {
            // Abgeholte Stille zählt nicht, nur bis zum Ende echter Werte.
            let q = self.queue.len() as f64 / f64::from(self.inner.sample_rate());
            let tail = self.data_end.map_or(Duration::ZERO, |t| {
                t.saturating_duration_since(Instant::now())
            });
            Duration::from_secs_f64(q) + tail
        }
        fn min_write_lead(&self) -> Duration {
            self.block + BLOCK_EARLY + Duration::from_millis(20)
        }
    }

    const BLOCK_EARLY: Duration = Duration::from_millis(30);

    #[tokio::test]
    async fn large_device_blocks_leave_no_gaps() {
        let (a, b) = sim_air(RATE);
        let block = Duration::from_millis(250);
        let last_pull: Arc<Mutex<Option<Instant>>> = Arc::default();
        let gaps: Arc<Mutex<usize>> = Arc::default();
        let (lp, g) = (last_pull.clone(), gaps.clone());
        let audio_opener: AudioOpener = Box::new(move || {
            Ok(Box::new(BlockAudio {
                inner: a.clone(),
                block,
                next_pull: Instant::now(),
                queue: VecDeque::new(),
                last_pull: lp.clone(),
                gaps: g.clone(),
                started: false,
                starved: false,
                data_end: None,
            }) as Box<dyn AudioIo>)
        });
        let ptt: PttLog = Arc::default();
        let p = ptt.clone();
        let ptt_opener: PttOpener =
            Box::new(move || Ok(Box::new(TestPtt(p.clone())) as Box<dyn Ptt>));
        let (hs, t) = spawn_thread(cfg(1), fast(), audio_opener, ptt_opener);
        let mut a = Station {
            h: hs.into_iter().next().unwrap(),
            more: Vec::new(),
            thread: t.unwrap(),
            ptt,
            audio: Arc::default(),
        };
        let mut b = station(cfg(2), b);
        up(&mut a).await;
        up(&mut b).await;
        // Mehrere Durchgänge mit verschiedenem Abstand zum Abholraster des
        // Geräts: Auch wenn der erste Block gleich nach PTT an abgeholt
        // wird, muss genug bereitliegen.
        for i in 0..5u8 {
            tokio::time::sleep(Duration::from_millis(u64::from(i) * 55)).await;
            let f = frame(60, 0x61 + i);
            a.h.tx.send(f.clone()).await.unwrap();
            let mut seen_b = Vec::new();
            wait_for(&mut b, &mut seen_b, Duration::from_secs(4), is_frame).await;
            assert_eq!(
                seen_b.last().unwrap().1,
                PortEvent::Frame(f),
                "Durchgang {i}"
            );
            wait_for(&mut a, &mut Vec::new(), Duration::from_secs(2), |e| {
                *e == PortEvent::Transmit(false)
            })
            .await;
            assert_eq!(*gaps.lock().unwrap(), 0, "Lücken in Durchgang {i}");
            let log = ptt_log(&a);
            let off = log.last().unwrap();
            assert!(!off.1);
            let pulled = last_pull.lock().unwrap().expect("nie abgeholt");
            assert!(off.0 >= pulled, "PTT aus, bevor alles abgeholt war");
        }
    }

    #[test]
    fn rx_discard_uses_device_latency_if_longer() {
        let fallback = Duration::from_millis(100);
        assert_eq!(rx_discard_window(None, fallback), fallback);
        assert_eq!(
            rx_discard_window(Some(Duration::from_millis(20)), fallback),
            fallback
        );
        assert_eq!(
            rx_discard_window(Some(Duration::from_millis(300)), fallback),
            Duration::from_millis(300)
        );
    }

    #[tokio::test]
    async fn delayed_own_audio_after_ptt_off_ignored() {
        // Das Gerät liefert den Eingang 400 ms verzögert: Der ganze eigene
        // Rahmen (gut 250 ms) kommt erst nach PTT aus an.
        let (a, b) = sim_air_loopback(RATE);
        let timing = SoundcardTiming {
            level_interval: Duration::from_millis(20),
            ..fast()
        };
        let mut a = station_with(cfg(1), a, timing, false);
        let mut b = station(cfg(2), b);
        a.audio.lock().unwrap().input_delay = Some(Duration::from_millis(400));
        up(&mut a).await;
        up(&mut b).await;
        let f = frame(20, 0x51);
        a.h.tx.send(f.clone()).await.unwrap();
        let mut seen = Vec::new();
        wait_for(&mut a, &mut seen, Duration::from_secs(3), |e| {
            *e == PortEvent::Transmit(false)
        })
        .await;
        let off = seen.len();
        collect(&mut a, &mut seen, Duration::from_millis(800)).await;
        let after = &seen[off..];
        assert!(!after.iter().any(|(_, e)| is_frame(e)), "{after:?}");
        assert!(
            !after
                .iter()
                .any(|(_, e)| matches!(e, PortEvent::Audio { dcd: true, .. })),
            "DCD durch eigenes Signal: {after:?}"
        );
        // Gegenprobe: B hat gehört, und A hört danach wieder.
        wait_for(&mut b, &mut Vec::new(), Duration::from_secs(1), |e| {
            *e == PortEvent::Frame(f.clone())
        })
        .await;
        let fb = frame(20, 0x52);
        b.h.tx.send(fb.clone()).await.unwrap();
        wait_for(&mut a, &mut seen, Duration::from_secs(3), |e| {
            *e == PortEvent::Frame(fb.clone())
        })
        .await;
    }

    #[tokio::test]
    async fn close_during_tx_releases_ptt() {
        let (a, _b) = sim_air(RATE);
        let mut c = cfg(1);
        c.modems[0].txdelay_ms = 1500;
        let Station {
            h,
            thread,
            ptt,
            audio: _audio,
            ..
        } = station(c, a);
        let PortHandle { tx, mut rx, .. } = h;
        let mut s_rx = Vec::new();
        tx.send(frame(30, 2)).await.unwrap();
        let deadline = Instant::now() + Duration::from_secs(3);
        loop {
            let ev = timeout(deadline - Instant::now(), rx.recv())
                .await
                .expect("kein Transmit(true)")
                .unwrap();
            let hit = ev == PortEvent::Transmit(true);
            s_rx.push(ev);
            if hit {
                break;
            }
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
        let closed_at = Instant::now();
        drop(tx);
        // Der laufende Durchgang (gut 1,5 s) wird noch zu Ende gesendet.
        while !thread.is_finished() {
            assert!(
                closed_at.elapsed() < Duration::from_millis(2500),
                "Thread endet nicht"
            );
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        assert!(thread.join().is_ok());
        let log = ptt.lock().unwrap().clone();
        let (at, on) = *log.last().unwrap();
        assert!(!on, "letzte PTT-Aktion ist nicht „aus“: {log:?}");
        assert!(at >= closed_at);
        assert!(log.iter().any(|(_, on)| *on), "nie gesendet: {log:?}");
    }

    #[tokio::test]
    async fn max_tx_cuts_transmission() {
        let (a, _b) = sim_air(RATE);
        let mut c = cfg(1);
        c.modems[0].txdelay_ms = 1000;
        let timing = SoundcardTiming {
            max_tx: Duration::from_millis(200),
            ..fast()
        };
        let mut a = station_with(c, a, timing, false);
        up(&mut a).await;
        a.h.tx.send(frame(30, 3)).await.unwrap();
        let mut seen = Vec::new();
        wait_for(&mut a, &mut seen, Duration::from_secs(3), |e| {
            matches!(e, PortEvent::Error(_))
        })
        .await;
        match &seen.last().unwrap().1 {
            PortEvent::Error(PortError::Device(t)) => {
                assert!(t.starts_with("Sendezeit überschritten"), "{t}")
            }
            other => panic!("{other:?}"),
        }
        let log = ptt_log(&a);
        let on = log.iter().find(|(_, on)| *on).expect("nie an").0;
        let (off, last) = *log.last().unwrap();
        assert!(!last);
        assert!(off - on <= Duration::from_millis(250), "{:?}", off - on);
        // Port bleibt offen.
        collect(&mut a, &mut seen, Duration::from_millis(300)).await;
        assert!(!seen
            .iter()
            .any(|(_, e)| matches!(e, PortEvent::Down { .. })));
        assert!(!a.thread.is_finished());
    }

    #[tokio::test]
    async fn device_lost_during_tx_goes_down_and_retries() {
        let (a, b) = sim_air(RATE);
        let (mut a, mut b) = (station(cfg(1), a), station(cfg(2), b));
        up(&mut a).await;
        up(&mut b).await;
        a.audio.lock().unwrap().fail_write = true;
        a.h.tx.send(frame(30, 4)).await.unwrap();
        let mut seen = Vec::new();
        wait_for(&mut a, &mut seen, Duration::from_secs(3), |e| {
            matches!(e, PortEvent::Down { .. })
        })
        .await;
        let log = ptt_log(&a);
        assert!(log.iter().any(|(_, on)| *on), "{log:?}");
        assert!(!log.last().unwrap().1, "PTT nach Gerätefehler an: {log:?}");
        // Gerät wieder da: Port öffnet neu und sendet wieder.
        a.audio.lock().unwrap().fail_write = false;
        wait_for(&mut a, &mut seen, Duration::from_secs(2), |e| {
            *e == PortEvent::Up
        })
        .await;
        assert!(a.audio.lock().unwrap().opened >= 2);
        let f = frame(40, 5);
        a.h.tx.send(f.clone()).await.unwrap();
        let mut seen_b = Vec::new();
        wait_for(&mut b, &mut seen_b, Duration::from_secs(3), is_frame).await;
        assert_eq!(seen_b.last().unwrap().1, PortEvent::Frame(f));
        wait_for(&mut a, &mut seen, Duration::from_secs(1), |e| {
            *e == PortEvent::Transmit(false)
        })
        .await;
        assert!(!ptt_log(&a).last().unwrap().1);
    }

    #[tokio::test]
    async fn ptt_open_failure_keeps_port_down() {
        let (a, _b) = sim_air(RATE);
        let mut a = station_with(cfg(1), a, fast(), true);
        let mut seen = Vec::new();
        a.h.tx.send(frame(30, 6)).await.unwrap();
        collect(&mut a, &mut seen, Duration::from_millis(400)).await;
        assert!(
            seen.iter().any(|(_, e)| matches!(e, PortEvent::Error(_))),
            "{seen:?}"
        );
        assert!(!seen.iter().any(|(_, e)| *e == PortEvent::Up), "{seen:?}");
        // Das Tongerät wird zuerst geöffnet (und wieder freigegeben), aber
        // ohne PTT nie beschrieben.
        let audio = a.audio.lock().unwrap();
        assert!(audio.opened >= 1);
        assert!(audio.writes.is_empty(), "ohne PTT gesendet");
    }

    /// Fehlt das Tongerät, wird die PTT gar nicht erst geöffnet: Öffnen
    /// einer seriellen Schnittstelle kann RTS/DTR kurz setzen, und der Port
    /// versucht es alle 2 s erneut.
    #[tokio::test]
    async fn audio_open_failure_does_not_open_ptt() {
        let ptt_opened: Arc<Mutex<usize>> = Arc::default();
        let po = ptt_opened.clone();
        let audio_opener: AudioOpener =
            Box::new(|| Err(io::Error::new(io::ErrorKind::NotFound, "kein Gerät")));
        let ptt_opener: PttOpener = Box::new(move || {
            *po.lock().unwrap() += 1;
            Ok(Box::new(TestPtt(PttLog::default())) as Box<dyn Ptt>)
        });
        let (hs, _t) = spawn_thread(cfg(1), fast(), audio_opener, ptt_opener);
        let mut h = hs.into_iter().next().unwrap();
        let mut seen = Vec::new();
        let deadline = Instant::now() + Duration::from_millis(350);
        while let Ok(Some(ev)) = timeout(
            deadline.saturating_duration_since(Instant::now()),
            h.rx.recv(),
        )
        .await
        {
            seen.push(ev);
        }
        assert!(
            seen.iter().any(|e| matches!(e, PortEvent::Error(_))),
            "{seen:?}"
        );
        assert!(!seen.contains(&PortEvent::Up), "{seen:?}");
        assert_eq!(
            *ptt_opened.lock().unwrap(),
            0,
            "PTT trotz fehlendem Tongerät geöffnet"
        );
    }

    #[tokio::test]
    async fn audio_events_report_level() {
        let (a, mut b) = sim_air(RATE);
        let mut a = station(cfg(1), a);
        up(&mut a).await;
        let sine: Vec<f32> = (0..RATE)
            .map(|i| 0.5 * (2.0 * std::f32::consts::PI * 1000.0 * i as f32 / RATE as f32).sin())
            .collect();
        b.write(&sine).unwrap();
        tokio::time::sleep(Duration::from_millis(250)).await;
        // Ältere Meldungen (Stille vor dem Ton) verwerfen.
        while a.h.rx.try_recv().is_ok() {}
        let mut seen = Vec::new();
        collect(&mut a, &mut seen, Duration::from_millis(500)).await;
        let levels: Vec<f32> = seen
            .iter()
            .filter_map(|(_, e)| match e {
                PortEvent::Audio { level_dbfs, .. } => Some(*level_dbfs),
                _ => None,
            })
            .collect();
        assert!(levels.len() >= 2, "{seen:?}");
        for l in levels {
            assert!((-6.5..=-5.5).contains(&l), "{l}");
        }
    }

    #[tokio::test]
    async fn busy_channel_defers_tx() {
        let (a, b) = sim_air(RATE);
        let mut cb = cfg(2);
        cb.modems[0].txdelay_ms = 800;
        // A mit üblichem TXDELAY: B braucht nach dem eigenen Durchgang
        // (PTT-Nachlauf, Eingang verworfen) etwas Vorlauf, um A zu hören.
        let mut ca = cfg(1);
        ca.modems[0].txdelay_ms = 300;
        let (mut a, mut b) = (station(ca, a), station(cb, b));
        up(&mut a).await;
        up(&mut b).await;
        let fb = frame(30, 8);
        b.h.tx.send(fb.clone()).await.unwrap();
        wait_for(&mut b, &mut Vec::new(), Duration::from_secs(2), |e| {
            *e == PortEvent::Transmit(true)
        })
        .await;
        tokio::time::sleep(Duration::from_millis(150)).await;
        let fa = frame(30, 9);
        a.h.tx.send(fa.clone()).await.unwrap();
        let mut seen_a = Vec::new();
        wait_for(&mut a, &mut seen_a, Duration::from_secs(4), |e| {
            *e == PortEvent::Transmit(false)
        })
        .await;
        // A hat B's Rahmen gehört und erst danach gesendet.
        assert!(seen_a
            .iter()
            .any(|(_, e)| *e == PortEvent::Frame(fb.clone())));
        let a_on = ptt_log(&a).iter().find(|(_, on)| *on).unwrap().0;
        let b_end = b.audio.lock().unwrap().playout_end.unwrap();
        assert!(a_on >= b_end, "A sendet {:?} vor Ende von B", b_end - a_on);
        let mut seen_b = Vec::new();
        wait_for(&mut b, &mut seen_b, Duration::from_secs(2), |e| {
            *e == PortEvent::Frame(fa.clone())
        })
        .await;
    }

    /// Rückmeldung RR an OE2XZR-8 (ohne P/F).
    fn rr(nr: u8) -> Vec<u8> {
        use hamterm_ax25::{Address, Callsign, Control, Frame};
        Frame {
            addr: Address {
                dest: Callsign::parse("OE2XZR-8").unwrap(),
                src: Callsign::parse("OE2WAO").unwrap(),
                digis: vec![],
                command: false,
            },
            control: Control::RR { nr, pf: false },
            pid: None,
            info: vec![],
        }
        .encode()
    }

    #[tokio::test]
    async fn acks_merged_while_channel_busy() {
        let (a, b) = sim_air(RATE);
        let mut cb = cfg(2);
        cb.modems[0].txdelay_ms = 800;
        let mut ca = cfg(1);
        ca.modems[0].txdelay_ms = 300;
        let (mut a, mut b) = (station(ca, a), station(cb, b));
        up(&mut a).await;
        up(&mut b).await;
        b.h.tx.send(frame(30, 8)).await.unwrap();
        wait_for(&mut b, &mut Vec::new(), Duration::from_secs(2), |e| {
            *e == PortEvent::Transmit(true)
        })
        .await;
        // Während B sendet, gibt A drei Rückmeldungen ab.
        tokio::time::sleep(Duration::from_millis(150)).await;
        for nr in 1..=3 {
            a.h.tx.send(rr(nr)).await.unwrap();
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        // Wie der AX.25-Kern: Die Bestätigung des letzten Rahmens kommt erst
        // T2 nach seinem Empfang (die DCD ist dann schon abgefallen).
        let mut seen_a = Vec::new();
        wait_for(&mut a, &mut seen_a, Duration::from_secs(4), is_frame).await;
        tokio::time::sleep(Duration::from_millis(hamterm_ax25::T2_MS)).await;
        a.h.tx.send(rr(4)).await.unwrap();
        wait_for(&mut a, &mut seen_a, Duration::from_secs(4), |e| {
            *e == PortEvent::Transmit(false)
        })
        .await;
        let sent: Vec<&Vec<u8>> = seen_a
            .iter()
            .filter_map(|(_, e)| match e {
                PortEvent::Sent(f) => Some(f),
                _ => None,
            })
            .collect();
        assert_eq!(sent, [&rr(4)], "{seen_a:?}");
        let on = ptt_log(&a).iter().filter(|(_, on)| *on).count();
        assert_eq!(on, 1, "ein Durchgang");
        wait_for(&mut b, &mut Vec::new(), Duration::from_secs(2), |e| {
            *e == PortEvent::Frame(rr(4))
        })
        .await;
    }

    #[tokio::test]
    async fn close_drains_queued_frames() {
        let (a, b) = sim_air(RATE);
        let (a, mut b) = (station(cfg(1), a), station(cfg(2), b));
        up(&mut b).await;
        let Station { h, thread, ptt, .. } = a;
        let PortHandle { tx, rx: _rx, .. } = h;
        let (f1, f2) = (frame(40, 0x21), frame(50, 0x22));
        tx.send(f1.clone()).await.unwrap();
        tx.send(f2.clone()).await.unwrap();
        drop(tx);
        let mut seen = Vec::new();
        wait_for(&mut b, &mut seen, Duration::from_secs(3), is_frame).await;
        wait_for(&mut b, &mut seen, Duration::from_secs(3), is_frame).await;
        let got: Vec<&PortEvent> = seen
            .iter()
            .map(|(_, e)| e)
            .filter(|e| is_frame(e))
            .collect();
        assert_eq!(got, [&PortEvent::Frame(f1), &PortEvent::Frame(f2)]);
        let t0 = Instant::now();
        while !thread.is_finished() {
            assert!(t0.elapsed() < Duration::from_secs(1), "Thread endet nicht");
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        assert!(thread.join().is_ok());
        let log = ptt.lock().unwrap().clone();
        assert!(log.iter().any(|(_, on)| *on), "{log:?}");
        assert!(!log.last().unwrap().1, "PTT am Ende an: {log:?}");
    }

    #[tokio::test]
    async fn close_drain_gives_up_on_busy_channel() {
        let (a, b) = sim_air(RATE);
        let mut cb = cfg(2);
        cb.modems[0].txdelay_ms = 2000;
        let drain = Duration::from_millis(300);
        let timing = SoundcardTiming {
            tx_drain_max: drain,
            ..fast()
        };
        let mut a = station_with(cfg(1), a, timing, false);
        let mut b = station(cb, b);
        up(&mut a).await;
        up(&mut b).await;
        b.h.tx.send(frame(30, 0x31)).await.unwrap();
        wait_for(&mut b, &mut Vec::new(), Duration::from_secs(2), |e| {
            *e == PortEvent::Transmit(true)
        })
        .await;
        tokio::time::sleep(Duration::from_millis(150)).await;
        let Station { h, thread, ptt, .. } = a;
        let PortHandle { tx, mut rx, .. } = h;
        tx.send(frame(30, 0x32)).await.unwrap();
        let closed_at = Instant::now();
        drop(tx);
        while !thread.is_finished() {
            assert!(
                closed_at.elapsed() < drain + Duration::from_millis(200),
                "Thread endet nicht rechtzeitig"
            );
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        assert!(thread.join().is_ok());
        let log = ptt.lock().unwrap().clone();
        assert!(!log.iter().any(|(_, on)| *on), "PTT getastet: {log:?}");
        assert!(!log.last().unwrap().1);
        let mut dropped = false;
        while let Ok(e) = rx.try_recv() {
            dropped |= matches!(e, PortEvent::Dropped { .. });
        }
        assert!(dropped, "kein Hinweis auf verworfene Frames");
    }

    #[tokio::test]
    async fn close_cuts_running_tx_at_drain_deadline() {
        let (a, _b) = sim_air(RATE);
        let mut c = cfg(1);
        c.modems[0].txdelay_ms = 2000;
        let drain = Duration::from_millis(300);
        let timing = SoundcardTiming {
            max_tx: Duration::from_secs(5),
            tx_drain_max: drain,
            ..fast()
        };
        let mut a = station_with(c, a, timing, false);
        up(&mut a).await;
        a.h.tx.send(frame(30, 0x41)).await.unwrap();
        wait_for(&mut a, &mut Vec::new(), Duration::from_secs(2), |e| {
            *e == PortEvent::Transmit(true)
        })
        .await;
        tokio::time::sleep(Duration::from_millis(100)).await;
        let Station { h, thread, ptt, .. } = a;
        let PortHandle { tx, mut rx, .. } = h;
        let closed_at = Instant::now();
        drop(tx);
        while !thread.is_finished() {
            assert!(
                closed_at.elapsed() < drain + Duration::from_millis(300),
                "Thread endet nicht"
            );
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        assert!(thread.join().is_ok());
        let log = ptt.lock().unwrap().clone();
        let off = log
            .iter()
            .find(|(t, on)| !*on && *t >= closed_at)
            .expect("PTT nach dem Schließen nie aus")
            .0;
        assert!(
            off - closed_at <= drain + Duration::from_millis(100),
            "PTT erst nach {:?} aus",
            off - closed_at
        );
        assert!(!log.last().unwrap().1, "PTT am Ende an: {log:?}");
        let mut dropped = false;
        while let Ok(e) = rx.try_recv() {
            dropped |= matches!(e, PortEvent::Dropped { .. });
        }
        assert!(dropped, "kein Hinweis auf die abgebrochene Sendung");
    }

    // --- Mehrere Modems auf einem Kanal ---

    /// Ereignisse mit Zeitpunkt und Nummer des Handles.
    type Seen = Vec<(Instant, usize, PortEvent)>;

    /// Liest alle Handles reihum (alle 5 ms), bis `done` gilt.
    async fn poll_all(
        hs: &mut [&mut PortHandle],
        seen: &mut Seen,
        within: Duration,
        done: impl Fn(&Seen) -> bool,
    ) {
        let deadline = Instant::now() + within;
        loop {
            for (i, h) in hs.iter_mut().enumerate() {
                while let Ok(ev) = h.rx.try_recv() {
                    let ev = match ev {
                        PortEvent::FrameMeasured { raw, .. } => PortEvent::Frame(raw),
                        e => e,
                    };
                    seen.push((Instant::now(), i, ev));
                }
            }
            if done(seen) {
                return;
            }
            assert!(
                Instant::now() < deadline,
                "Ereignis bleibt aus; bisher: {seen:?}"
            );
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    }

    /// Anzahl der Ereignisse an Handle `idx`, für die `pred` gilt.
    fn n_at(seen: &Seen, idx: usize, pred: impl Fn(&PortEvent) -> bool) -> usize {
        seen.iter().filter(|(_, i, e)| *i == idx && pred(e)).count()
    }

    /// Empfangene Rahmen an Handle `idx`.
    fn frames_at(seen: &Seen, idx: usize) -> Vec<Vec<u8>> {
        seen.iter()
            .filter_map(|(_, i, e)| match e {
                PortEvent::Frame(f) if *i == idx => Some(f.clone()),
                _ => None,
            })
            .collect()
    }

    /// Als gesendet gemeldete Rahmen an Handle `idx`.
    fn sent_at(seen: &Seen, idx: usize) -> Vec<Vec<u8>> {
        seen.iter()
            .filter_map(|(_, i, e)| match e {
                PortEvent::Sent(f) if *i == idx => Some(f.clone()),
                _ => None,
            })
            .collect()
    }

    /// `Transmit`-Meldungen an Handle `idx`.
    fn transmits_at(seen: &Seen, idx: usize) -> Vec<bool> {
        seen.iter()
            .filter_map(|(_, i, e)| match e {
                PortEvent::Transmit(on) if *i == idx => Some(*on),
                _ => None,
            })
            .collect()
    }

    fn is_up(e: &PortEvent) -> bool {
        *e == PortEvent::Up
    }

    /// Wartet, bis beide Modems des Kanals `Up` gemeldet haben.
    async fn up_both(s: &mut Station, seen: &mut Seen) {
        poll_all(
            &mut [&mut s.h, &mut s.more[0]],
            seen,
            Duration::from_secs(2),
            |s| n_at(s, 0, is_up) >= 1 && n_at(s, 1, is_up) >= 1,
        )
        .await;
    }

    /// Kanalzugriff, TXDelay und Pegel im Betrieb ändern: gilt ab der
    /// nächsten Aussendung, das Gerät bleibt offen.
    #[tokio::test]
    async fn live_params_apply_without_reopen() {
        let (a, b) = sim_air(RATE);
        let mut ca = cfg(1);
        // Sendet damit so gut wie nie.
        ca.tnc.persist = 0;
        ca.tnc.slottime_ms = 2550;
        ca.modems[0].tx_level = 80;
        let (mut a, mut b) = (station(ca, a), station(cfg(2), b));
        up(&mut a).await;
        up(&mut b).await;
        let f = frame(60, 0x16);
        a.h.tx.send(f.clone()).await.unwrap();
        tokio::time::sleep(Duration::from_millis(100)).await;
        a.h.live.as_ref().unwrap().send_replace(LiveParams {
            tnc: Some(TncParams {
                txdelay_ms: 300,
                persist: 255,
                slottime_ms: 10,
                txtail_ms: 10,
                full_duplex: false,
            }),
            tx_level: 20,
        });
        a.h.tx.send(f.clone()).await.unwrap();
        let deadline = Instant::now() + Duration::from_secs(2);
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            if let Some(PortEvent::FrameMeasured {
                level_dbfs,
                txdelay_ms: Some(ms),
                ..
            }) = timeout(left, b.h.rx.recv()).await.expect("kein Rahmen")
            {
                assert!((260..=325).contains(&ms), "{ms} ms");
                // 20 % sind -14 dBFS (80 % wären -2).
                assert!((-17.0..=-11.0).contains(&level_dbfs), "{level_dbfs} dBFS");
                break;
            }
        }
        assert_eq!(a.audio.lock().unwrap().opened, 1);
    }

    #[tokio::test]
    async fn two_modems_receive_in_parallel() {
        let mut air = sim_air_shared(RATE, 3).into_iter();
        let (sa, sb, sc) = (
            air.next().unwrap(),
            air.next().unwrap(),
            air.next().unwrap(),
        );
        let mut a = station(cfg(1), sa);
        let mut b = station(cfg_modems(2, &[FSK9600]), sb);
        let mut c = station(cfg_modems(3, &[ModemParams::AFSK1200, FSK9600]), sc);
        up(&mut a).await;
        up(&mut b).await;
        let mut seen = Seen::new();
        up_both(&mut c, &mut seen).await;
        let fa = frame(60, 0x71);
        a.h.tx.send(fa.clone()).await.unwrap();
        poll_all(
            &mut [&mut c.h, &mut c.more[0]],
            &mut seen,
            Duration::from_secs(3),
            |s| frames_at(s, 0).contains(&fa),
        )
        .await;
        let fb = frame(60, 0x72);
        b.h.tx.send(fb.clone()).await.unwrap();
        poll_all(
            &mut [&mut c.h, &mut c.more[0]],
            &mut seen,
            Duration::from_secs(3),
            |s| frames_at(s, 1).contains(&fb),
        )
        .await;
        // Nachlauf: Am jeweils anderen Modem kommt nichts an.
        tokio::time::sleep(Duration::from_millis(300)).await;
        poll_all(
            &mut [&mut c.h, &mut c.more[0]],
            &mut seen,
            Duration::from_secs(1),
            |_| true,
        )
        .await;
        assert_eq!(frames_at(&seen, 0), [fa], "{seen:?}");
        assert_eq!(frames_at(&seen, 1), [fb], "{seen:?}");
    }

    #[tokio::test]
    async fn dcd_of_any_modem_holds_tx() {
        let (sb, sc) = sim_air(RATE);
        let mut cb = cfg_modems(1, &[FSK9600]);
        cb.modems[0].txdelay_ms = 800;
        let mut b = station(cb, sb);
        let mut c = station(cfg_modems(2, &[ModemParams::AFSK1200, FSK9600]), sc);
        up(&mut b).await;
        let mut seen = Seen::new();
        up_both(&mut c, &mut seen).await;
        let fb = frame(30, 0x81);
        b.h.tx.send(fb.clone()).await.unwrap();
        wait_for(&mut b, &mut Vec::new(), Duration::from_secs(2), |e| {
            *e == PortEvent::Transmit(true)
        })
        .await;
        tokio::time::sleep(Duration::from_millis(150)).await;
        // Das 1200-Modem von C hat etwas zu senden, während B mit 9600 sendet.
        c.h.tx.send(frame(30, 0x82)).await.unwrap();
        poll_all(
            &mut [&mut c.h, &mut c.more[0]],
            &mut seen,
            Duration::from_secs(4),
            |s| n_at(s, 0, |e| *e == PortEvent::Transmit(false)) == 1,
        )
        .await;
        // C hat B mit dem 9600-Modem gehört und erst danach gesendet.
        assert!(frames_at(&seen, 1).contains(&fb), "{seen:?}");
        let c_on = ptt_log(&c).iter().find(|(_, on)| *on).unwrap().0;
        let b_end = b.audio.lock().unwrap().playout_end.unwrap();
        assert!(c_on >= b_end, "C sendet {:?} vor Ende von B", b_end - c_on);
    }

    #[tokio::test]
    async fn one_modem_per_transmission_round_robin() {
        let (sc, sr) = sim_air(RATE);
        let mut cc = cfg_modems(1, &[ModemParams::AFSK1200, FSK9600]);
        cc.modems[0].txdelay_ms = 300;
        let mut c = station(cc, sc);
        // Empfänger mit denselben Modems: zeigt die Reihenfolge auf dem Kanal.
        let mut r = station(cfg_modems(3, &[ModemParams::AFSK1200, FSK9600]), sr);
        let mut seen = Seen::new();
        up_both(&mut c, &mut seen).await;
        up_both(&mut r, &mut Seen::new()).await;
        let (f0a, f0b, f1a) = (frame(30, 0x91), frame(30, 0x92), frame(30, 0x93));
        c.h.tx.send(f0a.clone()).await.unwrap();
        let Station {
            h: ch, more: cm, ..
        } = &mut c;
        let Station {
            h: rh, more: rm, ..
        } = &mut r;
        let (cm, rm) = (&mut cm[0], &mut rm[0]);
        poll_all(
            &mut [&mut *ch, &mut *cm, &mut *rh, &mut *rm],
            &mut seen,
            Duration::from_secs(2),
            |s| n_at(s, 0, |e| *e == PortEvent::Transmit(true)) == 1,
        )
        .await;
        // Während Modem 0 sendet, bekommen beide Modems Neues: Als Nächstes
        // ist Modem 1 dran, obwohl Modem 0 wieder etwas hat.
        cm.tx.send(f1a.clone()).await.unwrap();
        ch.tx.send(f0b.clone()).await.unwrap();
        poll_all(
            &mut [&mut *ch, &mut *cm, &mut *rh, &mut *rm],
            &mut seen,
            Duration::from_secs(5),
            |s| frames_at(s, 2).len() == 2 && frames_at(s, 3).len() == 1,
        )
        .await;
        // Reihenfolge auf dem Kanal (beim Empfänger).
        let heard: Vec<&Vec<u8>> = seen
            .iter()
            .filter_map(|(_, i, e)| match e {
                PortEvent::Frame(f) if *i >= 2 => Some(f),
                _ => None,
            })
            .collect();
        assert_eq!(heard, [&f0a, &f1a, &f0b], "{seen:?}");
        assert_eq!(frames_at(&seen, 2), [f0a.clone(), f0b.clone()]);
        assert_eq!(frames_at(&seen, 3), vec![f1a.clone()]);
        // Beim Sender: `Sent` und `Transmit` nur am jeweiligen Handle.
        poll_all(
            &mut [&mut *ch, &mut *cm],
            &mut seen,
            Duration::from_secs(2),
            |s| transmits_at(s, 0).len() == 4 && transmits_at(s, 1).len() == 2,
        )
        .await;
        assert_eq!(sent_at(&seen, 0), [f0a, f0b], "{seen:?}");
        assert_eq!(sent_at(&seen, 1), [f1a], "{seen:?}");
        assert_eq!(transmits_at(&seen, 0), [true, false, true, false]);
        assert_eq!(transmits_at(&seen, 1), [true, false]);
        let on = ptt_log(&c).iter().filter(|(_, on)| *on).count();
        assert_eq!(on, 3, "je Aussendung ein Modem");
    }

    #[tokio::test]
    async fn device_lost_downs_all_modems() {
        let (sc, _sb) = sim_air(RATE);
        let mut c = station(cfg_modems(1, &[ModemParams::AFSK1200, FSK9600]), sc);
        let mut seen = Seen::new();
        up_both(&mut c, &mut seen).await;
        c.audio.lock().unwrap().fail_write = true;
        // Fehler mitten im Senden des zweiten Modems.
        c.more[0].tx.send(frame(30, 0xA1)).await.unwrap();
        let is_down = |e: &PortEvent| matches!(e, PortEvent::Down { .. });
        poll_all(
            &mut [&mut c.h, &mut c.more[0]],
            &mut seen,
            Duration::from_secs(3),
            |s| n_at(s, 0, is_down) == 1 && n_at(s, 1, is_down) == 1,
        )
        .await;
        let log = ptt_log(&c);
        assert!(log.iter().any(|(_, on)| *on), "{log:?}");
        assert!(!log.last().unwrap().1, "PTT nach Gerätefehler an: {log:?}");
        // Gerät wieder da: beide Modems melden sich wieder.
        c.audio.lock().unwrap().fail_write = false;
        poll_all(
            &mut [&mut c.h, &mut c.more[0]],
            &mut seen,
            Duration::from_secs(2),
            |s| n_at(s, 0, is_up) == 2 && n_at(s, 1, is_up) == 2,
        )
        .await;
        assert!(c.audio.lock().unwrap().opened >= 2);
        assert!(!ptt_log(&c).last().unwrap().1);
    }

    #[tokio::test]
    async fn close_waits_for_all_senders() {
        let (sc, _sb) = sim_air(RATE);
        let Station {
            h,
            more,
            thread,
            ptt,
            ..
        } = station(cfg_modems(1, &[ModemParams::AFSK1200, FSK9600]), sc);
        let PortHandle {
            tx: tx0, rx: _rx0, ..
        } = h;
        let mut h1 = more.into_iter().next().unwrap();
        wait_on(&mut h1, &mut Vec::new(), Duration::from_secs(2), is_up).await;
        // Ein Handle geschlossen: Der Kanal läuft weiter, das andere Modem sendet.
        drop(tx0);
        tokio::time::sleep(Duration::from_millis(300)).await;
        assert!(!thread.is_finished(), "Thread endet nach dem ersten Handle");
        h1.tx.send(frame(30, 0xB1)).await.unwrap();
        wait_on(&mut h1, &mut Vec::new(), Duration::from_secs(3), |e| {
            *e == PortEvent::Transmit(false)
        })
        .await;
        assert!(!thread.is_finished());
        // Beide geschlossen: Der Thread endet.
        let PortHandle {
            tx: tx1, rx: _rx1, ..
        } = h1;
        let closed_at = Instant::now();
        drop(tx1);
        while !thread.is_finished() {
            assert!(
                closed_at.elapsed() < Duration::from_secs(1),
                "Thread endet nicht"
            );
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        assert!(thread.join().is_ok());
        let log = ptt.lock().unwrap().clone();
        assert!(!log.last().unwrap().1, "PTT am Ende an: {log:?}");
    }

    #[tokio::test]
    async fn close_skips_modem_that_no_longer_fits() {
        let (sc, sr) = sim_air(RATE);
        let mut cc = cfg_modems(1, &[ModemParams::AFSK1200, FSK9600]);
        // Modem 0 passt mit 3 s TXDelay nicht mehr in die Restzeit, Modem 1 schon.
        cc.modems[0].txdelay_ms = 3000;
        let drain = Duration::from_millis(1500);
        let timing = SoundcardTiming {
            tx_drain_max: drain,
            ..fast()
        };
        let c = station_with(cc, sc, timing, false);
        let mut r = station(cfg_modems(3, &[FSK9600]), sr);
        up(&mut r).await;
        let Station {
            h, more, thread, ..
        } = c;
        let PortHandle {
            tx: tx0,
            rx: mut rx0,
            ..
        } = h;
        let PortHandle {
            tx: tx1,
            rx: mut rx1,
            ..
        } = more.into_iter().next().unwrap();
        // Warten, bis der Kanal läuft (sonst werden die Frames ohne Gerät verworfen).
        let mut seen = Vec::new();
        let deadline = Instant::now() + Duration::from_secs(2);
        while !seen.contains(&PortEvent::Up) {
            assert!(Instant::now() < deadline, "kein Up");
            if let Ok(Some(e)) = timeout(Duration::from_millis(50), rx1.recv()).await {
                seen.push(e);
            }
        }
        // Erst einen Rahmen der Gegenstation empfangen: danach sendet der Port
        // ACK_SETTLE lang nicht. So übernimmt er f0 nicht vor dem Schließen
        // (sonst ginge f0 regulär hinaus – seltener Wettlauf).
        let fr = frame(20, 0xB1);
        r.h.tx.send(fr.clone()).await.unwrap();
        let deadline = Instant::now() + Duration::from_secs(3);
        // Erster Rahmen eines Durchgangs: mit gemessener TXDelay.
        let gehoert = |s: &[PortEvent]| {
            s.iter().any(|e| match e {
                PortEvent::Frame(x) | PortEvent::FrameMeasured { raw: x, .. } => *x == fr,
                _ => false,
            })
        };
        while !gehoert(&seen) {
            assert!(
                Instant::now() < deadline,
                "Rahmen der Gegenstation nicht gehört"
            );
            if let Ok(Some(e)) = timeout(Duration::from_millis(5), rx1.recv()).await {
                seen.push(e);
            }
        }
        let (f0, f1) = (frame(30, 0xC1), frame(30, 0xC2));
        tx0.send(f0).await.unwrap();
        tx1.send(f1.clone()).await.unwrap();
        drop(tx0);
        drop(tx1);
        let t0 = Instant::now();
        while !thread.is_finished() {
            assert!(
                t0.elapsed() < drain + Duration::from_secs(1),
                "Thread endet nicht"
            );
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        assert!(thread.join().is_ok());
        let mut ev0 = Vec::new();
        while let Ok(e) = rx0.try_recv() {
            ev0.push(e);
        }
        let mut ev1 = Vec::new();
        while let Ok(e) = rx1.try_recv() {
            ev1.push(e);
        }
        // Modem 0: verworfen, nichts gesendet.
        assert!(
            ev0.iter().any(|e| matches!(e, PortEvent::Dropped { .. })),
            "{ev0:?}"
        );
        assert!(
            !ev0.iter().any(|e| matches!(e, PortEvent::Sent(_))),
            "{ev0:?}"
        );
        // Modem 1: trotzdem gesendet und gehört.
        assert!(ev1.contains(&PortEvent::Sent(f1.clone())), "{ev1:?}");
        assert!(
            !ev1.iter().any(|e| matches!(e, PortEvent::Dropped { .. })),
            "{ev1:?}"
        );
        wait_for(&mut r, &mut Vec::new(), Duration::from_secs(2), |e| {
            *e == PortEvent::Frame(f1.clone())
        })
        .await;
    }

    #[tokio::test]
    async fn fsk_needs_four_samples_per_bit() {
        // 16 kHz: AFSK 1200 geht, FSK 9600 bräuchte 38,4 kHz.
        let (sc, _sb) = sim_air(16_000);
        let mut c = station(cfg_modems(1, &[ModemParams::AFSK1200, FSK9600]), sc);
        let mut seen = Seen::new();
        let is_err = |e: &PortEvent| matches!(e, PortEvent::Error(PortError::Modem(t)) if t.contains("Abtastrate"));
        poll_all(
            &mut [&mut c.h, &mut c.more[0]],
            &mut seen,
            Duration::from_secs(2),
            |s| n_at(s, 1, is_err) == 1 && n_at(s, 0, is_up) == 1,
        )
        .await;
        let text = seen
            .iter()
            .find_map(|(_, i, e)| match e {
                PortEvent::Error(PortError::Modem(t)) if *i == 1 => Some(t.clone()),
                _ => None,
            })
            .unwrap();
        assert!(
            text.contains("16000 Hz") && text.contains("FSK 9600 Bd"),
            "{text}"
        );
        assert_eq!(n_at(&seen, 0, is_err), 0, "{seen:?}");
        // Das taube FSK-Modem meldet sich nicht bereit.
        assert_eq!(n_at(&seen, 1, is_up), 0, "{seen:?}");
    }
}
