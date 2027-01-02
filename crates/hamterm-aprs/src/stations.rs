//! Stationstabelle: zuletzt gehörte Stationen, Objekte und Items mit Spur.
//!
//! Nachbau des Verfahrens aus aprsmap/aprsdecode (dxlAPRS, Christian Rabler OE5DXL),
//! GPL-2.0-or-later.

use crate::geo::distance_km;
use crate::parse::{Body, Packet};
use crate::types::{PosReport, Position, Symbol};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Höchstzahl gespeicherter Spurpunkte je Station; ältere werden ausgedünnt.
pub const TRACK_MAX: usize = 500;
/// Größte plausible Geschwindigkeit zwischen zwei Spurpunkten.
pub const MAX_SPEED_KMH: f64 = 1000.0;
/// So weit zurück (ms) wird nach verzögert wiederholten Baken gesucht
/// (aprsmap „Filter delayed Waypoints“, 180 min).
pub const DUP_LOOKBACK_MS: i64 = 180 * 60_000;
/// Anzahl gespeicherter Rohpakete je Station.
const RAW_MAX: usize = 10;
/// Präfix der Schlüssel von Objekten und Items (eigener Namensraum, damit
/// ein Objekt „OE2ABC“ die Station OE2ABC nicht überschreibt).
pub const OBJECT_KEY_PREFIX: &str = "obj:";
/// Pseudo-Port für Pakete aus APRS-IS (NET).
pub const NET_PORT: u32 = u32::MAX;
/// So lange (ms) nach dem letzten Funkempfang gilt der Funkweg als maßgeblich.
pub const RF_PREFERRED_MS: i64 = 1_800_000;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type")]
pub enum Via {
    Direct,
    Digi {
        call: String,
    },
    ThirdParty,
    /// Über APRS-IS (NET) empfangen.
    Net,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type")]
pub enum StationKind {
    Station,
    Object { from: String },
    Item { from: String },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct TrackPoint {
    pub pos: Position,
    pub ms: i64,
    /// Verzögert wiederholte Bake (gleicher Inhalt schon früher gehört, wie
    /// DUPE in aprsmap); der Spurfilter der Karte blendet sie aus.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub dup: bool,
    /// Bewegungsdaten der Bake, um Wiederholungen zu erkennen.
    #[serde(skip)]
    motion: Motion,
    /// Rohframe der Bake wie in `Station::raw`; geht nicht an die
    /// Oberfläche (nur auf Anfrage, siehe `StationTable::track_frames`).
    #[serde(skip)]
    pub raw: String,
}

/// Kurs, Geschwindigkeit (km/h) und Höhe (m) einer Bake.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Motion {
    course: Option<u16>,
    speed: Option<f32>,
    alt: Option<i32>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Station {
    /// Eindeutiger Schlüssel: Rufzeichen, bei Objekten und Items
    /// `obj:<Name>`.
    pub key: String,
    /// Anzeigename: Rufzeichen bzw. Name des Objekts oder Items.
    pub name: String,
    pub kind: StationKind,
    pub symbol: Option<Symbol>,
    pub pos: Option<Position>,
    pub pos_implausible: bool,
    pub track: Vec<TrackPoint>,
    /// Zuletzt gemeldete Geschwindigkeit.
    #[serde(default)]
    pub speed_kmh: Option<f32>,
    pub last_ms: i64,
    pub port: u32,
    pub via: Via,
    pub path: String,
    pub comment: String,
    pub status: String,
    pub weather: Option<String>,
    /// Rohpakete, neueste zuerst, höchstens 10.
    pub raw: Vec<String>,
    /// Digipeater, der die eigene Bake zuletzt wiederholt hat.
    pub echo_by: Option<String>,
    /// Zeitpunkt des letzten Empfangs über Funk.
    #[serde(default)]
    pub last_rf_ms: Option<i64>,
    /// Zeitpunkt des letzten Empfangs über NET.
    #[serde(default)]
    pub last_net_ms: Option<i64>,
    /// Letzter unplausibler Punkt: stimmt der nächste Bericht mit ihm
    /// überein, beginnt die Spur neu (falscher alter Punkt).
    #[serde(skip)]
    jump: Option<TrackPoint>,
}

#[derive(Debug, Default)]
pub struct StationTable {
    stations: BTreeMap<String, Station>,
}

/// `true` für Sammelaliasse wie `WIDE2-1`, `TRACE3-3`, `RELAY`.
fn is_alias(call: &str) -> bool {
    let base = call.split('-').next().unwrap_or("").to_ascii_uppercase();
    if base == "WIDE" || base == "TRACE" || base == "RELAY" {
        return true;
    }
    for prefix in ["WIDE", "TRACE"] {
        if let Some(n) = base.strip_prefix(prefix) {
            if !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()) {
                return true;
            }
        }
    }
    false
}

fn compute_via(pkt: &Packet) -> Via {
    if pkt.third_party {
        return Via::ThirdParty;
    }
    let repeated: Vec<&str> = pkt
        .path
        .iter()
        .take_while(|h| !h.call.starts_with("qA"))
        .filter(|h| h.repeated)
        .map(|h| h.call.as_str())
        .collect();
    if let Some(c) = repeated.iter().rev().find(|c| !is_alias(c)) {
        return Via::Digi {
            call: (*c).to_string(),
        };
    }
    match repeated.last() {
        Some(c) => Via::Digi {
            call: (*c).to_string(),
        },
        None => Via::Direct,
    }
}

/// Wer hat das Paket über Funk gehört? Namentlich bekannte Digis (bis zum
/// letzten benutzten Eintrag, ohne Aliasse wie WIDE2-1) und bei NET-Paketen
/// (`net`) der Igate hinter dem q-Konstrukt; der Igate `None` steht für den
/// eigenen Empfänger. `None` insgesamt, wenn das Paket nicht über Funk kam
/// (TCPIP, Fremdpaket) oder der Weg fehlt.
pub fn heard_by(pkt: &Packet, net: bool) -> Option<(Vec<String>, Option<String>)> {
    if pkt.third_party {
        return None;
    }
    let q = pkt.path.iter().position(|h| h.call.starts_with("qA"));
    let hops = &pkt.path[..q.unwrap_or(pkt.path.len())];
    if hops
        .iter()
        .any(|h| h.call.starts_with("TCPIP") || h.call.starts_with("TCPXX"))
    {
        return None;
    }
    let gate = if net {
        let g = &pkt.path.get(q? + 1)?.call;
        if *g == pkt.src {
            return None;
        }
        Some(g.clone())
    } else {
        None
    };
    // Im TNC2-Format trägt nur der letzte benutzte Digi den Stern.
    let used = hops.iter().rposition(|h| h.repeated).map_or(0, |i| i + 1);
    let mut digis: Vec<String> = hops[..used]
        .iter()
        .filter(|h| !is_alias(&h.call))
        .map(|h| h.call.clone())
        .collect();
    // Der letzte Digi kann zugleich der Igate sein.
    if digis.last() == gate.as_ref() {
        digis.pop();
    }
    Some((digis, gate))
}

/// Funkempfang `last_rf` liegt höchstens `RF_PREFERRED_MS` zurück?
fn rf_within(last_rf: Option<i64>, now_ms: i64) -> bool {
    last_rf.is_some_and(|t| now_ms - t < RF_PREFERRED_MS)
}

fn path_string(pkt: &Packet) -> String {
    let parts: Vec<String> = pkt
        .path
        .iter()
        .map(|h| {
            if h.repeated {
                format!("{}*", h.call)
            } else {
                h.call.clone()
            }
        })
        .collect();
    parts.join(",")
}

/// Weg von `a` nach `b` mit höchstens `MAX_SPEED_KMH` möglich? Gerechnet
/// wird mit mindestens 1 s: Mehrere Empfänger melden dasselbe Objekt oft
/// fast gleichzeitig.
fn plausible(a: &TrackPoint, b: &TrackPoint) -> bool {
    let dt_s = ((b.ms - a.ms) as f64 / 1000.0).max(1.0);
    distance_km(a.pos, b.pos) / dt_s * 3600.0 <= MAX_SPEED_KMH
}

impl Station {
    fn new(key: &str, name: &str, now_ms: i64) -> Self {
        Self {
            key: key.to_string(),
            name: name.to_string(),
            kind: StationKind::Station,
            symbol: None,
            pos: None,
            pos_implausible: false,
            track: Vec::new(),
            speed_kmh: None,
            last_ms: now_ms,
            port: 0,
            via: Via::Direct,
            path: String::new(),
            comment: String::new(),
            status: String::new(),
            weather: None,
            raw: Vec::new(),
            echo_by: None,
            last_rf_ms: None,
            last_net_ms: None,
            jump: None,
        }
    }

