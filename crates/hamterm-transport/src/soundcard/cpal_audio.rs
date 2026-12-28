//! Echtes Tongerät über `cpal` (Windows: WASAPI, Linux: ALSA).
//!
//! Aufbau: `cpal` ruft Eingang und Ausgang in eigenen Ton-Threads zurück.
//! Zwischen diesen Rückrufen und dem Port-Thread liegt je Richtung ein
//! Ringpuffer ([`SampleRing`], ein Schreiber, ein Leser, ohne Sperren). In
//! den Rückrufen wird nichts zugewiesen und auf nichts gewartet.
//!
//! - Eingang: Rückruf wandelt nach mono f32 und legt in den Eingangspuffer;
//!   ist er voll (Port-Thread liest nicht), gehen die neuesten Werte verloren.
//!   `read` wartet in kurzen Schritten höchstens `timeout`.
//! - Ausgang: `write` legt in den Ausgangspuffer; ist er voll, wartet es
//!   höchstens [`WRITE_BLOCK_MAX`] und meldet dann einen Fehler (der Port
//!   schreibt nur wenig voraus, voll heißt: das Gerät nimmt nichts mehr ab).
//!   Der Rückruf gibt bei leerem Puffer Stille aus, nie alte Werte.
//! - `pending_output` = Restzeit bis zum Hörbarwerden des zuletzt an das
//!   Gerät übergebenen Werts (bzw. die Ausgabelatenz, falls größer) plus
//!   Werte im Puffer / Rate; erreicht also nach dem Abspielen null. Der
//!   Rückruf trägt die Restzeit ein, *bevor* er Werte entnimmt: Wer einen
//!   leeren Puffer sieht, sieht auch die neue Restzeit (nie zu wenig).
//! - Puffergröße: Bietet das Gerät einen Bereich an, werden etwa
//!   [`BUFFER_TARGET`] angefordert (ALSA wählt sonst teils sehr große
//!   Perioden); scheitert das, die Vorgabe des Treibers. Holt das Gerät
//!   trotzdem große Blöcke ab, verlangt [`AudioIo::min_write_lead`] einen
//!   passenden Schreibvorlauf (größter beobachteter Block + Reserve).
//! - Fehler: Der Fehler-Rückruf von `cpal` (Gerät entfernt, Strom ungültig)
//!   und ein Ausbleiben der Rückrufe länger als [`STALL_LIMIT`] (bei großen
//!   Blöcken: vier Blöcke) werden bei `read`/`write` als `io::Error`
//!   gemeldet; der Port geht dann `Down` und öffnet neu.

use std::io;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{
    BufferSize, FromSample, InputCallbackInfo, OutputCallbackInfo, Sample, SampleFormat,
    SizedSample, StreamConfig, SupportedBufferSize, SupportedStreamConfig,
    SupportedStreamConfigRange,
};

use super::audio::{AudioIo, AudioOpener, PttOpener};
use super::port::{spawn_soundcard_with, AudioChannel, SoundcardConfig};
use super::ptt::open_ptt;
use crate::axudp::PortHandle;

/// Namen der Ein- und Ausgabegeräte des Standard-Hosts.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct AudioDevices {
    pub inputs: Vec<String>,
    pub outputs: Vec<String>,
}

/// Bevorzugte Abtastraten in dieser Reihenfolge (danach die Standardrate).
const PREFERRED_RATES: [u32; 2] = [48_000, 44_100];
/// Größe der Ringpuffer.
const RING_SECS: usize = 2;
/// Länger ohne Rückruf des Geräts: Gerät gilt als verloren.
pub const STALL_LIMIT: Duration = Duration::from_secs(1);
/// Höchste Wartezeit von `write` auf Platz im Ausgangspuffer.
pub const WRITE_BLOCK_MAX: Duration = Duration::from_millis(200);
/// Angestrebte Puffergröße je Rückruf (wenn das Gerät einen Bereich anbietet).
pub const BUFFER_TARGET: Duration = Duration::from_millis(20);
/// Reserve über dem größten beobachteten Ausgabeblock beim Schreibvorlauf.
const LEAD_MARGIN: Duration = Duration::from_millis(50);
/// Wartezeit auf das Einrichten eines Stroms.
const BUILD_TIMEOUT: Duration = Duration::from_secs(5);
/// Schritt beim Warten in `read`/`write`.
const WAIT_STEP: Duration = Duration::from_millis(2);

/// Ringpuffer für f32-Werte zwischen genau einem Schreiber und genau einem
/// Leser, ohne Sperren (Werte als Bits in `AtomicU32`).
///
/// Die Zähler sind 64 Bit breit, auch auf 32-Bit-Systemen (Raspberry Pi
/// armhf): Ein `usize`-Zähler liefe dort nach gut 24 h bei 48 kHz über, und
/// weil die Kapazität (z. B. 96 000) keine Zweierpotenz ist, landeten die
/// Werte nach dem Überlauf am falschen Platz.
pub(crate) struct SampleRing {
    buf: Box<[AtomicU32]>,
    /// Anzahl bisher gelesener Werte (nur der Leser schreibt).
    head: AtomicU64,
    /// Anzahl bisher geschriebener Werte (nur der Schreiber schreibt).
    tail: AtomicU64,
}

impl SampleRing {
    pub(crate) fn new(capacity: usize) -> Self {
        Self::with_start(capacity, 0)
    }

    /// Wie [`SampleRing::new`], die Zähler beginnen bei `start` (für Tests
    /// des Zählerüberlaufs).
    pub(crate) fn with_start(capacity: usize, start: u64) -> Self {
        Self {
            buf: (0..capacity.max(1)).map(|_| AtomicU32::new(0)).collect(),
            head: AtomicU64::new(start),
            tail: AtomicU64::new(start),
        }
    }

    pub(crate) fn capacity(&self) -> usize {
        self.buf.len()
    }

    fn slot(&self, counter: u64) -> usize {
        (counter % self.capacity() as u64) as usize
    }

    pub(crate) fn len(&self) -> usize {
        let tail = self.tail.load(Ordering::Acquire);
        let head = self.head.load(Ordering::Acquire);
        tail.wrapping_sub(head) as usize
    }

    /// Nur vom Schreiber: hängt Werte an, solange Platz ist; liefert die
    /// Anzahl übernommener Werte.
    pub(crate) fn push(&self, values: impl IntoIterator<Item = f32>) -> usize {
        let tail = self.tail.load(Ordering::Relaxed);
        let head = self.head.load(Ordering::Acquire);
        let free = self.capacity() - tail.wrapping_sub(head) as usize;
        let mut n = 0u64;
        for v in values.into_iter().take(free) {
            self.buf[self.slot(tail.wrapping_add(n))].store(v.to_bits(), Ordering::Relaxed);
            n += 1;
        }
        self.tail.store(tail.wrapping_add(n), Ordering::Release);
        n as usize
    }

