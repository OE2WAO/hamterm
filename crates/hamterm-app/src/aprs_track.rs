//! Verlauf von Höhe, Geschwindigkeit und Messwerten einer APRS-Station oder
//! eines Objekts aus den gespeicherten Frames (Diagramme auf der Karte).

use hamterm_aprs::geo::distance_km;
use hamterm_aprs::parse::Body;
use hamterm_aprs::stations::{DUP_LOOKBACK_MS, MAX_SPEED_KMH, NET_PORT, OBJECT_KEY_PREFIX};
use hamterm_aprs::telemetry::{from_comment, Telemetry};
use hamterm_aprs::{PosReport, Position};
use serde::Serialize;

use crate::engine::decode_aprs_row;
use crate::store::aprs::AprsFrameRow;

/// Zeitraum des Verlaufs (ms).
pub const TRACK_HISTORY_MS: i64 = 24 * 3_600_000;
/// Gleiche Meldungen in kürzerem Abstand sind Kopien anderer Empfänger.
const COPY_MS: i64 = 30_000;
/// So weit darf die Zeitangabe der Bake vom Empfang abweichen (falsch
/// gestellte Uhr), sonst zählt die Empfangszeit.
const CLOCK_MS: i64 = 10 * 60_000;
/// Mindestabstand der Höhen für eine berechnete Steigrate.
const CLIMB_MIN_MS: i64 = 30_000;
const CLIMB_MAX_MS: i64 = 10 * 60_000;
/// Ab diesem Höhenunterschied (m) wird eine Steigrate berechnet; bei einem
/// Auto wäre sie nur Rauschen.
const CLIMB_RANGE_M: i32 = 300;
/// Sprung der Höhe (m) nach oben und zurück, der als Fehler gilt.
const ALT_SPIKE_M: i32 = 300;

/// Liegt die niedrigste andere Höhe (m) darüber, ist eine gemeldete 0 keine.
const ZERO_ALT_M: i32 = 100;

/// Eine Bake mit Zeit und allen Werten, die sie enthielt.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct TrackSample {
    pub ts_ms: i64,
    pub pos: Position,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub alt_m: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub speed_kmh: Option<f32>,
    /// Steigrate (m/s): gemeldet, sonst aus der Höhe berechnet.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub climb_ms: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub press_hpa: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub temp_c: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hum_pct: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub volt: Option<f32>,
    /// Kanäle der Kurzform-Telemetrie (Rohwerte).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub analog: Vec<u16>,
}

impl TrackSample {
    fn same_values(&self, o: &TrackSample) -> bool {
        TrackSample {
            ts_ms: o.ts_ms,
            ..self.clone()
        } == *o
    }

    /// Ergänzt fehlende Werte aus einer zweiten Meldung derselben Bake.
    fn fill(&mut self, o: TrackSample) {
        self.alt_m = self.alt_m.or(o.alt_m);
        self.speed_kmh = self.speed_kmh.or(o.speed_kmh);
        self.climb_ms = self.climb_ms.or(o.climb_ms);
        self.press_hpa = self.press_hpa.or(o.press_hpa);
        self.temp_c = self.temp_c.or(o.temp_c);
        self.hum_pct = self.hum_pct.or(o.hum_pct);
        self.volt = self.volt.or(o.volt);
        if self.analog.is_empty() {
            self.analog = o.analog;
        }
    }
}

/// Zeitangabe `HHMMSSh` (UTC) der Bake, möglichst nahe an `rx_ms`.
fn reported_ms(stamp: Option<&str>, rx_ms: i64) -> Option<i64> {
    const DAY: i64 = 86_400_000;
    let d = stamp?.strip_suffix('h')?;
    if d.len() != 6 || !d.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let n: i64 = d.parse().ok()?;
    let (h, m, s) = (n / 10_000, n / 100 % 100, n % 100);
    if h > 23 || m > 59 || s > 59 {
        return None;
    }
    let of_day = (h * 3600 + m * 60 + s) * 1000;
    // Um Mitternacht liegt die Bake noch am Vortag.
    let diff = (of_day - rx_ms).rem_euclid(DAY);
    let diff = if diff > DAY / 2 { diff - DAY } else { diff };
    (diff.abs() <= CLOCK_MS).then_some(rx_ms + diff)
}

