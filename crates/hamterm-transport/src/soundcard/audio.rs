//! Tongerät: Schnittstelle des Port-Threads zur Soundkarte und eine
//! simulierte Funkstrecke für Tests ohne Hardware.

use std::collections::VecDeque;
use std::io;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use super::ptt::Ptt;

/// Ein geöffnetes Tongerät (Eingang und Ausgang, mono f32 −1…1).
pub trait AudioIo: Send {
    fn sample_rate(&self) -> u32;
    /// Nimmt verfügbare Eingangswerte (mono f32), blockiert höchstens `timeout`.
    fn read(&mut self, out: &mut Vec<f32>, timeout: Duration) -> io::Result<()>;
    /// Hängt Tonwerte an die Ausgabe.
    fn write(&mut self, samples: &[f32]) -> io::Result<()>;
    /// Zeit, bis alles Geschriebene hörbar ausgegeben ist (inkl. Gerätelatenz).
    fn pending_output(&self) -> Duration;
    /// Vom Gerät gemeldete Eingangslatenz (Aufnahme bis Lieferung), falls bekannt.
    fn input_latency(&self) -> Option<Duration> {
        None
    }
    /// Mindestvorlauf beim Schreiben: Holt das Gerät die Ausgabe in großen
    /// Blöcken ab, muss mindestens ein Block (plus Reserve) bereitliegen,
    /// sonst entstehen Lücken mitten im Rahmen. Vorgabe: keine Anforderung.
    fn min_write_lead(&self) -> Duration {
        Duration::ZERO
    }
}

/// Öffnet das Tongerät (bei jedem Wiederaufbau erneut aufgerufen).
pub type AudioOpener = Box<dyn Fn() -> io::Result<Box<dyn AudioIo>> + Send>;
/// Öffnet die PTT-Steuerung (bei jedem Wiederaufbau erneut aufgerufen).
pub type PttOpener = Box<dyn Fn() -> io::Result<Box<dyn Ptt>> + Send>;

/// Obergrenze des Ungelesenen je Leitung; Älteres wird verworfen.
const HEARD_CAP_SECS: usize = 5;

/// Eine Richtung der simulierten Strecke: Was geschrieben wird, wird in
/// Echtzeit „abgespielt“ und steht danach dem Leser zur Verfügung. Ohne
/// geschriebene Werte läuft Stille.
#[derive(Debug)]
struct Line {
    rate: u32,
    start: Instant,
    /// Bisher abgespielte Abtastwerte (inkl. Stille).
    played: u64,
    /// Geschrieben, noch nicht abgespielt.
    queue: VecDeque<f32>,
    /// Abgespielt, noch nicht gelesen.
    heard: VecDeque<f32>,
}

impl Line {
    fn new(rate: u32, start: Instant) -> Arc<Mutex<Self>> {
        Arc::new(Mutex::new(Self {
            rate,
            start,
            played: 0,
            queue: VecDeque::new(),
            heard: VecDeque::new(),
        }))
    }

    fn advance(&mut self, now: Instant) {
        let target =
            (now.saturating_duration_since(self.start).as_secs_f64() * f64::from(self.rate)) as u64;
        let n = target.saturating_sub(self.played);
        self.played += n;
        for _ in 0..n {
            let v = self.queue.pop_front().unwrap_or(0.0);
            self.heard.push_back(v);
        }
        let cap = self.rate as usize * HEARD_CAP_SECS;
        if self.heard.len() > cap {
            let excess = self.heard.len() - cap;
            self.heard.drain(..excess);
        }
    }
}

fn lock(line: &Mutex<Line>) -> std::sync::MutexGuard<'_, Line> {
    line.lock().unwrap_or_else(|e| e.into_inner())
}

/// Ein Ende der simulierten Funkstrecke (siehe [`sim_air`]). Klone teilen
/// die Strecke; so kann ein Öffner nach einem Fehler „dasselbe Gerät“ liefern.
#[derive(Clone, Debug)]
pub struct SimAudio {
    rate: u32,
    /// Eingang: Summe dieser Leitungen.
    inputs: Vec<Arc<Mutex<Line>>>,
    /// Ausgang: geht auf alle diese Leitungen.
    outputs: Vec<Arc<Mutex<Line>>>,
}

/// Simulierte Funkstrecke: was ein Ende schreibt, liest das andere (gleiche Rate), in Echtzeit getaktet.
pub fn sim_air(rate: u32) -> (SimAudio, SimAudio) {
    let start = Instant::now();
    let ab = Line::new(rate, start);
    let ba = Line::new(rate, start);
    (
        SimAudio {
            rate,
            inputs: vec![ba.clone()],
            outputs: vec![ab.clone()],
        },
        SimAudio {
            rate,
            inputs: vec![ab],
            outputs: vec![ba],
        },
    )
}