    /// Nur vom Leser: füllt `out` von vorn; liefert die Anzahl gelesener Werte.
    pub(crate) fn pop_into(&self, out: &mut [f32]) -> usize {
        let head = self.head.load(Ordering::Relaxed);
        let tail = self.tail.load(Ordering::Acquire);
        let n = (tail.wrapping_sub(head) as usize).min(out.len());
        for (k, o) in out[..n].iter_mut().enumerate() {
            let i = self.slot(head.wrapping_add(k as u64));
            *o = f32::from_bits(self.buf[i].load(Ordering::Relaxed));
        }
        self.head
            .store(head.wrapping_add(n as u64), Ordering::Release);
        n
    }

    /// Nur vom Leser: hängt alles Verfügbare an `out` an.
    pub(crate) fn pop_all(&self, out: &mut Vec<f32>) {
        let base = out.len();
        out.resize(base + self.len(), 0.0);
        let n = self.pop_into(&mut out[base..]);
        out.truncate(base + n);
    }
}

/// Ein Wert eines beliebigen Formats als f32 −1…1.
fn to_f32<T: Sample>(v: T) -> f32 {
    v.to_float_sample().to_sample::<f32>()
}

/// Index des genutzten Kanals (`None`: Mittel aller Kanäle). Hat das Gerät
/// nur einen Kanal, gilt er auch für `Left`/`Right`.
fn channel_index(channels: usize, pick: AudioChannel) -> Option<usize> {
    match pick {
        AudioChannel::Mono => None,
        AudioChannel::Left => Some(0),
        AudioChannel::Right => Some(1.min(channels - 1)),
    }
}

/// Mono-Werte eines verschachtelten Puffers, ohne Zuweisung.
fn mono_iter<T: Sample>(
    data: &[T],
    channels: u16,
    pick: AudioChannel,
) -> impl Iterator<Item = f32> + '_ {
    let ch = usize::from(channels.max(1));
    let idx = channel_index(ch, pick);
    data.chunks_exact(ch).map(move |frame| match idx {
        Some(i) => to_f32(frame[i]),
        None => frame.iter().map(|v| to_f32(*v)).sum::<f32>() / ch as f32,
    })
}

/// Wandelt einen verschachtelten Puffer in mono f32 (Kanal wählen bzw. Mittel bei Mono).
pub fn to_mono_f32<T: cpal::Sample>(
    data: &[T],
    channels: u16,
    pick: AudioChannel,
    out: &mut Vec<f32>,
) {
    out.extend(mono_iter(data, channels, pick));
}

/// Füllt einen verschachtelten Ausgabepuffer aus `ring`: bei `Left`/`Right`
/// nur dieser Kanal (die anderen still), bei `Mono` alle Kanäle gleich.
/// Fehlende Werte sind Stille. Liefert die Anzahl Rahmen mit echten Werten.
fn fill_output<T: Sample + FromSample<f32>>(
    data: &mut [T],
    channels: u16,
    pick: AudioChannel,
    ring: &SampleRing,
) -> usize {
    let ch = usize::from(channels.max(1));
    let idx = channel_index(ch, pick);
    let mut chunk = [0.0f32; 256];
    let mut filled = 0;
    // Einmal leer: Rest dieses Rückrufs still, nichts mehr entnehmen (die
    // echten Werte stehen so zusammenhängend am Anfang).
    let mut empty = false;
    for frames in data.chunks_mut(ch * chunk.len()) {
        let want = frames.len() / ch;
        let got = if empty {
            0
        } else {
            ring.pop_into(&mut chunk[..want])
        };
        empty |= got < want;
        filled += got;
        for (k, frame) in frames.chunks_mut(ch).enumerate() {
            let v = if k < got {
                chunk[k].clamp(-1.0, 1.0)
            } else {
                0.0
            };
            for (c, s) in frame.iter_mut().enumerate() {
                *s = match idx {
                    Some(i) if i != c => T::EQUILIBRIUM,
                    _ => T::from_sample(v),
                };
            }
        }
    }
    filled
}

/// Gemeinsamer Zustand von Ton-Rückrufen und Port-Thread.
struct Shared {
    rate: u32,
    epoch: Instant,
    input: SampleRing,
    output: SampleRing,
    /// Zeitpunkt (ns ab `epoch`) des letzten Rückrufs.
    in_last_cb: AtomicU64,
    out_last_cb: AtomicU64,
    /// Gemeldete Latenzen in ns (0 = unbekannt).
    in_latency: AtomicU64,
    out_latency: AtomicU64,
    /// Zeitpunkt (ns ab `epoch`), zu dem der zuletzt übergebene Wert hörbar ist.
    out_end: AtomicU64,
    /// Größte bisher beobachtete Rahmenzahl je Rückruf.
    in_max_frames: AtomicU64,
    out_max_frames: AtomicU64,
    failed: AtomicBool,
    error: Mutex<Option<String>>,
}

impl Shared {
    fn new(rate: u32) -> Self {
        let cap = rate as usize * RING_SECS;
        Self {
            rate,
            epoch: Instant::now(),
            input: SampleRing::new(cap),
            output: SampleRing::new(cap),
            in_last_cb: AtomicU64::new(0),
            out_last_cb: AtomicU64::new(0),
            in_latency: AtomicU64::new(0),
            out_latency: AtomicU64::new(0),
            out_end: AtomicU64::new(0),
            in_max_frames: AtomicU64::new(0),
            out_max_frames: AtomicU64::new(0),
            failed: AtomicBool::new(false),
            error: Mutex::new(None),
        }
    }

    fn now_ns(&self) -> u64 {
        self.epoch.elapsed().as_nanos() as u64
    }

    /// Gerätefehler festhalten (aus dem Fehler-Rückruf; nicht zeitkritisch).
    fn fail(&self, text: String) {
        let mut e = self.error.lock().unwrap_or_else(|e| e.into_inner());
        if e.is_none() {
            *e = Some(text);
        }
        self.failed.store(true, Ordering::Release);
    }

    fn on_input<T: Sample>(&self, data: &[T], channels: u16, pick: AudioChannel) {
        self.in_last_cb.store(self.now_ns(), Ordering::Relaxed);
        let frames = data.len() / usize::from(channels.max(1));
        self.in_max_frames
            .fetch_max(frames as u64, Ordering::Relaxed);
        self.input.push(mono_iter(data, channels, pick));
    }

    fn on_input_info(&self, info: &InputCallbackInfo) {
        let ts = info.timestamp();
        if let Some(l) = ts.callback.checked_duration_since(ts.capture) {
            self.in_latency
                .store(l.as_nanos() as u64, Ordering::Relaxed);
        }
    }

    fn frames_ns(&self, frames: u64) -> u64 {
        frames * 1_000_000_000 / u64::from(self.rate)
    }