/// Bake der Station bzw. des Objekts `key` in dieser Zeile.
fn report(row: &AprsFrameRow, key: &str, object: Option<&str>) -> Option<PosReport> {
    let pkt = decode_aprs_row(row)?;
    match (pkt.body, object) {
        (Body::Position(r), None) if pkt.src == key => Some(r),
        (Body::Weather { pos, .. }, None) if pkt.src == key => pos,
        (Body::Object { name, report, .. } | Body::Item { name, report, .. }, Some(o))
            if name == o =>
        {
            Some(report)
        }
        _ => None,
    }
}

/// Verlauf der Station `key` (Rufzeichen oder `obj:<Name>`) aus `rows`, nach
/// Zeit geordnet, ohne Mehrfachmeldungen und einzelne Ausreißer.
pub fn track_history(rows: &[AprsFrameRow], key: &str) -> Vec<TrackSample> {
    let object = key.strip_prefix(OBJECT_KEY_PREFIX);
    let needle = object.unwrap_or(key).as_bytes();
    // Zeitangabe der Bake (falls vorhanden) und ihre Werte.
    let mut all: Vec<(Option<i64>, TrackSample)> = Vec::new();
    for row in rows {
        // NET-Zeilen sind Text: ohne den Namen darin gar nicht erst zerlegen.
        if row.port == NET_PORT
            && !needle.is_empty()
            && !row.raw.windows(needle.len()).any(|w| w == needle)
        {
            continue;
        }
        let Some(r) = report(row, key, object) else {
            continue;
        };
        if r.pos.lat == 0.0 && r.pos.lon == 0.0 {
            continue;
        }
        let stamp = reported_ms(r.timestamp.as_deref(), row.ts_ms);
        let Telemetry {
            climb_ms,
            press_hpa,
            temp_c,
            hum_pct,
            volt,
            analog,
        } = from_comment(&r.comment);
        let sample = TrackSample {
            ts_ms: stamp.unwrap_or(row.ts_ms),
            pos: r.pos,
            alt_m: r.altitude_m,
            speed_kmh: r.speed_kmh,
            climb_ms,
            press_hpa,
            temp_c,
            hum_pct,
            volt,
            analog,
        };
        all.push((stamp, sample));
    }
    all.sort_by_key(|(_, s)| s.ts_ms);
    let mut out = without_jumps(merged(all));
    without_zero_alt(&mut out);
    without_alt_spikes(&mut out);
    add_climb(&mut out);
    out
}

/// Fasst Meldungen derselben Bake zusammen: gleiche Zeitangabe, gleicher Inhalt
/// kurz danach oder verspätet wiederholt.
fn merged(all: Vec<(Option<i64>, TrackSample)>) -> Vec<TrackSample> {
    let mut out: Vec<TrackSample> = Vec::new();
    let mut last_stamp = None;
    for (stamp, s) in all {
        if stamp.is_some() && stamp == last_stamp {
            if let Some(l) = out.last_mut() {
                l.fill(s);
            }
            continue;
        }
        let n = out.len();
        let known = out
            .iter()
            .enumerate()
            .rev()
            .take_while(|(_, k)| s.ts_ms - k.ts_ms <= DUP_LOOKBACK_MS)
            .find(|(_, k)| k.same_values(&s))
            .map(|(i, k)| (i, s.ts_ms - k.ts_ms));
        match known {
            // Dieselbe Meldung direkt danach: Die Station steht wirklich noch dort.
            Some((i, dt)) if i + 1 == n && dt >= COPY_MS => {}
            Some(_) => continue,
            None => {}
        }
        last_stamp = stamp;
        out.push(s);
    }
    out
}