/// Simulierte Funkstrecke mit `n` Stationen: Jede hört alle anderen (die
/// Signale addieren sich), nicht aber sich selbst.
pub fn sim_air_shared(rate: u32, n: usize) -> Vec<SimAudio> {
    let start = Instant::now();
    // lines[i][j]: von Station i zu Station j (i ≠ j).
    let lines: Vec<Vec<Arc<Mutex<Line>>>> = (0..n)
        .map(|_| (0..n).map(|_| Line::new(rate, start)).collect())
        .collect();
    (0..n)
        .map(|i| SimAudio {
            rate,
            inputs: (0..n)
                .filter(|&j| j != i)
                .map(|j| lines[j][i].clone())
                .collect(),
            outputs: (0..n)
                .filter(|&j| j != i)
                .map(|j| lines[i][j].clone())
                .collect(),
        })
        .collect()
}

/// Wie [`sim_air`], aber das erste Ende hört zusätzlich die eigene Ausgabe
/// (Rückkopplung, z. B. Funkgerät mit Mithörton).
pub fn sim_air_loopback(rate: u32) -> (SimAudio, SimAudio) {
    let start = Instant::now();
    let ab = Line::new(rate, start);
    let ba = Line::new(rate, start);
    let aa = Line::new(rate, start);
    (
        SimAudio {
            rate,
            inputs: vec![ba.clone(), aa.clone()],
            outputs: vec![ab.clone(), aa],
        },
        SimAudio {
            rate,
            inputs: vec![ab],
            outputs: vec![ba],
        },
    )
}

impl AudioIo for SimAudio {
    fn sample_rate(&self) -> u32 {
        self.rate
    }

    fn read(&mut self, out: &mut Vec<f32>, timeout: Duration) -> io::Result<()> {
        // Mindestens 5 ms abwarten (wie ein Gerät, das blockweise liefert).
        let min = (self.rate as usize / 200).max(1);
        let deadline = Instant::now() + timeout;
        loop {
            let now = Instant::now();
            let avail = self
                .inputs
                .iter()
                .map(|l| {
                    let mut l = lock(l);
                    l.advance(now);
                    l.heard.len()
                })
                .min()
                .unwrap_or(0);
            if avail >= min || now >= deadline {
                let base = out.len();
                out.resize(base + avail, 0.0);
                for l in &self.inputs {
                    let mut l = lock(l);
                    for (o, v) in out[base..].iter_mut().zip(l.heard.drain(..avail)) {
                        *o += v;
                    }
                }
                return Ok(());
            }
            std::thread::sleep(Duration::from_millis(2).min(deadline - now));
        }
    }

    fn write(&mut self, samples: &[f32]) -> io::Result<()> {
        let now = Instant::now();
        for l in &self.outputs {
            let mut l = lock(l);
            // Erst die bisherige Stille abspielen, dann anhängen.
            l.advance(now);
            l.queue.extend(samples);
        }
        Ok(())
    }

    fn pending_output(&self) -> Duration {
        let now = Instant::now();
        let most = self
            .outputs
            .iter()
            .map(|l| {
                let mut l = lock(l);
                l.advance(now);
                l.queue.len()
            })
            .max()
            .unwrap_or(0);
        Duration::from_secs_f64(most as f64 / f64::from(self.rate))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn written_samples_arrive_at_other_end_in_real_time() {
        let (mut a, mut b) = sim_air(8000);
        a.write(&[0.5; 800]).unwrap(); // 100 ms
        assert!(a.pending_output() > Duration::from_millis(80));
        let mut got = Vec::new();
        let t0 = Instant::now();
        while t0.elapsed() < Duration::from_millis(200) {
            b.read(&mut got, Duration::from_millis(10)).unwrap();
        }
        assert_eq!(a.pending_output(), Duration::ZERO);
        assert_eq!(got.iter().filter(|v| **v == 0.5).count(), 800);
        // Echtzeit: etwa 200 ms Werte (Stille eingeschlossen).
        assert!((1500..=1700).contains(&got.len()), "{}", got.len());
    }

    #[test]
    fn loopback_hears_own_output() {
        let (mut a, _b) = sim_air_loopback(8000);
        a.write(&[0.25; 80]).unwrap();
        std::thread::sleep(Duration::from_millis(30));
        let mut got = Vec::new();
        a.read(&mut got, Duration::ZERO).unwrap();
        assert_eq!(got.iter().filter(|v| **v == 0.25).count(), 80);
    }
}