    /// Erster Schritt des Ausgabe-Rückrufs, *vor* dem Entnehmen: Restzeit
    /// für das, was dieser Rückruf (höchstens `capacity` Rahmen) jetzt
    /// entnehmen kann, eintragen. Liefert diese Rahmenzahl.
    fn reserve_output(&self, now: u64, latency: u64, capacity: usize) -> usize {
        self.out_last_cb.store(now, Ordering::Relaxed);
        self.out_latency.store(latency, Ordering::Relaxed);
        self.out_max_frames
            .fetch_max(capacity as u64, Ordering::Relaxed);
        let avail = self.output.len().min(capacity);
        self.set_out_end(now, latency, avail);
        avail
    }

    fn set_out_end(&self, now: u64, latency: u64, frames: usize) {
        if frames > 0 {
            let end = now + latency + self.frames_ns(frames as u64);
            // Release: Wer danach den geleerten Puffer sieht, sieht auch dies.
            self.out_end.store(end, Ordering::Release);
        }
    }

    fn on_output<T: Sample + FromSample<f32>>(
        &self,
        data: &mut [T],
        channels: u16,
        pick: AudioChannel,
        latency: Option<Duration>,
    ) {
        let now = self.now_ns();
        let latency = latency.map_or(0, |l| l.as_nanos() as u64);
        let capacity = data.len() / usize::from(channels.max(1));
        let reserved = self.reserve_output(now, latency, capacity);
        let frames = fill_output(data, channels, pick, &self.output);
        if frames > reserved {
            // Inzwischen kamen Werte hinzu, die dieser Rückruf mitnahm.
            self.set_out_end(now, latency, frames);
        }
    }

    /// Frist für ausbleibende Rückrufe: [`STALL_LIMIT`], bei großen Blöcken
    /// vier Blöcke.
    fn stall_limit(&self, max_frames: &AtomicU64) -> u64 {
        let block = self.frames_ns(max_frames.load(Ordering::Relaxed));
        (STALL_LIMIT.as_nanos() as u64).max(4 * block)
    }

    /// Mindestvorlauf beim Schreiben: größter Ausgabeblock + Reserve.
    fn min_write_lead(&self) -> Duration {
        let block = self.frames_ns(self.out_max_frames.load(Ordering::Relaxed));
        Duration::from_nanos(block) + LEAD_MARGIN
    }

    /// Fehler des Geräts oder ausbleibende Rückrufe als `io::Error`.
    fn check(&self) -> io::Result<()> {
        if self.failed.load(Ordering::Acquire) {
            let text = self
                .error
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .clone()
                .unwrap_or_default();
            return Err(io::Error::other(format!("Tongerät meldet Fehler: {text}")));
        }
        let now = self.now_ns();
        for (last, max_frames, what) in [
            (&self.in_last_cb, &self.in_max_frames, "Eingang"),
            (&self.out_last_cb, &self.out_max_frames, "Ausgang"),
        ] {
            let limit = self.stall_limit(max_frames);
            if now.saturating_sub(last.load(Ordering::Relaxed)) > limit {
                return Err(io::Error::new(
                    io::ErrorKind::TimedOut,
                    format!(
                        "Tongerät ({what}) liefert seit über {:.1} s keine Daten",
                        Duration::from_nanos(limit).as_secs_f32()
                    ),
                ));
            }
        }
        Ok(())
    }

    fn pending_output(&self) -> Duration {
        // Erst den Puffer (Acquire auf die Zähler), dann die Restzeit lesen:
        // Der Rückruf trägt sie vor dem Entnehmen ein.
        let queued = self.output.len() as u64;
        let end = self.out_end.load(Ordering::Acquire);
        let now = self.now_ns();
        let tail = end.saturating_sub(now);
        let ns = if queued > 0 {
            // Gepufferte Werte folgen auf das schon Übergebene, frühestens
            // nach der Ausgabelatenz.
            tail.max(self.out_latency.load(Ordering::Relaxed)) + self.frames_ns(queued)
        } else {
            tail
        };
        Duration::from_nanos(ns)
    }
}

/// Lese-/Schreiblogik über dem gemeinsamen Zustand (ohne Ströme testbar).
struct Bridge {
    shared: Arc<Shared>,
}

impl Bridge {
    fn new(rate: u32) -> Self {
        let shared = Arc::new(Shared::new(rate));
        // Öffnen zählt als erster Rückruf (Frist für ausbleibende Daten).
        let now = shared.now_ns();
        shared.in_last_cb.store(now, Ordering::Relaxed);
        shared.out_last_cb.store(now, Ordering::Relaxed);
        Self { shared }
    }

    fn read(&mut self, out: &mut Vec<f32>, timeout: Duration) -> io::Result<()> {
        let s = &self.shared;
        // Wie ein blockweise lieferndes Gerät: mindestens 5 ms abwarten.
        let min = (s.rate as usize / 200).max(1);
        let deadline = Instant::now() + timeout;
        loop {
            s.check()?;
            let now = Instant::now();
            if s.input.len() >= min || now >= deadline {
                s.input.pop_all(out);
                return Ok(());
            }
            std::thread::sleep(WAIT_STEP.min(deadline - now));
        }
    }

    fn write(&mut self, samples: &[f32]) -> io::Result<()> {
        let s = &self.shared;
        s.check()?;
        let mut rest = samples;
        let deadline = Instant::now() + WRITE_BLOCK_MAX;
        loop {
            let n = s.output.push(rest.iter().copied());
            rest = &rest[n..];
            if rest.is_empty() {
                return Ok(());
            }
            if Instant::now() >= deadline {
                return Err(io::Error::new(
                    io::ErrorKind::TimedOut,
                    "Tonausgabe nimmt keine Daten an",
                ));
            }
            std::thread::sleep(WAIT_STEP);
            s.check()?;
        }
    }

    fn input_latency(&self) -> Option<Duration> {
        match self.shared.in_latency.load(Ordering::Relaxed) {
            0 => None,
            ns => Some(Duration::from_nanos(ns)),
        }
    }
}

/// Geöffnetes Tongerät über `cpal`. Die Ströme laufen bis zum Verwerfen.
pub struct CpalAudio {
    bridge: Bridge,
    _input: cpal::Stream,
    _output: cpal::Stream,
}

/// Manche Karten haben mehrere Eingänge, erlauben aber nur einen zugleich;
/// schon die Pegelanzeige der Windows-Einstellungen belegt ihn.
const BUSY_HINT: &str = "Gerät ist belegt – nutzt ein anderes Programm diese Soundkarte? \
     Auch ein offenes Fenster der Klangeinstellungen kann sie belegen.";