    /// Neue Position übernehmen; Spur nur bei geänderter, plausibler
    /// Position. 0/0 gilt als ungültig und wird ignoriert. Zwei
    /// aufeinanderfolgende Berichte, die untereinander stimmig, aber zur Spur
    /// unplausibel sind, beginnen eine neue Spur (der alte Punkt war falsch).
    ///
    /// Eine verzögert wiederholte Bake (gleiche Position und Bewegungsdaten
    /// wie ein früherer, aber keiner der beiden letzten Punkte) kommt als
    /// `dup` in die Spur und versetzt die Station nicht. Meldet die Station
    /// dieselbe Position gleich noch einmal, ist sie wirklich dort.
    ///
    /// Liefert die Zeit des sichtbaren (nicht `dup`) Spurpunkts, der für
    /// diesen Bericht steht: des neuen oder bei unveränderter Position des
    /// vorhandenen. `None` bei 0/0, unplausiblem Sprung und verzögert
    /// wiederholter Bake.
    fn set_position(
        &mut self,
        pos: Position,
        motion: Motion,
        raw: &str,
        now_ms: i64,
    ) -> Option<i64> {
        if pos.lat == 0.0 && pos.lon == 0.0 {
            return None;
        }
        let point = TrackPoint {
            pos,
            ms: now_ms,
            dup: false,
            motion,
            raw: raw.to_string(),
        };
        if let Some(p) = self.track.last_mut().filter(|p| p.dup && p.pos == pos) {
            p.dup = false;
            let ms = p.ms;
            self.pos = Some(pos);
            self.pos_implausible = false;
            self.jump = None;
            return Some(ms);
        }
        if self.is_delayed(&point) {
            self.push_point(TrackPoint { dup: true, ..point });
            return None;
        }
        self.pos = Some(pos);
        let Some(last) = self.track.iter().rev().find(|p| !p.dup) else {
            self.track.push(point);
            self.pos_implausible = false;
            self.jump = None;
            return Some(now_ms);
        };
        if last.pos == pos {
            let ms = last.ms;
            self.pos_implausible = false;
            self.jump = None;
            return Some(ms);
        }
        if plausible(last, &point) {
            self.pos_implausible = false;
            self.jump = None;
            self.push_point(point);
            return Some(now_ms);
        }
        match self.jump.take() {
            // Gleiche Position zählt als stimmig (auch unter 1 s Abstand).
            Some(prev) if prev.pos == pos => {
                let ms = prev.ms;
                self.track = vec![prev];
                self.pos_implausible = false;
                Some(ms)
            }
            Some(prev) if plausible(&prev, &point) => {
                self.track = vec![prev, point];
                self.pos_implausible = false;
                Some(now_ms)
            }
            _ => {
                self.jump = Some(point);
                self.pos_implausible = true;
                None
            }
        }
    }