/// Weg zwischen zwei Baken möglich (mindestens 1 s gerechnet)?
fn reachable(a: &TrackSample, b: &TrackSample) -> bool {
    let h = ((b.ts_ms - a.ts_ms) as f64 / 1000.0).max(1.0) / 3600.0;
    distance_km(a.pos, b.pos) / h <= MAX_SPEED_KMH
}

/// Entfernt einzelne Baken, die weitab liegen, wenn davor und danach zusammenpassen.
fn without_jumps(all: Vec<TrackSample>) -> Vec<TrackSample> {
    let mut out: Vec<TrackSample> = Vec::with_capacity(all.len());
    for (i, s) in all.iter().enumerate() {
        if let (Some(prev), Some(next)) = (out.last(), all.get(i + 1)) {
            if !reachable(prev, s) && !reachable(s, next) && reachable(prev, next) {
                continue;
            }
        }
        out.push(s.clone());
    }
    out
}

/// Höhe 0 heißt bei vielen Trackern „kein Satellitenempfang“: Sie zählt nur,
/// wenn die Station auch sonst so tief unten ist.
fn without_zero_alt(all: &mut [TrackSample]) {
    let lowest = all.iter().filter_map(|s| s.alt_m).filter(|a| *a != 0).min();
    if lowest.is_some_and(|a| a > ZERO_ALT_M) {
        for s in all.iter_mut().filter(|s| s.alt_m == Some(0)) {
            s.alt_m = None;
        }
    }
}

/// Löscht einzelne Höhen, die weit über oder unter beiden Nachbarn liegen.
fn without_alt_spikes(all: &mut [TrackSample]) {
    let alts: Vec<(usize, i32)> = all
        .iter()
        .enumerate()
        .filter_map(|(i, s)| Some((i, s.alt_m?)))
        .collect();
    for w in alts.windows(3) {
        let [(_, a), (i, b), (_, c)] = [w[0], w[1], w[2]];
        let (up, down) = (b - a, b - c);
        let least = up.abs().min(down.abs());
        if up.signum() == down.signum() && least > ALT_SPIKE_M && (c - a).abs() < least / 2 {
            all[i].alt_m = None;
        }
    }
}