fn cpal_err(what: &str, e: cpal::Error) -> io::Error {
    let kind = match e.kind() {
        cpal::ErrorKind::DeviceNotAvailable => io::ErrorKind::NotFound,
        cpal::ErrorKind::DeviceBusy => io::ErrorKind::ResourceBusy,
        cpal::ErrorKind::PermissionDenied => io::ErrorKind::PermissionDenied,
        cpal::ErrorKind::UnsupportedConfig | cpal::ErrorKind::InvalidInput => {
            io::ErrorKind::InvalidInput
        }
        _ => io::ErrorKind::Other,
    };
    if kind == io::ErrorKind::ResourceBusy {
        return io::Error::new(kind, format!("{what}: {BUSY_HINT}"));
    }
    io::Error::new(kind, format!("{what}: {e}"))
}

/// Gerätename ohne Panik (`Display` von `cpal` kann scheitern).
fn device_name(d: &cpal::Device) -> Option<String> {
    d.description().ok().map(|d| d.name().to_string())
}

/// Gerät per Name; leerer Name: Standardgerät.
fn find_device(host: &cpal::Host, name: &str, input: bool) -> io::Result<cpal::Device> {
    let what = if input { "Eingang" } else { "Ausgang" };
    let found = if name.is_empty() {
        if input {
            host.default_input_device()
        } else {
            host.default_output_device()
        }
    } else {
        let devices = if input {
            host.input_devices()
        } else {
            host.output_devices()
        }
        .map_err(|e| cpal_err("Tongeräte lassen sich nicht aufzählen", e))?;
        let mut devices = devices;
        devices.find(|d| device_name(d).as_deref() == Some(name))
    };
    found.ok_or_else(|| {
        let shown = if name.is_empty() {
            "Standardgerät"
        } else {
            name
        };
        io::Error::new(
            io::ErrorKind::NotFound,
            format!("Tongerät ({what}) „{shown}“ nicht gefunden"),
        )
    })
}

/// Sortiert nach Vorliebe: kleinerer Wert ist besser.
fn format_rank(f: SampleFormat) -> Option<u8> {
    Some(match f {
        SampleFormat::F32 => 0,
        SampleFormat::I16 => 1,
        SampleFormat::I32 => 2,
        SampleFormat::U16 => 3,
        SampleFormat::F64 => 4,
        SampleFormat::I8 => 5,
        SampleFormat::U8 => 6,
        SampleFormat::U32 => 7,
        _ => return None,
    })
}

fn channel_rank(channels: u16, pick: AudioChannel) -> u16 {
    match (pick, channels) {
        (AudioChannel::Mono, 1) => 0,
        (AudioChannel::Mono, 2) => 1,
        (AudioChannel::Left | AudioChannel::Right, 2) => 0,
        (AudioChannel::Left | AudioChannel::Right, 1) => u16::MAX,
        (_, c) => c,
    }
}

/// Abtastrate, die Eingang und Ausgang beide können: 48 000, sonst 44 100,
/// sonst die Standardrate eines der Geräte.
fn choose_rate(
    inputs: &[SupportedStreamConfigRange],
    outputs: &[SupportedStreamConfigRange],
    in_default: Option<u32>,
    out_default: Option<u32>,
) -> io::Result<u32> {
    let usable = |ranges: &[SupportedStreamConfigRange], rate: u32| {
        ranges
            .iter()
            .any(|r| r.contains_rate(rate) && format_rank(r.sample_format()).is_some())
    };
    let shown = |r: Option<u32>| r.map_or("unbekannt".to_string(), |r| format!("{r} Hz"));
    PREFERRED_RATES
        .into_iter()
        .chain(in_default)
        .chain(out_default)
        .find(|&r| r > 0 && usable(inputs, r) && usable(outputs, r))
        .ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::InvalidInput,
                format!(
                    "Eingang und Ausgang haben keine gemeinsame nutzbare Abtastrate \
                     (Standard: Eingang {}, Ausgang {})",
                    shown(in_default),
                    shown(out_default)
                ),
            )
        })
}

/// Beste Gerätekonfiguration für `rate` und den gewählten Kanal.
fn choose_config(
    ranges: &[SupportedStreamConfigRange],
    rate: u32,
    pick: AudioChannel,
) -> Option<SupportedStreamConfig> {
    ranges
        .iter()
        .filter(|r| r.contains_rate(rate) && r.channels() > 0)
        .filter_map(|r| format_rank(r.sample_format()).map(|f| (r, f)))
        .min_by_key(|(r, f)| (channel_rank(r.channels(), pick), *f))
        .and_then(|(r, _)| r.try_with_sample_rate(rate))
}

/// Feste Puffergröße von etwa [`BUFFER_TARGET`], begrenzt auf den Bereich
/// des Geräts; ohne Bereich die Vorgabe des Treibers.
fn buffer_size_for(supported: &SupportedBufferSize, rate: u32) -> BufferSize {
    match *supported {
        SupportedBufferSize::Range { min, max } if min <= max => {
            let target = (u64::from(rate) * BUFFER_TARGET.as_millis() as u64 / 1000) as u32;
            BufferSize::Fixed(target.clamp(min, max).max(1))
        }
        _ => BufferSize::Default,
    }
}

fn is_fatal(e: &cpal::Error) -> bool {
    !matches!(
        e.kind(),
        cpal::ErrorKind::Xrun | cpal::ErrorKind::RealtimeDenied
    )
}

fn build_input<T: SizedSample>(
    dev: &cpal::Device,
    cfg: &StreamConfig,
    shared: &Arc<Shared>,
    pick: AudioChannel,
) -> Result<cpal::Stream, cpal::Error> {
    let (s, s_err) = (shared.clone(), shared.clone());
    let channels = cfg.channels;
    dev.build_input_stream::<T, _, _>(
        *cfg,
        move |data: &[T], info: &InputCallbackInfo| {
            s.on_input_info(info);
            s.on_input(data, channels, pick);
        },
        move |e| {
            if is_fatal(&e) {
                s_err.fail(format!("Eingang: {e}"));
            }
        },
        Some(BUILD_TIMEOUT),
    )
}

fn build_output<T: SizedSample + FromSample<f32>>(
    dev: &cpal::Device,
    cfg: &StreamConfig,
    shared: &Arc<Shared>,
    pick: AudioChannel,
) -> Result<cpal::Stream, cpal::Error> {
    let (s, s_err) = (shared.clone(), shared.clone());
    let channels = cfg.channels;
    dev.build_output_stream::<T, _, _>(
        *cfg,
        move |data: &mut [T], info: &OutputCallbackInfo| {
            let ts = info.timestamp();
            let latency = ts.playback.checked_duration_since(ts.callback);
            s.on_output(data, channels, pick, latency);
        },
        move |e| {
            if is_fatal(&e) {
                s_err.fail(format!("Ausgang: {e}"));
            }
        },
        Some(BUILD_TIMEOUT),
    )
}