    fn push_point(&mut self, point: TrackPoint) {
        self.track.push(point);
        if self.track.len() > TRACK_MAX {
            // Statt den Anfang zu verlieren: im älteren Teil den Punkt weglassen,
            // dessen Nachbarn zeitlich am nächsten beisammen liegen. So wird
            // er gleichmäßig gröber, das letzte Viertel bleibt vollständig.
            let old = self.track.len() - TRACK_MAX / 4;
            if let Some(i) = (1..old).min_by_key(|&i| self.track[i + 1].ms - self.track[i - 1].ms) {
                self.track.remove(i);
            }
        }
    }

    /// Gleiche Bake wie ein früherer Punkt, inzwischen aber woanders gewesen?
    fn is_delayed(&self, point: &TrackPoint) -> bool {
        let Some(older) = self.track.len().checked_sub(2) else {
            return false;
        };
        if self.track[older..].iter().any(|p| p.pos == point.pos) {
            return false;
        }
        self.track[..older]
            .iter()
            .rev()
            .take_while(|p| point.ms - p.ms < DUP_LOOKBACK_MS)
            .any(|p| p.pos == point.pos && p.motion == point.motion)
    }

    fn apply_report(&mut self, r: &PosReport, raw: &str, now_ms: i64) -> Option<i64> {
        self.symbol = Some(r.symbol);
        self.comment = r.comment.clone();
        self.speed_kmh = r.speed_kmh;
        let motion = Motion {
            course: r.course,
            speed: r.speed_kmh,
            alt: r.altitude_m,
        };
        self.set_position(r.pos, motion, raw, now_ms)
    }
}

impl StationTable {
    pub fn new() -> Self {
        Self::default()
    }

    /// Objekt bzw. Item löschen; nur der Urheber darf das. Liefert den
    /// Schlüssel, wenn etwas entfernt wurde.
    fn kill(&mut self, key: &str, src: &str) -> Vec<String> {
        let by_owner = self.stations.get(key).is_some_and(|s| match &s.kind {
            StationKind::Object { from } | StationKind::Item { from } => from == src,
            StationKind::Station => false,
        });
        if by_owner {
            self.stations.remove(key);
            vec![key.to_string()]
        } else {
            Vec::new()
        }
    }

    /// Paket einarbeiten; liefert die geänderten Schlüssel (gelöschte Objekte inklusive).
    /// Objekte und Items stehen unter `obj:<Name>`; löschen darf sie nur ihr Urheber.
    pub fn apply(&mut self, pkt: &Packet, port: u32, now_ms: i64) -> Vec<String> {
        self.apply_with_point(pkt, port, now_ms).0
    }

    /// Wie `apply`; zusätzlich Schlüssel und Zeit des sichtbaren Spurpunkts,
    /// der für die Position dieses Pakets steht (siehe `set_position`).
    pub fn apply_with_point(
        &mut self,
        pkt: &Packet,
        port: u32,
        now_ms: i64,
    ) -> (Vec<String>, Option<(String, i64)>) {
        let (key, name, kind) = match &pkt.body {
            Body::Object { name, alive, .. } | Body::Item { name, alive, .. } => {
                let key = format!("{OBJECT_KEY_PREFIX}{name}");
                if !alive {
                    return (self.kill(&key, &pkt.src), None);
                }
                let from = pkt.src.clone();
                let kind = if matches!(pkt.body, Body::Object { .. }) {
                    StationKind::Object { from }
                } else {
                    StationKind::Item { from }
                };
                (key, name.clone(), kind)
            }
            _ => (pkt.src.clone(), pkt.src.clone(), StationKind::Station),
        };
        let st = self
            .stations
            .entry(key.clone())
            .or_insert_with(|| Station::new(&key, &name, now_ms));
        st.kind = kind;
        st.last_ms = now_ms;
        if port == NET_PORT {
            let rf_wins = rf_within(st.last_rf_ms, now_ms);
            st.last_net_ms = Some(now_ms);
            if !rf_wins {
                st.port = NET_PORT;
                st.via = Via::Net;
                st.path = path_string(pkt);
            }
        } else {
            st.last_rf_ms = Some(now_ms);
            st.port = port;
            st.via = compute_via(pkt);
            st.path = path_string(pkt);
        }
        st.raw.insert(0, pkt.raw.clone());
        st.raw.truncate(RAW_MAX);
        let point_ms = match &pkt.body {
            Body::Position(r) => st.apply_report(r, &pkt.raw, now_ms),
            Body::Object {
                report, weather, ..
            }
            | Body::Item {
                report, weather, ..
            } => {
                if weather.is_some() {
                    st.weather = weather.clone();
                }
                st.apply_report(report, &pkt.raw, now_ms)
            }
            Body::Status { text } => {
                st.status = text.clone();
                None
            }
            Body::Weather { raw, pos } => {
                st.weather = Some(raw.clone());
                pos.as_ref()
                    .and_then(|r| st.apply_report(r, &pkt.raw, now_ms))
            }
            Body::Message(_) | Body::Other { .. } => None,
        };
        let point = point_ms.map(|ms| (key.clone(), ms));
        (vec![key], point)
    }

    /// Zeit des letzten sichtbaren (nicht `dup`) Spurpunkts.
    pub fn last_point_ms(&self, key: &str) -> Option<i64> {
        let track = &self.stations.get(key)?.track;
        track.iter().rev().find(|p| !p.dup).map(|p| p.ms)
    }