/// Berechnet fehlende Steigraten aus der Höhe.
fn add_climb(all: &mut [TrackSample]) {
    if all.iter().any(|s| s.climb_ms.is_some()) {
        return;
    }
    let alts: Vec<(usize, i64, i32)> = all
        .iter()
        .enumerate()
        .filter_map(|(i, s)| Some((i, s.ts_ms, s.alt_m?)))
        .collect();
    let range = |f: fn(i32, i32) -> i32| alts.iter().map(|a| a.2).reduce(f);
    let (Some(min), Some(max)) = (range(i32::min), range(i32::max)) else {
        return;
    };
    if max - min < CLIMB_RANGE_M {
        return;
    }
    for (n, (i, ts, alt)) in alts.iter().enumerate() {
        let from = alts[..n].iter().rev().find(|a| ts - a.1 >= CLIMB_MIN_MS);
        if let Some((_, t0, a0)) = from.filter(|a| ts - a.1 <= CLIMB_MAX_MS) {
            all[*i].climb_ms = Some((alt - a0) as f32 * 1000.0 / (ts - t0) as f32);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 2026-12-31 12:00:00 UTC.
    const NOON: i64 = 1_798_718_400_000;

    fn net(ts: i64, line: &str) -> AprsFrameRow {
        AprsFrameRow {
            ts_ms: ts,
            port: NET_PORT,
            raw: line.as_bytes().to_vec(),
        }
    }

    /// Sonde, gemeldet von `by`; Höhe in Fuß.
    fn sonde(rx: i64, by: &str, hms: &str, lat: &str, ft: u32, text: &str) -> AprsFrameRow {
        net(
            rx,
            &format!("{by}>APRS,TCPIP*:;X1234567 *{hms}h{lat}N/01144.69EO106/035/A={ft:06}{text}"),
        )
    }

    #[test]
    fn values_of_station_and_object() {
        let rows = vec![
            net(
                1000,
                "OE0AAA-9>APRS,TCPIP*:!4748.10N/01302.69E>090/036/A=001640 U=12.6V",
            ),
            net(2000, "OE0AAA-9>APRS,TCPIP*:>Status"),
            net(
                3000,
                "OE0BBB-9>APRS,TCPIP*:!4748.10N/01302.69E>090/010/A=009999",
            ),
            sonde(
                NOON,
                "OE0XBB",
                "120000",
                "4814.42",
                15781,
                "!wvU!Clb=4.9m/s p=558.9hPa t=-15.5C h=27.6%",
            ),
        ];
        let s = track_history(&rows, "OE0AAA-9");
        assert_eq!(s.len(), 1);
        assert_eq!(
            (s[0].ts_ms, s[0].alt_m, s[0].volt),
            (1000, Some(500), Some(12.6))
        );
        assert!((s[0].speed_kmh.unwrap() - 66.7).abs() < 0.1);
        let o = track_history(&rows, "obj:X1234567");
        assert_eq!(o.len(), 1);
        assert_eq!((o[0].alt_m, o[0].climb_ms), (Some(4810), Some(4.9)));
        assert_eq!(
            (o[0].press_hpa, o[0].temp_c, o[0].hum_pct),
            (Some(558.9), Some(-15.5), Some(27.6))
        );
        assert!(track_history(&rows, "OE0NIX").is_empty());
    }

    /// Mehrere Empfänger melden dieselbe Sonde, der zweite verspätet: Es zählt
    /// die Zeit der Bake, jede nur einmal, Werte ergänzen sich.
    #[test]
    fn reports_of_several_receivers_are_merged() {
        let rows = vec![
            sonde(
                NOON + 1_000,
                "OE0AAA",
                "120000",
                "4814.42",
                15000,
                "Clb=5.0m/s",
            ),
            sonde(
                NOON + 21_000,
                "OE0AAA",
                "120020",
                "4814.52",
                15300,
                "Clb=5.0m/s",
            ),
            sonde(
                NOON + 23_000,
                "OE0BBB",
                "120000",
                "4814.42",
                15000,
                "Clb=5.0m/s t=-15.0C",
            ),
            sonde(
                NOON + 41_000,
                "OE0BBB",
                "120040",
                "4814.62",
                15600,
                "Clb=5.0m/s",
            ),
        ];
        let s = track_history(&rows, "obj:X1234567");
        assert_eq!(
            s.iter().map(|x| x.ts_ms - NOON).collect::<Vec<_>>(),
            vec![0, 20_000, 40_000]
        );
        assert_eq!(s[0].temp_c, Some(-15.0));
    }

    #[test]
    fn time_of_beacon() {
        assert_eq!(reported_ms(Some("120005h"), NOON), Some(NOON + 5000));
        assert_eq!(reported_ms(Some("115955h"), NOON), Some(NOON - 5000));
        // Kurz nach Mitternacht empfangen, davor gesendet.
        let midnight = NOON + 12 * 3_600_000;
        assert_eq!(
            reported_ms(Some("235959h"), midnight + 1000),
            Some(midnight - 1000)
        );
        // Falsch gehende Uhr, andere Formate, Unsinn.
        for s in [
            "100000h", "092345z", "256199h", "12h", "abcdefh", "12000äh", "",
        ] {
            assert_eq!(reported_ms(Some(s), NOON), None, "{s}");
        }
        assert_eq!(reported_ms(None, NOON), None);
    }

    /// Ohne Zeitangabe: Kopie und verspätete Wiederholung fallen weg, eine
    /// parkende Station bleibt im Verlauf.
    #[test]
    fn copies_and_late_repeats_are_dropped_parked_station_stays() {
        let at = |s: i64, lon: &str| {
            net(
                s * 1000,
                &format!("OE0AAA-9>APRS,TCPIP*:!4748.10N/013{lon}E>090/010"),
            )
        };
        let rows = vec![
            at(0, "02.00"),
            at(5, "02.00"),
            at(60, "03.00"),
            at(90, "02.00"),
            at(120, "04.00"),
            at(420, "04.00"),
        ];
        let s = track_history(&rows, "OE0AAA-9");
        assert_eq!(
            s.iter().map(|x| x.ts_ms / 1000).collect::<Vec<_>>(),
            vec![0, 60, 120, 420]
        );
    }

    #[test]
    fn single_outliers_are_removed() {
        let at = |m: i64, lat: &str, ft: u32| {
            net(
                m * 60_000,
                &format!("OE0AAA-9>APRS,TCPIP*:!{lat}N/01302.69E>090/036/A={ft:06}"),
            )
        };
        let rows = vec![
            at(0, "4748.10", 1600),
            at(1, "4748.20", 1700),
            // Falsche Höhe, Position stimmt.
            at(2, "4748.30", 60000),
            at(3, "4748.40", 1800),
            // Falsche Position: ganze Bake weg.
            at(4, "1048.50", 1800),
            at(5, "4748.60", 1900),
        ];
        let s = track_history(&rows, "OE0AAA-9");
        assert_eq!(
            s.iter()
                .map(|x| (x.ts_ms / 60_000, x.alt_m))
                .collect::<Vec<_>>(),
            vec![
                (0, Some(488)),
                (1, Some(518)),
                (2, None),
                (3, Some(549)),
                (5, Some(579))
            ]
        );
    }

    /// Viele Tracker melden ohne Satellitenempfang die Höhe 0.
    #[test]
    fn altitude_zero_without_fix_is_no_value() {
        let at = |m: i64, ft: u32| {
            net(
                m * 60_000,
                &format!("OE0AAA-9>APRS,TCPIP*:!4748.{m:02}N/01302.69E>090/036/A={ft:06}"),
            )
        };
        let alts = |rows: &[AprsFrameRow]| {
            track_history(rows, "OE0AAA-9")
                .iter()
                .map(|s| s.alt_m)
                .collect::<Vec<_>>()
        };
        let mountain = [at(10, 1600), at(11, 0), at(12, 0), at(13, 1640)];
        assert_eq!(alts(&mountain), vec![Some(488), None, None, Some(500)]);
        // Am Meer ist 0 eine richtige Höhe.
        assert_eq!(alts(&[at(10, 0), at(11, 33)]), vec![Some(0), Some(10)]);
    }

    /// Steigrate aus der Höhe, aber nur bei nennenswertem Höhenunterschied.
    #[test]
    fn climb_is_computed_when_missing() {
        let at = |s: i64, i: i64, ft: i64| {
            net(
                s * 1000,
                &format!("OE0AAA-11>APRS,TCPIP*:!4748.{i:02}N/01302.69EO090/036/A={ft:06}"),
            )
        };
        // 1000 ft je Minute = 5,08 m/s.
        let rows: Vec<_> = (0..5)
            .map(|i| at(i * 60, 10 + i, 1000 + i * 1000))
            .collect();
        let s = track_history(&rows, "OE0AAA-11");
        assert_eq!(s[0].climb_ms, None);
        assert!((s[4].climb_ms.unwrap() - 5.08).abs() < 0.05, "{:?}", s[4]);
        let flat: Vec<_> = (0..5).map(|i| at(i * 60, 10 + i, 1000 + i * 50)).collect();
        assert!(track_history(&flat, "OE0AAA-11")
            .iter()
            .all(|x| x.climb_ms.is_none()));
        // Lange Lücke: keine Steigrate über Stunden gemittelt.
        let gap = vec![at(0, 10, 1000), at(7200, 11, 9000)];
        assert!(track_history(&gap, "OE0AAA-11")
            .iter()
            .all(|x| x.climb_ms.is_none()));
    }
}