macro_rules! by_format {
    ($fmt:expr, $f:ident, $($arg:expr),*) => {
        match $fmt {
            SampleFormat::F32 => $f::<f32>($($arg),*),
            SampleFormat::I16 => $f::<i16>($($arg),*),
            SampleFormat::I32 => $f::<i32>($($arg),*),
            SampleFormat::U16 => $f::<u16>($($arg),*),
            SampleFormat::F64 => $f::<f64>($($arg),*),
            SampleFormat::I8 => $f::<i8>($($arg),*),
            SampleFormat::U8 => $f::<u8>($($arg),*),
            SampleFormat::U32 => $f::<u32>($($arg),*),
            _ => Err(cpal::Error::from(cpal::ErrorKind::UnsupportedConfig)),
        }
    };
}

/// Baut einen Strom mit fester Puffergröße (falls das Gerät einen Bereich
/// anbietet); scheitert das, noch einmal mit der Vorgabe des Treibers.
fn with_buffer_fallback(
    supported: &SupportedStreamConfig,
    rate: u32,
    build: impl Fn(&StreamConfig) -> Result<cpal::Stream, cpal::Error>,
) -> Result<cpal::Stream, cpal::Error> {
    let mut cfg = supported.config();
    cfg.buffer_size = buffer_size_for(supported.buffer_size(), rate);
    match build(&cfg) {
        Err(_) if cfg.buffer_size != BufferSize::Default => {
            cfg.buffer_size = BufferSize::Default;
            build(&cfg)
        }
        other => other,
    }
}

impl CpalAudio {
    /// Öffnet Eingang und Ausgang (per Name, leer: Standardgerät) mit einer
    /// gemeinsamen Abtastrate und startet beide Ströme.
    pub fn open(input: &str, output: &str, channel: AudioChannel) -> io::Result<Self> {
        let host = cpal::default_host();
        let in_dev = find_device(&host, input, true)?;
        let out_dev = find_device(&host, output, false)?;
        let in_ranges: Vec<_> = in_dev
            .supported_input_configs()
            .map_err(|e| cpal_err("Eingang", e))?
            .collect();
        let out_ranges: Vec<_> = out_dev
            .supported_output_configs()
            .map_err(|e| cpal_err("Ausgang", e))?
            .collect();
        let in_default = in_dev.default_input_config().ok().map(|c| c.sample_rate());
        let out_default = out_dev
            .default_output_config()
            .ok()
            .map(|c| c.sample_rate());
        let rate = choose_rate(&in_ranges, &out_ranges, in_default, out_default)?;
        let no_config = |what: &str| {
            io::Error::new(
                io::ErrorKind::InvalidInput,
                format!("{what}: keine nutzbare Einstellung für {rate} Hz"),
            )
        };
        let in_cfg =
            choose_config(&in_ranges, rate, channel).ok_or_else(|| no_config("Eingang"))?;
        let out_cfg =
            choose_config(&out_ranges, rate, channel).ok_or_else(|| no_config("Ausgang"))?;
        let bridge = Bridge::new(rate);
        // Erst mit fester kleiner Puffergröße, bei Fehler mit der Vorgabe.
        let input_stream = with_buffer_fallback(&in_cfg, rate, |c| {
            by_format!(
                in_cfg.sample_format(),
                build_input,
                &in_dev,
                c,
                &bridge.shared,
                channel
            )
        })
        .map_err(|e| cpal_err("Eingang lässt sich nicht öffnen", e))?;
        let output_stream = with_buffer_fallback(&out_cfg, rate, |c| {
            by_format!(
                out_cfg.sample_format(),
                build_output,
                &out_dev,
                c,
                &bridge.shared,
                channel
            )
        })
        .map_err(|e| cpal_err("Ausgang lässt sich nicht öffnen", e))?;
        input_stream
            .play()
            .map_err(|e| cpal_err("Eingang startet nicht", e))?;
        output_stream
            .play()
            .map_err(|e| cpal_err("Ausgang startet nicht", e))?;
        // Frist für ausbleibende Rückrufe erst ab Start.
        let now = bridge.shared.now_ns();
        bridge.shared.in_last_cb.store(now, Ordering::Relaxed);
        bridge.shared.out_last_cb.store(now, Ordering::Relaxed);
        Ok(Self {
            bridge,
            _input: input_stream,
            _output: output_stream,
        })
    }
}

impl AudioIo for CpalAudio {
    fn sample_rate(&self) -> u32 {
        self.bridge.shared.rate
    }

    fn read(&mut self, out: &mut Vec<f32>, timeout: Duration) -> io::Result<()> {
        self.bridge.read(out, timeout)
    }

    fn write(&mut self, samples: &[f32]) -> io::Result<()> {
        self.bridge.write(samples)
    }

    fn pending_output(&self) -> Duration {
        self.bridge.shared.pending_output()
    }

    fn input_latency(&self) -> Option<Duration> {
        self.bridge.input_latency()
    }

    fn min_write_lead(&self) -> Duration {
        self.bridge.shared.min_write_lead()
    }
}

/// Ein- und Ausgabegeräte des Standard-Hosts, nach Namen sortiert. Nie
/// Panik; bei Fehlern leer.
pub fn list_audio_devices() -> AudioDevices {
    let host = cpal::default_host();
    let names = |devices: Result<_, cpal::Error>| -> Vec<String> {
        let devices: Box<dyn Iterator<Item = cpal::Device>> = match devices {
            Ok(d) => d,
            Err(_) => return Vec::new(),
        };
        let mut v: Vec<String> = devices.filter_map(|d| device_name(&d)).collect();
        v.sort();
        v.dedup();
        v
    };
    AudioDevices {
        inputs: names(
            host.input_devices()
                .map(|d| Box::new(d) as Box<dyn Iterator<Item = cpal::Device>>),
        ),
        outputs: names(
            host.output_devices()
                .map(|d| Box::new(d) as Box<dyn Iterator<Item = cpal::Device>>),
        ),
    }
}

/// Soundkarten im System, nur zum Vergleichen. Linux: Kartenliste des Kernels,
/// denn das Aufzählen über ALSA öffnet jedes Gerät und könnte so im Takt der
/// Prüfung einen Port stören, der gerade startet.
#[cfg(target_os = "linux")]
fn audio_fingerprint() -> String {
    std::fs::read_to_string("/proc/asound/cards").unwrap_or_default()
}

#[cfg(not(target_os = "linux"))]
fn audio_fingerprint() -> String {
    let d = list_audio_devices();
    format!("{:?}{:?}", d.inputs, d.outputs)
}

/// Kennung der angeschlossenen Ton-, seriellen und CM108-Geräte: ändert sich,
/// sobald eines dazukommt oder verschwindet. Billig genug für einen Takt von
/// Sekunden und öffnet kein Tongerät.
pub fn device_fingerprint() -> String {
    format!(
        "{}{:?}{:?}",
        audio_fingerprint(),
        crate::list_serial_ports(),
        super::list_cm108_devices()
    )
}

