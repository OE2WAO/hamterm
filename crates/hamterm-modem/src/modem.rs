//! Gemeinsame Schnittstellen der Modems.

use crate::afsk_rx::AfskRx;
use crate::afsk_tx::AfskModulator;
use crate::fsk_rx::FskRx;
use crate::fsk_tx::FskModulator;

/// Ein empfangener Rahmen.
#[derive(Clone, Debug, PartialEq)]
pub struct RxFrame {
    /// Rahmen ohne FCS.
    pub data: Vec<u8>,
    /// Signalqualität 0–100.
    pub quality: u8,
    /// Eingangspegel am Rahmenende (Spitze, dBFS, ≤ 0), wie `V` bei afskmodem.
    pub level_dbfs: f32,
    /// Gemessene TXDelay der Gegenstation in ms (sauberer Vorlauf vor dem
    /// ersten Rahmenbyte, wie `T` bei afskmodem); nur beim ersten Rahmen eines
    /// Sendedurchgangs, sonst `None`.
    pub txdelay_ms: Option<u16>,
}

/// Zähler der Fehlerkorrektur FX.25 seit dem Start.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Fx25Stats {
    /// Mit FX.25 gesendete Rahmen, die ankamen (auch die geretteten).
    pub frames: u64,
    /// Davon nur dank der Fehlerkorrektur lesbar.
    pub rescued: u64,
}

/// Empfänger: Tonwerte rein, Rahmen raus.
pub trait Demodulator: Send {
    fn process(&mut self, samples: &[f32], out: &mut Vec<RxFrame>);
    /// Trägererkennung (Signal auf dem Kanal).
    fn dcd(&self) -> bool;
    /// Rahmen mit falscher Prüfsumme seit dem Start, gezählt nur bei erkanntem
    /// Signal (DCD): Rauschen ergibt sonst laufend Scheinrahmen.
    fn bad_frames(&self) -> u64;
    fn fx25_stats(&self) -> Fx25Stats;
    fn reset(&mut self);
}

/// Sender: Rahmen rein, Tonwerte raus.
pub trait Modulator: Send {
    /// Ein Sendedurchgang: TXDelay-Flags, Frames (ohne FCS) mit je einem Flag dazwischen, TXTail-Flags.
    fn modulate(&mut self, frames: &[Vec<u8>], txdelay_ms: u16, txtail_ms: u16) -> Vec<f32>;
    /// Prüfbyte je Rahmen beim Senden (FX.25): 16, 32, 64 oder 0 (aus).
    fn set_fx25(&mut self, check: u8);
    /// Spitzenpegel (0.0–1.0) ab dem nächsten Sendedurchgang.
    fn set_level(&mut self, level: f32);
}

/// Verfahren eines Modems.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ModemMode {
    /// Tonumtastung: Mark = Mitte − Shift/2, Space = Mitte + Shift/2.
    Afsk { mid_hz: u32, shift_hz: u32 },
    /// Direkte Frequenzumtastung (Basisband), wahlweise mit G3RUH-Scrambler.
    Fsk { scrambler: bool },
}

/// Kennwerte eines Modems.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ModemParams {
    pub mode: ModemMode,
    pub baud: u32,
}

impl ModemParams {
    /// AFSK 1200 Bd (Bell 202): Mitte 1700 Hz, Shift 1000 Hz (Töne 1200/2200 Hz).
    pub const AFSK1200: ModemParams = ModemParams {
        mode: ModemMode::Afsk {
            mid_hz: 1700,
            shift_hz: 1000,
        },
        baud: 1200,
    };
}

/// Erzeugt Sender und Empfänger für die Abtastrate `sample_rate`;
/// `tx_level` (0.0–1.0) ist die Sendeamplitude.
pub fn new_modem(
    params: ModemParams,
    sample_rate: u32,
    tx_level: f32,
) -> (Box<dyn Modulator>, Box<dyn Demodulator>) {
    match params.mode {
        ModemMode::Afsk { mid_hz, shift_hz } => (
            Box::new(AfskModulator::new(
                sample_rate,
                tx_level,
                params.baud,
                mid_hz,
                shift_hz,
            )),
            Box::new(AfskRx::new(sample_rate, params.baud, mid_hz, shift_hz)),
        ),
        ModemMode::Fsk { scrambler } => (
            Box::new(FskModulator::new(
                sample_rate,
                tx_level,
                params.baud,
                scrambler,
            )),
            Box::new(FskRx::new(sample_rate, params.baud, scrambler)),
        ),
    }
}