    /// Spurpunkte einer Station als (ms, Rohframe), Reihenfolge wie `track`.
    pub fn track_frames(&self, key: &str) -> Vec<(i64, String)> {
        self.stations.get(key).map_or_else(Vec::new, |s| {
            s.track.iter().map(|p| (p.ms, p.raw.clone())).collect()
        })
    }

    /// Eigene Bake wurde von `digi` wiederholt; liefert den Schlüssel, falls bekannt.
    pub fn note_echo(&mut self, own: &str, digi: &str, _now_ms: i64) -> Option<String> {
        let st = self.stations.get_mut(own)?;
        st.echo_by = Some(digi.to_string());
        Some(st.key.clone())
    }

    /// Station `src` (z. B. ein Duplikat aus NET) wurde auch über Funk
    /// gehört, als `pkt` auf `port`; galt sie bisher als NET, übernimmt sie
    /// Weg und Pfad dieser Funk-Kopie (direkt bzw. über Digi). Liefert den
    /// Schlüssel, falls bekannt.
    pub fn note_rf(&mut self, src: &str, pkt: &Packet, port: u32, now_ms: i64) -> Option<String> {
        let st = self.stations.get_mut(src)?;
        st.last_rf_ms = Some(now_ms);
        st.port = port;
        if st.via == Via::Net {
            st.via = compute_via(pkt);
            st.path = path_string(pkt);
        }
        Some(st.key.clone())
    }

    /// Wurde die Station innerhalb von `RF_PREFERRED_MS` über Funk gehört?
    pub fn rf_recent(&self, key: &str, now_ms: i64) -> bool {
        self.stations
            .get(key)
            .is_some_and(|s| rf_within(s.last_rf_ms, now_ms))
    }

    /// Stationen mit `last_ms < before_ms` entfernen; liefert deren Schlüssel.
    pub fn purge(&mut self, before_ms: i64) -> Vec<String> {
        let old: Vec<String> = self
            .stations
            .values()
            .filter(|s| s.last_ms < before_ms)
            .map(|s| s.key.clone())
            .collect();
        for k in &old {
            self.stations.remove(k);
        }
        old
    }

    /// Stationen sowie Objekte und Items entfernen, deren Absender `drop`
    /// trifft; liefert ihre Schlüssel.
    pub fn remove_senders(&mut self, drop: impl Fn(&str) -> bool) -> Vec<String> {
        let gone: Vec<String> = self
            .stations
            .values()
            .filter(|s| match &s.kind {
                StationKind::Object { from } | StationKind::Item { from } => drop(from),
                StationKind::Station => drop(&s.key),
            })
            .map(|s| s.key.clone())
            .collect();
        for k in &gone {
            self.stations.remove(k);
        }
        gone
    }

    pub fn get(&self, key: &str) -> Option<&Station> {
        self.stations.get(key)
    }