/// Startet einen Soundkanal mit echtem Tongerät und PTT: ein Handle je
/// Modem, in der Reihenfolge von `cfg.modems`.
pub async fn spawn_soundcard(cfg: SoundcardConfig) -> Vec<PortHandle> {
    let (input, output, channel) = (
        cfg.input_device.clone(),
        cfg.output_device.clone(),
        cfg.channel,
    );
    let audio: AudioOpener = Box::new(move || {
        CpalAudio::open(&input, &output, channel).map(|a| Box::new(a) as Box<dyn AudioIo>)
    });
    let ptt_cfg = cfg.ptt.clone();
    let ptt: PttOpener = Box::new(move || open_ptt(&ptt_cfg));
    spawn_soundcard_with(cfg, audio, ptt).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn to_mono_f32_picks_channel() {
        // Stereo [L, R, L, R]
        let data = [0.5f32, -0.25, 0.1, 0.3];
        let mut out = Vec::new();
        to_mono_f32(&data, 2, AudioChannel::Left, &mut out);
        assert_eq!(out, [0.5, 0.1]);
        out.clear();
        to_mono_f32(&data, 2, AudioChannel::Right, &mut out);
        assert_eq!(out, [-0.25, 0.3]);
        out.clear();
        to_mono_f32(&data, 2, AudioChannel::Mono, &mut out);
        assert!(
            (out[0] - 0.125).abs() < 1e-6 && (out[1] - 0.2).abs() < 1e-6,
            "{out:?}"
        );
        // Mono-Gerät: jeder Kanalwunsch liefert den einen Kanal.
        out.clear();
        to_mono_f32(&[0.7f32, -0.7], 1, AudioChannel::Right, &mut out);
        assert_eq!(out, [0.7, -0.7]);
        // Anhängen, nicht ersetzen.
        to_mono_f32(&[0.1f32], 1, AudioChannel::Mono, &mut out);
        assert_eq!(out.len(), 3);
    }

    #[test]
    fn to_mono_f32_converts_formats() {
        let mut out = Vec::new();
        to_mono_f32(&[i16::MAX, i16::MIN, 0], 1, AudioChannel::Mono, &mut out);
        assert!((out[0] - 1.0).abs() < 1e-3, "{out:?}");
        assert!((out[1] + 1.0).abs() < 1e-3, "{out:?}");
        assert_eq!(out[2], 0.0);
        out.clear();
        to_mono_f32(&[32_768u16, u16::MAX, 0], 1, AudioChannel::Mono, &mut out);
        assert!(out[0].abs() < 1e-3, "{out:?}");
        assert!((out[1] - 1.0).abs() < 1e-3, "{out:?}");
        assert!((out[2] + 1.0).abs() < 1e-3, "{out:?}");
        out.clear();
        // Stereo i16, rechter Kanal (z. B. IC-705 über USB).
        to_mono_f32(
            &[0i16, 16_384, 0, -16_384],
            2,
            AudioChannel::Right,
            &mut out,
        );
        assert!(
            (out[0] - 0.5).abs() < 1e-3 && (out[1] + 0.5).abs() < 1e-3,
            "{out:?}"
        );
    }

    #[test]
    fn busy_device_gets_a_readable_hint() {
        let e = cpal_err("Eingang", cpal::Error::from(cpal::ErrorKind::DeviceBusy));
        assert_eq!(e.kind(), io::ErrorKind::ResourceBusy);
        assert!(
            e.to_string().starts_with("Eingang: Gerät ist belegt"),
            "{e}"
        );
    }

    #[test]
    fn device_fingerprint_is_stable_without_changes() {
        assert_eq!(device_fingerprint(), device_fingerprint());
    }

    #[test]
    fn list_audio_devices_does_not_panic() {
        let d = list_audio_devices();
        println!("Eingänge: {:#?}", d.inputs);
        println!("Ausgänge: {:#?}", d.outputs);
        let mut sorted = d.inputs.clone();
        sorted.sort();
        assert_eq!(sorted, d.inputs);
        let mut sorted = d.outputs.clone();
        sorted.sort();
        assert_eq!(sorted, d.outputs);
    }

    #[test]
    fn ring_wraps_and_respects_capacity() {
        let r = SampleRing::new(4);
        assert_eq!(r.push([1.0, 2.0, 3.0]), 3);
        let mut out = [0.0; 2];
        assert_eq!(r.pop_into(&mut out), 2);
        assert_eq!(out, [1.0, 2.0]);
        // Über das Ende hinaus; voll bei 4.
        assert_eq!(r.push([4.0, 5.0, 6.0, 7.0]), 3);
        assert_eq!(r.len(), 4);
        let mut all = vec![9.0];
        r.pop_all(&mut all);
        assert_eq!(all, [9.0, 3.0, 4.0, 5.0, 6.0]);
        assert_eq!(r.len(), 0);
        assert_eq!(r.pop_into(&mut out), 0);
    }

    /// Zähler über die Grenze von 32 Bit (auf 32-Bit-Systemen nach gut
    /// 24 h bei 48 kHz): Die Werte bleiben in Reihenfolge und an ihrem Platz.
    #[test]
    fn ring_keeps_order_across_32bit_counter_wrap() {
        let cap = 96_000;
        let start = u64::from(u32::MAX) - 5;
        let r = SampleRing::with_start(cap, start);
        let mut next = 0.0f32;
        let mut expect = 0.0f32;
        let mut out = vec![0.0; 700];
        for _ in 0..400 {
            let vals: Vec<f32> = (0..500).map(|k| next + k as f32).collect();
            assert_eq!(r.push(vals), 500);
            next += 500.0;
            let n = r.pop_into(&mut out);
            for v in &out[..n] {
                assert_eq!(*v, expect);
                expect += 1.0;
            }
        }
        let mut rest = Vec::new();
        r.pop_all(&mut rest);
        for v in rest {
            assert_eq!(v, expect);
            expect += 1.0;
        }
        assert_eq!(expect, next);
        assert_eq!(r.len(), 0);
    }

    #[test]
    fn output_fills_chosen_channel_then_silence() {
        let r = SampleRing::new(16);
        r.push([0.5, -0.5]);
        let mut buf = [1234i16; 8]; // 4 Stereo-Rahmen, Vorbelegung „alt“
        assert_eq!(fill_output(&mut buf, 2, AudioChannel::Left, &r), 2);
        assert_eq!(buf[0], 16_384);
        assert_eq!(buf[1], 0);
        assert_eq!(buf[2], -16_384);
        assert_eq!(buf[3], 0);
        assert_eq!(&buf[4..], [0, 0, 0, 0], "nach dem Puffer Stille");
        // Nächster Rückruf ohne neue Werte: nur Stille, keine Wiederholung.
        let mut buf = [1234i16; 8];
        assert_eq!(fill_output(&mut buf, 2, AudioChannel::Right, &r), 0);
        assert_eq!(buf, [0; 8]);
        // Mono: alle Kanäle gleich; u16 Stille = Mitte.
        r.push([1.0]);
        let mut buf = [0u16; 4];
        assert_eq!(fill_output(&mut buf, 2, AudioChannel::Mono, &r), 1);
        assert_eq!(buf[0], buf[1]);
        assert!(buf[0] > 65_000, "{buf:?}");
        assert_eq!(&buf[2..], [32_768, 32_768]);
    }

    #[test]
    fn output_larger_than_chunk() {
        let r = SampleRing::new(2000);
        r.push((0..600).map(|i| i as f32 / 1000.0));
        let mut buf = [9.0f32; 1000];
        assert_eq!(fill_output(&mut buf, 1, AudioChannel::Mono, &r), 600);
        assert!((buf[599] - 0.599).abs() < 1e-6);
        assert!(buf[600..].iter().all(|v| *v == 0.0));
    }

    fn range(ch: u16, min: u32, max: u32, f: SampleFormat) -> SupportedStreamConfigRange {
        SupportedStreamConfigRange::new(ch, min, max, cpal::SupportedBufferSize::Unknown, f)
    }

    #[test]
    fn rate_prefers_48k_then_44k1_then_default() {
        let both = [range(2, 8_000, 96_000, SampleFormat::I16)];
        assert_eq!(choose_rate(&both, &both, None, None).unwrap(), 48_000);
        let cd = [range(2, 44_100, 44_100, SampleFormat::I16)];
        assert_eq!(choose_rate(&both, &cd, None, None).unwrap(), 44_100);
        let odd = [range(1, 22_050, 22_050, SampleFormat::F32)];
        assert_eq!(
            choose_rate(&odd, &both, Some(22_050), None).unwrap(),
            22_050
        );
        let e = choose_rate(&odd, &cd, Some(22_050), Some(44_100)).unwrap_err();
        assert_eq!(e.kind(), io::ErrorKind::InvalidInput);
        let text = e.to_string();
        assert!(
            text.contains("Eingang 22050 Hz") && text.contains("Ausgang 44100 Hz"),
            "{text}"
        );
        // Rate 0 nie, auch nicht als Standardrate.
        let zero = [range(1, 0, 0, SampleFormat::F32)];
        assert!(choose_rate(&zero, &zero, Some(0), None).is_err());
        // Unbrauchbares Format zählt nicht.
        let i24 = [range(2, 48_000, 48_000, SampleFormat::I24)];
        assert!(choose_rate(&i24, &i24, Some(48_000), Some(48_000)).is_err());
    }

    #[test]
    fn config_prefers_matching_channels_and_f32() {
        let ranges = [
            range(1, 48_000, 48_000, SampleFormat::I16),
            range(2, 48_000, 48_000, SampleFormat::I16),
            range(2, 48_000, 48_000, SampleFormat::F32),
            range(2, 44_100, 44_100, SampleFormat::F32),
        ];
        let c = choose_config(&ranges, 48_000, AudioChannel::Mono).unwrap();
        assert_eq!((c.channels(), c.sample_format()), (1, SampleFormat::I16));
        let c = choose_config(&ranges, 48_000, AudioChannel::Right).unwrap();
        assert_eq!((c.channels(), c.sample_format()), (2, SampleFormat::F32));
        assert_eq!(c.sample_rate(), 48_000);
        assert!(choose_config(&ranges, 96_000, AudioChannel::Mono).is_none());
    }

    #[test]
    fn read_honours_timeout_and_returns_input() {
        let mut b = Bridge::new(48_000);
        let mut out = Vec::new();
        let t0 = Instant::now();
        b.read(&mut out, Duration::from_millis(30)).unwrap();
        let took = t0.elapsed();
        assert!(out.is_empty());
        assert!(
            took >= Duration::from_millis(30) && took < Duration::from_millis(80),
            "{took:?}"
        );
        // Rückruf liefert 10 ms: sofort zurück.
        b.shared.on_input(&[0.25f32; 480], 1, AudioChannel::Mono);
        let t0 = Instant::now();
        b.read(&mut out, Duration::from_secs(1)).unwrap();
        assert!(t0.elapsed() < Duration::from_millis(50));
        assert_eq!(out.len(), 480);
        // Null: nie warten.
        let t0 = Instant::now();
        b.read(&mut out, Duration::ZERO).unwrap();
        assert!(t0.elapsed() < Duration::from_millis(20));
    }

    #[test]
    fn device_error_surfaces_on_read_and_write() {
        let mut b = Bridge::new(48_000);
        b.shared.fail("Eingang: Gerät entfernt".into());
        let e = b
            .read(&mut Vec::new(), Duration::from_millis(10))
            .unwrap_err();
        assert!(e.to_string().contains("Gerät entfernt"), "{e}");
        assert!(b.write(&[0.0; 10]).is_err());
    }

    #[test]
    fn missing_callbacks_raise_error() {
        // Epoche 2 s zurück: letzte Rückrufe (Zeitpunkt 0) vor 2 s.
        let mut s = Shared::new(48_000);
        s.epoch -= Duration::from_secs(2);
        let mut b = Bridge {
            shared: Arc::new(s),
        };
        let t0 = Instant::now();
        let e = b.read(&mut Vec::new(), Duration::from_secs(1)).unwrap_err();
        assert_eq!(e.kind(), io::ErrorKind::TimedOut);
        assert!(t0.elapsed() < Duration::from_millis(50));
        assert!(b.write(&[0.0; 10]).is_err());
    }

    #[test]
    fn write_gives_up_when_output_full() {
        let mut b = Bridge::new(1_000); // Puffer 2000 Werte
        b.write(&[0.1; 2000]).unwrap();
        let t0 = Instant::now();
        // Rückrufe gelten als frisch, das Gerät nimmt aber nichts ab.
        let e = b.write(&[0.1; 10]).unwrap_err();
        assert_eq!(e.kind(), io::ErrorKind::TimedOut);
        let took = t0.elapsed();
        assert!(
            took >= WRITE_BLOCK_MAX && took < WRITE_BLOCK_MAX * 2,
            "{took:?}"
        );
    }

    #[test]
    fn pending_output_reaches_zero_after_playout() {
        let mut b = Bridge::new(48_000);
        b.write(&[0.3; 480]).unwrap(); // 10 ms
        let latency = Some(Duration::from_millis(20));
        let p = b.shared.pending_output();
        assert!(p >= Duration::from_millis(10), "{p:?}");
        // Rückruf holt alles (Stereo, 1024 Rahmen): danach Rest = Latenz + 10 ms.
        let mut buf = [0.0f32; 2048];
        b.shared.on_output(&mut buf, 2, AudioChannel::Mono, latency);
        assert_eq!(b.shared.output.len(), 0);
        let p = b.shared.pending_output();
        assert!(
            p > Duration::from_millis(20) && p <= Duration::from_millis(30),
            "{p:?}"
        );
        std::thread::sleep(Duration::from_millis(35));
        assert_eq!(b.shared.pending_output(), Duration::ZERO);
        // Weitere Rückrufe mit Stille ändern daran nichts.
        b.shared.on_output(&mut buf, 2, AudioChannel::Mono, latency);
        assert_eq!(b.shared.pending_output(), Duration::ZERO);
    }

    #[test]
    fn unknown_device_is_not_found() {
        let name = "hamterm-Testgerät, das es nicht gibt";
        match CpalAudio::open(name, name, AudioChannel::Mono) {
            Ok(_) => panic!("unbekanntes Gerät geöffnet"),
            // Ohne aufzählbare Geräte (z. B. CI ohne Ton) kann auch das
            // Aufzählen scheitern; dann nur „Fehler“ verlangen.
            Err(e) if !list_audio_devices().inputs.is_empty() => {
                assert_eq!(e.kind(), io::ErrorKind::NotFound, "{e}");
                assert!(e.to_string().contains(name), "{e}");
            }
            Err(_) => {}
        }
    }

    #[test]
    fn pending_output_counts_handed_and_queued() {
        let mut b = Bridge::new(48_000);
        b.write(&[0.3; 960]).unwrap(); // 20 ms
                                       // Rückruf (mono) nimmt nur 480 Werte = 10 ms, Latenz 20 ms: Diese
                                       // sind in 30 ms hörbar, die restlichen 10 ms im Puffer danach.
        let mut buf = [0.0f32; 480];
        b.shared.on_output(
            &mut buf,
            1,
            AudioChannel::Mono,
            Some(Duration::from_millis(20)),
        );
        assert_eq!(b.shared.output.len(), 480);
        let p = b.shared.pending_output();
        assert!(
            p >= Duration::from_millis(39) && p <= Duration::from_millis(40),
            "{p:?}"
        );
    }

    #[test]
    fn pending_never_zero_between_reserve_and_pop() {
        // Reihenfolge im Rückruf: erst Restzeit eintragen, dann entnehmen.
        // Liest der Port genau dazwischen bzw. danach, sieht er nie null.
        let mut b = Bridge::new(48_000);
        b.write(&[0.3; 480]).unwrap(); // 10 ms
        let s = &b.shared;
        let now = s.now_ns();
        let lat = Duration::from_millis(20).as_nanos() as u64;
        assert_eq!(s.reserve_output(now, lat, 1024), 480);
        assert!(s.pending_output() >= Duration::from_millis(29));
        let mut tmp = [0.0f32; 1024];
        assert_eq!(s.output.pop_into(&mut tmp), 480);
        // Puffer leer, Restzeit steht schon: noch knapp 30 ms.
        let p = s.pending_output();
        assert!(p >= Duration::from_millis(29), "{p:?}");
    }

    #[test]
    fn write_lead_follows_largest_output_block() {
        let b = Bridge::new(48_000);
        assert_eq!(b.shared.min_write_lead(), LEAD_MARGIN);
        // Ein Rückruf über 250 ms (12 000 Rahmen, Stereo).
        let mut buf = vec![0i16; 24_000];
        b.shared.on_output(&mut buf, 2, AudioChannel::Left, None);
        assert_eq!(
            b.shared.min_write_lead(),
            Duration::from_millis(250) + LEAD_MARGIN
        );
        // Frist für ausbleibende Rückrufe wächst mit (vier Blöcke = 1 s, mindestens 1 s).
        assert_eq!(
            b.shared.stall_limit(&b.shared.out_max_frames),
            1_000_000_000
        );
        let mut big = vec![0i16; 2 * 24_000];
        b.shared.on_output(&mut big, 2, AudioChannel::Left, None);
        assert_eq!(
            b.shared.stall_limit(&b.shared.out_max_frames),
            2_000_000_000
        );
    }

    #[test]
    fn buffer_size_about_20ms_within_range() {
        let range = |min, max| SupportedBufferSize::Range { min, max };
        assert_eq!(
            buffer_size_for(&range(64, 8192), 48_000),
            BufferSize::Fixed(960)
        );
        assert_eq!(
            buffer_size_for(&range(64, 8192), 44_100),
            BufferSize::Fixed(882)
        );
        assert_eq!(
            buffer_size_for(&range(2048, 8192), 48_000),
            BufferSize::Fixed(2048)
        );
        assert_eq!(
            buffer_size_for(&range(16, 256), 48_000),
            BufferSize::Fixed(256)
        );
        assert_eq!(
            buffer_size_for(&SupportedBufferSize::Unknown, 48_000),
            BufferSize::Default
        );
    }

    /// Manuelle Prüfung am echten Gerät: `cargo test -p hamterm-transport
    /// --lib cpal_audio::tests::open_default_input -- --ignored --nocapture`.
    #[test]
    #[ignore = "braucht ein echtes Tongerät"]
    fn open_default_input() {
        let name = std::env::var("HAMTERM_AUDIO_IN").unwrap_or_default();
        let out_name = std::env::var("HAMTERM_AUDIO_OUT").unwrap_or_default();
        let mut a = CpalAudio::open(&name, &out_name, AudioChannel::Mono).expect("öffnen");
        println!("Rate: {} Hz", a.sample_rate());
        let mut got = Vec::new();
        let t0 = Instant::now();
        while t0.elapsed() < Duration::from_secs(1) {
            a.read(&mut got, Duration::from_millis(10)).expect("lesen");
        }
        let peak = got.iter().fold(0.0f32, |m, v| m.max(v.abs()));
        println!(
            "1 s gelesen: {} Werte, Spitze {:.4} ({:.1} dBFS), Eingangslatenz {:?}",
            got.len(),
            peak,
            20.0 * peak.max(1e-10).log10(),
            a.input_latency()
        );
        // 100 ms Stille ausgeben (nichts Hörbares) und warten, bis sie
        // ausgegeben ist.
        let silence = vec![0.0f32; a.sample_rate() as usize / 10];
        a.write(&silence).expect("schreiben");
        let t0 = Instant::now();
        while !a.pending_output().is_zero() {
            assert!(t0.elapsed() < Duration::from_secs(2), "Ausgabe endet nicht");
            a.read(&mut Vec::new(), Duration::from_millis(10))
                .expect("lesen");
        }
        println!(
            "Ausgabe nach {:?} fertig, Mindestvorlauf {:?}",
            t0.elapsed(),
            a.min_write_lead()
        );
    }
}