    pub fn all(&self) -> impl Iterator<Item = &Station> {
        self.stations.values()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parse::{parse, PathHop};

    fn hop(call: &str, repeated: bool) -> PathHop {
        PathHop {
            call: call.to_string(),
            repeated,
        }
    }

    fn pos_pkt(src: &str, path: &[PathHop], lat_min: &str) -> Packet {
        let info = format!("!47{lat_min}N/013{lat_min}E-Test");
        parse(src, "APRS", path, info.as_bytes())
    }

    #[test]
    fn table_position_track_and_via() {
        let mut t = StationTable::new();
        let path = [hop("OE2XZR-10", true), hop("WIDE2-1", false)];
        assert_eq!(
            t.apply(&pos_pkt("OE2ABC", &path, "48.10"), 1, 0),
            vec!["OE2ABC".to_string()]
        );
        t.apply(&pos_pkt("OE2ABC", &path, "48.20"), 1, 600_000);
        let s = t.get("OE2ABC").unwrap();
        assert_eq!(s.track.len(), 2);
        assert_eq!(
            s.via,
            Via::Digi {
                call: "OE2XZR-10".into()
            }
        );
        assert_eq!(s.path, "OE2XZR-10*,WIDE2-1");
        assert_eq!(s.port, 1);
        assert_eq!(s.raw.len(), 2);
        assert!(s.symbol.is_some());
        t.apply(&pos_pkt("OE2DIR", &[], "48.10"), 1, 0);
        assert_eq!(t.get("OE2DIR").unwrap().via, Via::Direct);
    }

    fn net_pkt(src: &str, lat_min: &str) -> Packet {
        use crate::parse::parse_tnc2_line;
        let line = format!("{src}>APRS,WIDE2-1,qAR,OE2XZR-10:!47{lat_min}N/013{lat_min}E-Test");
        let (s, d, p, i) = parse_tnc2_line(line.as_bytes()).unwrap();
        parse(&s, &d, &p, &i)
    }

    #[test]
    fn track_points_keep_their_frame() {
        let mut t = StationTable::new();
        let a = pos_pkt("OE2ABC", &[], "48.10");
        let b = pos_pkt("OE2ABC", &[], "48.20");
        let (keys, point) = t.apply_with_point(&a, 1, 1000);
        assert_eq!(keys, ["OE2ABC"]);
        assert_eq!(point, Some(("OE2ABC".to_string(), 1000)));
        t.apply(&b, 1, 600_000);
        assert_eq!(
            t.track_frames("OE2ABC"),
            [(1000, a.raw.clone()), (600_000, b.raw.clone())]
        );
        assert!(t.track_frames("NIX").is_empty());
        // Die Oberfläche bekommt den Frame des älteren Punkts nicht.
        t.apply(&pos_pkt("OE2ABC", &[], "48.30"), 1, 1_200_000);
        let s = t.get("OE2ABC").unwrap();
        assert!(s.raw.contains(&a.raw), "Station.raw unverändert");
        let track = serde_json::to_string(&s.track).unwrap();
        assert!(!track.contains("OE2ABC>"), "{track}");
        assert!(!track.contains("raw"), "{track}");
    }

    #[test]
    fn unchanged_position_refers_to_existing_point() {
        let mut t = StationTable::new();
        let a = pos_pkt("OE2ABC", &[], "48.10");
        t.apply(&a, 1, 1000);
        let again = pos_pkt("OE2ABC", &[hop("OE2XZR-10", true)], "48.10");
        let (_, point) = t.apply_with_point(&again, 1, 60_000);
        assert_eq!(point, Some(("OE2ABC".to_string(), 1000)));
        assert_eq!(t.track_frames("OE2ABC"), [(1000, a.raw.clone())]);
    }

    #[test]
    fn confirmed_dup_refers_to_formerly_dup_point() {
        let mut t = StationTable::new();
        let a = pos_pkt("OE2ABC", &[], "48.10");
        t.apply(&a, 1, 0);
        t.apply(&pos_pkt("OE2ABC", &[], "48.20"), 1, 600_000);
        t.apply(&pos_pkt("OE2ABC", &[], "48.30"), 1, 1_200_000);
        t.apply(&a, 1, 1_300_000);
        assert_eq!(
            t.apply_with_point(&a, 1, 1_400_000).1,
            Some(("OE2ABC".to_string(), 1_300_000))
        );
    }

    #[test]
    fn restarted_track_refers_to_kept_point_and_jump_to_none() {
        let mut t = StationTable::new();
        let far = parse("OE2ABC", "APRS", &[], b"!4848.10N/01348.10E-x");
        t.apply(&far, 0, 0);
        let real = pos_pkt("OE2ABC", &[], "48.10");
        assert_eq!(t.apply_with_point(&real, 0, 60_000).1, None, "Sprung");
        assert_eq!(
            t.apply_with_point(&real, 0, 120_000).1,
            Some(("OE2ABC".to_string(), 60_000))
        );
        let zero = parse("OE2ABC", "APRS", &[], b"!0000.00N/00000.00E-x");
        assert_eq!(t.apply_with_point(&zero, 0, 180_000).1, None);
    }

    #[test]
    fn delayed_repeat_is_no_new_point_for_the_map() {
        let mut t = StationTable::new();
        let a = pos_pkt("OE2ABC", &[], "48.10");
        t.apply(&a, 1, 0);
        t.apply(&pos_pkt("OE2ABC", &[], "48.20"), 1, 600_000);
        t.apply(&pos_pkt("OE2ABC", &[], "48.30"), 1, 1_200_000);
        assert_eq!(t.apply_with_point(&a, 1, 1_300_000).1, None);
        assert_eq!(t.track_frames("OE2ABC").len(), 4);
    }

    #[test]
    fn net_station_gets_via_net() {
        let mut t = StationTable::new();
        t.apply(&net_pkt("OE5XYZ-9", "48.10"), NET_PORT, 1000);
        let s = t.get("OE5XYZ-9").unwrap();
        assert_eq!(s.via, Via::Net);
        assert_eq!(s.port, NET_PORT);
        assert_eq!(s.last_net_ms, Some(1000));
        assert_eq!(s.last_rf_ms, None);
    }

    #[test]
    fn rf_wins_for_30_minutes() {
        let mut t = StationTable::new();
        t.apply(&pos_pkt("OE5XYZ-9", &[], "48.10"), 1, 0);
        t.apply(&net_pkt("OE5XYZ-9", "48.20"), NET_PORT, 29 * 60_000);
        let s = t.get("OE5XYZ-9").unwrap();
        assert_eq!(s.via, Via::Direct);
        assert_eq!(s.port, 1);
        assert_eq!(s.last_net_ms, Some(29 * 60_000));
        assert_eq!(s.track.len(), 2, "Position wird trotzdem übernommen");
        t.apply(&net_pkt("OE5XYZ-9", "48.30"), NET_PORT, 31 * 60_000);
        let s = t.get("OE5XYZ-9").unwrap();
        assert_eq!(s.via, Via::Net);
        assert_eq!(s.port, NET_PORT);
    }

    #[test]
    fn note_rf_marks_dupe_heard_on_rf() {
        let mut t = StationTable::new();
        t.apply(&net_pkt("OE5XYZ-9", "48.10"), NET_PORT, 0);
        let rf = pos_pkt("OE5XYZ-9", &[], "48.10");
        assert_eq!(t.note_rf("NIX", &rf, 1, 5), None);
        assert_eq!(t.note_rf("OE5XYZ-9", &rf, 1, 10), Some("OE5XYZ-9".into()));
        let s = t.get("OE5XYZ-9").unwrap();
        assert_eq!(s.port, 1);
        assert_eq!(s.last_rf_ms, Some(10));
        assert_eq!(s.via, Via::Direct);
        assert_eq!(s.path, "");
        assert!(t.rf_recent("OE5XYZ-9", 20));
        assert!(!t.rf_recent("OE5XYZ-9", 10 + RF_PREFERRED_MS));
    }

    #[test]
    fn note_rf_keeps_digi_of_rf_copy() {
        let mut t = StationTable::new();
        t.apply(&net_pkt("OE5XYZ-9", "48.10"), NET_PORT, 0);
        let path = [hop("OE2XZR-10", true), hop("WIDE2-1", false)];
        let rf = pos_pkt("OE5XYZ-9", &path, "48.10");
        t.note_rf("OE5XYZ-9", &rf, 2, 10);
        let s = t.get("OE5XYZ-9").unwrap();
        assert_eq!(
            s.via,
            Via::Digi {
                call: "OE2XZR-10".into()
            }
        );
        assert_eq!(s.path, "OE2XZR-10*,WIDE2-1");
        assert_eq!(s.port, 2);
        // War sie schon Funkstation, bleibt ihr Weg unverändert.
        t.note_rf("OE5XYZ-9", &pos_pkt("OE5XYZ-9", &[], "48.10"), 1, 20);
        assert_eq!(
            t.get("OE5XYZ-9").unwrap().via,
            Via::Digi {
                call: "OE2XZR-10".into()
            }
        );
    }

    #[test]
    fn q_construct_not_a_digi() {
        let mut t = StationTable::new();
        let p = [
            hop("OE2XZR-10", true),
            hop("qAR", true),
            hop("OE9SRV", true),
        ];
        t.apply(&pos_pkt("A", &p, "48.10"), 1, 0);
        assert_eq!(
            t.get("A").unwrap().via,
            Via::Digi {
                call: "OE2XZR-10".into()
            }
        );
        let p = [hop("qAC", false), hop("SRV", false)];
        t.apply(&pos_pkt("B", &p, "48.10"), 1, 0);
        assert_eq!(t.get("B").unwrap().via, Via::Direct);
    }

    #[test]
    fn via_aliases() {
        let mut t = StationTable::new();
        let p = [hop("WIDE1-1", true), hop("WIDE2-1", true)];
        t.apply(&pos_pkt("A", &p, "48.10"), 0, 0);
        assert_eq!(
            t.get("A").unwrap().via,
            Via::Digi {
                call: "WIDE2-1".into()
            }
        );
        let p = [hop("OE2XZR-10", true), hop("WIDE2-1", true)];
        t.apply(&pos_pkt("B", &p, "48.10"), 0, 0);
        assert_eq!(
            t.get("B").unwrap().via,
            Via::Digi {
                call: "OE2XZR-10".into()
            }
        );
    }

    #[test]
    fn implausible_jump_not_in_track() {
        let mut t = StationTable::new();
        t.apply(&pos_pkt("OE2ABC", &[], "48.10"), 0, 0);
        // rund 100 km nördlich in 60 s
        let info = b"!4848.10N/01348.10E-x";
        let far = parse("OE2ABC", "APRS", &[], info);
        t.apply(&far, 0, 60_000);
        let s = t.get("OE2ABC").unwrap();
        assert!(s.pos_implausible);
        assert_eq!(s.track.len(), 1);
        assert_eq!(s.pos.unwrap().lat.round(), 49.0);
    }

    #[test]
    fn poisoned_first_point_replaced_by_two_agreeing_reports() {
        let mut t = StationTable::new();
        // Falscher erster Punkt rund 100 km nördlich.
        t.apply(
            &parse("OE2ABC", "APRS", &[], b"!4848.10N/01348.10E-x"),
            0,
            0,
        );
        // Echte Position, zweimal im Abstand von 60 s: unplausibel zur
        // alten Spur, aber untereinander stimmig → neue Spur.
        t.apply(&pos_pkt("OE2ABC", &[], "48.10"), 0, 60_000);
        assert!(t.get("OE2ABC").unwrap().pos_implausible, "erster Bericht");
        t.apply(&pos_pkt("OE2ABC", &[], "48.12"), 0, 120_000);
        let s = t.get("OE2ABC").unwrap();
        assert!(!s.pos_implausible);
        assert_eq!(s.track.len(), 2, "alte Spur verworfen");
        assert_eq!(s.track[0].ms, 60_000);
        assert_eq!(s.track[1].ms, 120_000);
        // Danach gilt die neue Spur.
        t.apply(&pos_pkt("OE2ABC", &[], "48.14"), 0, 180_000);
        let s = t.get("OE2ABC").unwrap();
        assert_eq!(s.track.len(), 3);
        assert!(!s.pos_implausible);
    }

    #[test]
    fn two_disagreeing_jumps_keep_track() {
        let mut t = StationTable::new();
        t.apply(&pos_pkt("OE2ABC", &[], "48.10"), 0, 0);
        // Zwei Ausreißer in verschiedene Richtungen: Spur bleibt.
        t.apply(
            &parse("OE2ABC", "APRS", &[], b"!4848.10N/01348.10E-x"),
            0,
            60_000,
        );
        t.apply(
            &parse("OE2ABC", "APRS", &[], b"!4648.10N/01248.10E-x"),
            0,
            120_000,
        );
        let s = t.get("OE2ABC").unwrap();
        assert_eq!(s.track.len(), 1);
        assert_eq!(s.track[0].ms, 0);
        assert!(s.pos_implausible);
    }

    #[test]
    fn delayed_copy_is_marked_and_does_not_move_station() {
        let mut t = StationTable::new();
        for (i, m) in ["48.10", "48.20", "48.30", "48.40"].iter().enumerate() {
            t.apply(&pos_pkt("OE2ABC", &[], m), 0, i as i64 * 60_000);
        }
        let here = t.get("OE2ABC").unwrap().pos;
        // Die erste Bake kommt über einen langsamen Digi noch einmal.
        t.apply(&pos_pkt("OE2ABC", &[], "48.10"), 0, 240_000);
        let s = t.get("OE2ABC").unwrap();
        assert_eq!(s.pos, here, "Station springt nicht zurück");
        assert_eq!(s.track.len(), 5);
        assert!(s.track[4].dup);
        // Danach geht die Spur normal weiter.
        t.apply(&pos_pkt("OE2ABC", &[], "48.50"), 0, 300_000);
        let s = t.get("OE2ABC").unwrap();
        assert_ne!(s.pos, here);
        assert!(!s.track[5].dup);
    }

    #[test]
    fn repeated_old_position_counts_as_return() {
        let mut t = StationTable::new();
        for (i, m) in ["48.10", "48.20", "48.30"].iter().enumerate() {
            t.apply(&pos_pkt("OE2ABC", &[], m), 0, i as i64 * 60_000);
        }
        // Zurück am Ausgangspunkt: die zweite gleiche Bake bestätigt es.
        t.apply(&pos_pkt("OE2ABC", &[], "48.10"), 0, 600_000);
        assert!(t.get("OE2ABC").unwrap().track[3].dup);
        t.apply(&pos_pkt("OE2ABC", &[], "48.10"), 0, 1_200_000);
        let s = t.get("OE2ABC").unwrap();
        assert_eq!(s.track.len(), 4);
        assert!(!s.track[3].dup);
        assert_eq!(s.pos, Some(s.track[0].pos));
    }

    #[test]
    fn old_position_after_lookback_is_no_delayed_copy() {
        let mut t = StationTable::new();
        for (i, m) in ["48.10", "48.20", "48.30"].iter().enumerate() {
            t.apply(&pos_pkt("OE2ABC", &[], m), 0, i as i64 * 60_000);
        }
        t.apply(&pos_pkt("OE2ABC", &[], "48.10"), 0, DUP_LOOKBACK_MS);
        assert!(!t.get("OE2ABC").unwrap().track[3].dup);
    }

    #[test]
    fn zero_position_ignored() {
        let mut t = StationTable::new();
        t.apply(
            &parse("OE2ABC", "APRS", &[], b"!0000.00N/00000.00E-x"),
            0,
            0,
        );
        let s = t.get("OE2ABC").unwrap();
        assert_eq!(s.pos, None);
        assert!(s.track.is_empty());
        // Eine echte Position danach beginnt die Spur, ohne Sprungwarnung.
        t.apply(&pos_pkt("OE2ABC", &[], "48.10"), 0, 10_000);
        t.apply(
            &parse("OE2ABC", "APRS", &[], b"!0000.00N/00000.00E-x"),
            0,
            20_000,
        );
        let s = t.get("OE2ABC").unwrap();
        assert_eq!(s.track.len(), 1);
        assert!(!s.pos_implausible);
        assert!(s.pos.unwrap().lat > 47.0, "0/0 überschreibt nicht");
    }

    #[test]
    fn objects_have_own_key_space() {
        let mut t = StationTable::new();
        // Station und Objekt mit gleichem Namen bleiben getrennt.
        t.apply(&pos_pkt("OE2ABC", &[], "48.10"), 0, 0);
        let obj = parse(
            "OE2XYZ",
            "APRS",
            &[],
            b";OE2ABC   *092345z4748.10N/01302.69E-obj",
        );
        assert_eq!(t.apply(&obj, 0, 10), vec!["obj:OE2ABC".to_string()]);
        let st = t.get("OE2ABC").unwrap();
        assert_eq!(st.kind, StationKind::Station);
        assert_eq!(st.name, "OE2ABC");
        let o = t.get("obj:OE2ABC").unwrap();
        assert_eq!(o.name, "OE2ABC", "Anzeigename ohne Präfix");
        assert_eq!(
            o.kind,
            StationKind::Object {
                from: "OE2XYZ".into()
            }
        );
        // Item teilt den Namensraum der Objekte.
        let item = parse("OE2XYZ", "APRS", &[], b")FUNK!4748.10N/01302.69E-it");
        assert_eq!(t.apply(&item, 0, 20), vec!["obj:FUNK".to_string()]);
    }

    #[test]
    fn object_kill_only_from_originator() {
        let mut t = StationTable::new();
        let alive = parse(
            "OE2ABC",
            "APRS",
            &[],
            b";TESTOBJ  *092345z4748.10N/01302.69E-obj",
        );
        t.apply(&alive, 0, 0);
        let foreign = parse(
            "OE2EVIL",
            "APRS",
            &[],
            b";TESTOBJ  _092345z4748.10N/01302.69E-obj",
        );
        assert!(t.apply(&foreign, 0, 10).is_empty());
        assert!(t.get("obj:TESTOBJ").is_some(), "fremdes Löschen ignoriert");
        // Löschen eines unbekannten Objekts ändert nichts.
        let unknown = parse(
            "OE2ABC",
            "APRS",
            &[],
            b";NIX      _092345z4748.10N/01302.69E-obj",
        );
        assert!(t.apply(&unknown, 0, 10).is_empty());
    }

    #[test]
    fn heard_by_digi_igate_and_own_receiver() {
        let way = |line: &str, net: bool| {
            let (s, d, p, i) = crate::parse_tnc2_line(line.as_bytes()).unwrap();
            heard_by(&parse(&s, &d, &p, &i), net)
        };
        let g = |digis: &[&str], gate: Option<&str>| {
            Some((
                digis.iter().map(|s| s.to_string()).collect::<Vec<_>>(),
                gate.map(str::to_string),
            ))
        };
        assert_eq!(way("A>B,qAR,OE2XZR-10:>x", true), g(&[], Some("OE2XZR-10")));
        assert_eq!(
            way("A>B,S59DXX-2*,WIDE2-2,qAR,OE6XG-1:>x", true),
            g(&["S59DXX-2"], Some("OE6XG-1"))
        );
        assert_eq!(
            way("A>B,DIGI1,WIDE1,DIGI2*,WIDE2-1,qAO,GATE:>x", true),
            g(&["DIGI1", "DIGI2"], Some("GATE"))
        );
        assert_eq!(way("A>B,WIDE1*,qAU,GATE:>x", true), g(&[], Some("GATE")));
        assert_eq!(way("A>B,GATE*,qAR,GATE:>x", true), g(&[], Some("GATE")));
        assert_eq!(way("A>B,TCPIP*,qAC,T2FFL:>x", true), None);
        assert_eq!(way("A>B,qAS,A:>x", true), None);
        assert_eq!(way("A>B,WIDE1-1:>x", true), None, "NET ohne q-Konstrukt");
        assert_eq!(way("A>B,WIDE1-1:>x", false), g(&[], None));
        assert_eq!(way("A>B,DIGI1*,WIDE2-1:>x", false), g(&["DIGI1"], None));
    }

    #[test]
    fn weather_object_keeps_weather() {
        let mut t = StationTable::new();
        let o = parse(
            "OE2WAO-15",
            "APRS",
            &[],
            b";OE-11049 *210650z4805.83N/01309.07E_159/004g008t033 Mattighofen",
        );
        t.apply(&o, 0, 0);
        let st = t.get("obj:OE-11049").unwrap();
        assert!(st.weather.as_deref().unwrap().contains("t033"));
        assert!(st.pos.is_some());
    }

    #[test]
    fn object_killed_removed() {
        let mut t = StationTable::new();
        let alive = parse(
            "OE2ABC",
            "APRS",
            &[],
            b";TESTOBJ  *092345z4748.10N/01302.69E-obj",
        );
        assert!(matches!(alive.body, Body::Object { alive: true, .. }));
        assert_eq!(t.apply(&alive, 0, 0), vec!["obj:TESTOBJ".to_string()]);
        assert_eq!(
            t.get("obj:TESTOBJ").unwrap().kind,
            StationKind::Object {
                from: "OE2ABC".into()
            }
        );
        let dead = parse(
            "OE2ABC",
            "APRS",
            &[],
            b";TESTOBJ  _092345z4748.10N/01302.69E-obj",
        );
        assert_eq!(t.apply(&dead, 0, 1000), vec!["obj:TESTOBJ".to_string()]);
        assert!(t.get("obj:TESTOBJ").is_none());
    }

    #[test]
    fn purge_old() {
        let mut t = StationTable::new();
        t.apply(&pos_pkt("OLD", &[], "48.10"), 0, 1000);
        t.apply(&pos_pkt("NEW", &[], "48.10"), 0, 5000);
        assert_eq!(t.purge(3000), vec!["OLD".to_string()]);
        assert!(t.get("OLD").is_none());
        assert!(t.get("NEW").is_some());
        assert_eq!(t.all().count(), 1);
    }

    #[test]
    fn track_capped() {
        let mut t = StationTable::new();
        for i in 0..600i64 {
            let info = format!("!47{:02}.{:02}N/01302.69E-x", 10 + i / 100, i % 100);
            let p = parse("OE2ABC", "APRS", &[], info.as_bytes());
            t.apply(&p, 0, i * 600_000);
        }
        let s = t.get("OE2ABC").unwrap();
        assert_eq!(s.track.len(), TRACK_MAX);
        assert!(!s.pos_implausible);
    }

    #[test]
    fn status_message_and_echo() {
        let mut t = StationTable::new();
        t.apply(&pos_pkt("OE2ABC", &[], "48.10"), 0, 0);
        let st = parse("OE2ABC", "APRS", &[], b">Unterwegs");
        t.apply(&st, 0, 10);
        assert_eq!(t.get("OE2ABC").unwrap().status, "Unterwegs");
        assert_eq!(t.get("OE2ABC").unwrap().track.len(), 1);
        assert_eq!(
            t.note_echo("OE2ABC", "OE2XZR-10", 20),
            Some("OE2ABC".into())
        );
        assert_eq!(
            t.get("OE2ABC").unwrap().echo_by.as_deref(),
            Some("OE2XZR-10")
        );
        assert_eq!(t.note_echo("NIX", "X", 0), None);
    }

    fn sonde(min_e: &str) -> Packet {
        let info = format!(";X1234567 *225235h4814.80N/011{min_e}EO090/039/A=009789");
        parse("OE0AAA-11", "APRS", &[], info.as_bytes())
    }

    /// Mehrere Empfänger melden dieselbe Sonde kurz hintereinander: Weniger
    /// als 1 s zwischen zwei Meldungen ist kein Sprung.
    #[test]
    fn reports_within_a_second_are_plausible() {
        let mut t = StationTable::new();
        t.apply(&sonde("39.24"), NET_PORT, 0);
        t.apply(&sonde("39.30"), NET_PORT, 600);
        t.apply(&sonde("39.31"), NET_PORT, 600);
        let s = t.get("obj:X1234567").unwrap();
        assert!(!s.pos_implausible);
        assert_eq!(s.track.len(), 3);
        // Ein weiter Sprung bleibt auch dann unplausibel.
        t.apply(&sonde("59.00"), NET_PORT, 900);
        assert!(t.get("obj:X1234567").unwrap().pos_implausible);
    }

    /// Lange Spuren behalten ihren Anfang: Ältere Punkte werden ausgedünnt.
    #[test]
    fn long_track_keeps_its_start() {
        let mut t = StationTable::new();
        for i in 0..3000_i64 {
            let min = format!("{:05.2}", i as f64 * 0.019);
            t.apply(&sonde(&min), NET_PORT, i * 5_000);
        }
        let tr = &t.get("obj:X1234567").unwrap().track;
        assert!(tr.len() <= TRACK_MAX);
        assert_eq!(tr[0].ms, 0, "Anfang bleibt");
        assert!(tr.last().unwrap().ms >= 2_990 * 5_000);
        assert!(tr.windows(2).all(|w| w[0].ms < w[1].ms));
        // Das Neueste bleibt vollständig, nach hinten wird es gröber.
        let gap = |w: &[TrackPoint]| w[1].ms - w[0].ms;
        assert!(tr[tr.len() - 100..].windows(2).all(|w| gap(w) <= 10_000));
        assert!(tr.windows(2).all(|w| gap(w) <= 90_000));
    }
}
