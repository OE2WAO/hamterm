//! Einstellungen für APRS (`[aprs]`) und Karten (`[map]`).

use std::collections::BTreeMap;

use hamterm_aprs::{Position, Symbol};
use hamterm_ax25::Callsign;
use serde::{Deserialize, Serialize};

/// Kleinster und größter Bakenabstand (Minuten).
pub const APRS_BEACON_MIN: u32 = 10;
pub const APRS_BEACON_MAX: u32 = 60;
/// Längster Kommentar (ASCII-Zeichen).
pub const APRS_COMMENT_MAX: usize = 43;
/// Höchstzahl der Sprünge im Pfad (Summe der N aller `WIDEn-N`, jedes
/// Digipeater-Rufzeichen zählt einen).
pub const APRS_PATH_MAX_HOPS: usize = 2;
/// Umkreis des NET-Filters (km).
pub const NET_RADIUS_MIN: u32 = 1;
pub const NET_RADIUS_MAX: u32 = 2000;
/// Längster zusätzlicher NET-Filter (ASCII-Zeichen).
pub const NET_FILTER_MAX: usize = 200;
/// Erlaubte Aufbewahrungsdauern der Stationen (Stunden).
pub const APRS_KEEP_HOURS: [u32; 5] = [6, 12, 24, 48, 168];

/// APRS-Einstellungen (`[aprs]`). Ports sind Port-IDs.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AprsSettings {
    pub enabled: bool,
    /// Unterkonfiguration (Rufzeichen) und SSID, unter der gesendet wird.
    pub profile: u32,
    pub ssid: u8,
    pub lat: Option<f64>,
    pub lon: Option<f64>,
    /// Symbol: Tabelle + Code, z. B. `/-`.
    pub symbol: String,
    pub comment: String,
    /// Digipeaterpfad, durch Komma oder Leerzeichen getrennt.
    pub path: String,
    pub interval_min: u32,
    pub rx_ports: Vec<u32>,
    pub tx_ports: Vec<u32>,
    pub keep_hours: u32,
    /// NET (APRS-IS) einschalten.
    pub net_enabled: bool,
    /// Server nach Priorität (oberster zuerst).
    pub net_servers: Vec<NetServer>,
    /// Umkreis um die eigene Position, aus dem Stationen empfangen werden.
    pub net_radius_km: u32,
    /// Zusätzlicher APRS-IS-Filter (Serversyntax), ASCII.
    pub net_filter: String,
    /// Eigene Bake auch über NET senden.
    pub net_beacon: bool,
    /// APRS-Anfragen (`?APRSP` usw.) selbsttätig beantworten.
    pub answer_queries: bool,
    /// Bei einem Notfallkennzeichen warnen: Karte öffnen, Meldung, Ton. Das
    /// Logbuch hält den Empfang unabhängig davon fest.
    pub emergency_alert: bool,
    /// Ignorierte Absender, siehe `AprsSettings::ignores`.
    pub ignored: Vec<String>,
}

/// Ein APRS-IS-Server (`Host:Port`); ausgeschaltet wird nie verbunden.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct NetServer {
    pub addr: String,
    pub enabled: bool,
}

impl Default for NetServer {
    fn default() -> Self {
        NetServer {
            addr: String::new(),
            enabled: true,
        }
    }
}

fn net_server(addr: &str) -> NetServer {
    NetServer {
        addr: addr.into(),
        enabled: true,
    }
}

impl Default for AprsSettings {
    fn default() -> Self {
        AprsSettings {
            enabled: false,
            profile: 0,
            ssid: 0,
            lat: None,
            lon: None,
            symbol: "/-".into(),
            comment: String::new(),
            // Kein Pfad: bei direkter Erreichbarkeit eines Gateways nicht nötig.
            path: String::new(),
            interval_min: 30,
            rx_ports: Vec::new(),
            tx_ports: Vec::new(),
            keep_hours: 24,
            net_enabled: false,
            net_servers: vec![
                net_server("aprs.oe2xzr.hamnet.radio:14580"),
                net_server("euro.aprs2.net:14580"),
            ],
            net_radius_km: 150,
            net_filter: String::new(),
            net_beacon: true,
            answer_queries: true,
            emergency_alert: true,
            ignored: Vec::new(),
        }
    }
}

/// `WIDEn-N` mit 1 <= n <= 7 und 1 <= N <= 2: liefert N.
fn wide_hops(hop: &str) -> Option<usize> {
    let rest = hop.strip_prefix("WIDE")?;
    let (n, left) = rest.split_once('-')?;
    let ok = matches!(n.parse::<u8>(), Ok(1..=7))
        && n.len() == 1
        && matches!(left.parse::<u8>(), Ok(1..=2))
        && left.len() == 1;
    ok.then(|| usize::from(left.as_bytes()[0] - b'0'))
}

/// Sprünge eines Pfadelements (Großbuchstaben): `WIDEn-N` zählt N, ein
/// Digipeater-Rufzeichen 1. Ungültig (`None`): alles andere, auch `TRACE…`,
/// `RELAY` und `WIDE` ohne gültiges `n-N` (`WIDE`, `WIDE-1`, `WIDE2`), die
/// sonst als Rufzeichen durchgingen.
fn hop_count(h: &str) -> Option<usize> {
    if h.starts_with("WIDE") {
        return wide_hops(h);
    }
    if h.starts_with("TRACE") || h == "RELAY" {
        return None;
    }
    Callsign::parse(h).ok().map(|_| 1)
}

/// Summe der Sprünge, wenn jedes Element gültig ist und die Summe höchstens
/// `APRS_PATH_MAX_HOPS` beträgt.
fn path_hops_ok(hops: &[String]) -> bool {
    hops.iter()
        .map(|h| hop_count(h))
        .sum::<Option<usize>>()
        .is_some_and(|n| n <= APRS_PATH_MAX_HOPS)
}

fn valid_symbol(s: &str) -> Option<Symbol> {
    let mut it = s.chars();
    let (table, code) = (it.next()?, it.next()?);
    if it.next().is_some() {
        return None;
    }
    let table_ok = matches!(table, '/' | '\\' | '0'..='9' | 'A'..='Z');
    (table_ok && ('!'..='~').contains(&code)).then_some(Symbol { table, code })
}

/// Absender wie im APRS-Netz: Buchstaben und Ziffern, höchstens eine SSID
/// (auch mit Buchstaben, NET), zusammen höchstens neun Zeichen.
fn valid_ignored(c: &str) -> bool {
    let part = |p: &str| !p.is_empty() && p.bytes().all(|b| b.is_ascii_alphanumeric());
    let (base, ssid) = c.split_once('-').unwrap_or((c, "0"));
    c.len() <= 9 && part(base) && part(ssid)
}

/// Eigenes APRS-Rufzeichen (Rufzeichen der Unterkonfiguration + SSID);
/// `None`, wenn es sich nicht ermitteln lässt. Gilt für Engine und Brücke.
pub fn own_aprs_call(settings: &crate::settings::Settings) -> Option<String> {
    let a = &settings.aprs;
    let (entry, _) = settings.profile(a.profile)?;
    let call = Callsign::parse(entry.call.trim()).ok()?;
    Some(
        Callsign {
            ssid: a.ssid,
            ..call
        }
        .to_string(),
    )
}

impl AprsSettings {
    /// Prüft alle Felder; die Meldung nennt das erste fehlerhafte.
    pub fn validate(&self) -> Result<(), String> {
        if !(APRS_BEACON_MIN..=APRS_BEACON_MAX).contains(&self.interval_min) {
            return Err(format!(
                "APRS-Intervall {} ungültig ({APRS_BEACON_MIN} bis {APRS_BEACON_MAX} Minuten)",
                self.interval_min
            ));
        }
        if !self
            .comment
            .chars()
            .all(|c| (' '..='~').contains(&c) && c != '|' && c != '~')
            || self.comment.chars().count() > APRS_COMMENT_MAX
        {
            return Err(format!(
                "APRS-Kommentar: höchstens {APRS_COMMENT_MAX} druckbare ASCII-Zeichen (ohne | und ~)"
            ));
        }
        let hops = self.path_hops();
        if let Some(h) = hops.iter().find(|h| hop_count(h).is_none()) {
            return Err(format!(
                "APRS-Pfad: „{h}“ ist weder WIDEn-N (N höchstens 2) noch ein Digipeater-Rufzeichen"
            ));
        }
        if !path_hops_ok(&hops) {
            return Err(format!(
                "APRS-Pfad: höchstens {APRS_PATH_MAX_HOPS} Sprünge (WIDEn-N zählt N, ein Rufzeichen 1)"
            ));
        }
        if self.lat.is_some_and(|v| !(-90.0..=90.0).contains(&v)) {
            return Err("APRS-Breite muss zwischen -90 und 90 liegen".into());
        }
        if self.lon.is_some_and(|v| !(-180.0..=180.0).contains(&v)) {
            return Err("APRS-Länge muss zwischen -180 und 180 liegen".into());
        }
        if valid_symbol(&self.symbol).is_none() {
            return Err(format!("APRS-Symbol „{}“ ungültig", self.symbol));
        }
        if !APRS_KEEP_HOURS.contains(&self.keep_hours) {
            return Err(format!("APRS-Aufbewahrung {} h ungültig", self.keep_hours));
        }
        if let Some(s) = self
            .net_servers
            .iter()
            .find(|s| hamterm_aprs::is::parse_server(&s.addr).is_none())
        {
            return Err(format!(
                "NET-Server „{}“ ungültig (Host:Port erwartet)",
                s.addr
            ));
        }
        if !(NET_RADIUS_MIN..=NET_RADIUS_MAX).contains(&self.net_radius_km) {
            return Err(format!(
                "NET-Umkreis {} km ungültig ({NET_RADIUS_MIN} bis {NET_RADIUS_MAX} km)",
                self.net_radius_km
            ));
        }
        // Der Filter landet in der Anmeldezeile: Steuerzeichen (CR, LF) würden
        // weitere Protokollzeilen einschleusen.
        if !self.net_filter.chars().all(|c| (' '..='~').contains(&c))
            || self.net_filter.chars().count() > NET_FILTER_MAX
        {
            return Err(format!(
                "NET-Filter: höchstens {NET_FILTER_MAX} druckbare ASCII-Zeichen"
            ));
        }
        if let Some(c) = self.ignored.iter().find(|c| !valid_ignored(c)) {
            return Err(format!("Ignorierter Absender „{c}“ ungültig"));
        }
        Ok(())
    }

    /// Steht der Absender `src` auf der Ignorierliste? Ein Eintrag ohne SSID
    /// gilt für alle SSIDs, mit SSID nur für diese; `-0` heißt ohne SSID.
    /// Dieselbe Regel wie `isIgnored` in `ui/src/lib/aprs.ts`.
    pub fn ignores(&self, src: &str) -> bool {
        let (base, ssid) = src.split_once('-').unwrap_or((src, "0"));
        self.ignored.iter().any(|e| match e.split_once('-') {
            Some((b, s)) => b.eq_ignore_ascii_case(base) && s.eq_ignore_ascii_case(ssid),
            None => e.eq_ignore_ascii_case(base),
        })
    }

    fn hop_tokens(&self) -> Vec<&str> {
        self.path
            .split([',', ' '])
            .map(str::trim)
            .filter(|h| !h.is_empty())
            .collect()
    }

    /// Pfadelemente in Großbuchstaben (leer = kein Pfad).
    pub fn path_hops(&self) -> Vec<String> {
        self.hop_tokens()
            .into_iter()
            .map(str::to_ascii_uppercase)
            .collect()
    }

    /// Pfadelemente nur, wenn der ganze Pfad gültig ist (je `WIDEn-N` mit
    /// N <= 2 oder Digipeater-Rufzeichen, zusammen höchstens zwei Sprünge);
    /// sonst `None`.
    pub fn valid_path_hops(&self) -> Option<Vec<String>> {
        let hops = self.path_hops();
        path_hops_ok(&hops).then_some(hops)
    }

    /// Das Symbol; bei ungültiger Angabe die Vorgabe `/-`.
    pub fn symbol(&self) -> Symbol {
        valid_symbol(&self.symbol).unwrap_or(Symbol {
            table: '/',
            code: '-',
        })
    }

    /// Nur mit gesetzter Breite und Länge.
    pub fn position(&self) -> Option<Position> {
        Some(Position {
            lat: self.lat?,
            lon: self.lon?,
        })
    }
}

/// Karten (`[map]`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct MapSettings {
    pub maps: Vec<MapDef>,
    /// Id der angezeigten Karte.
    pub active: String,
    /// Größe des Kachel-Zwischenspeichers in MB, 0 = unbegrenzt.
    pub cache_max_mb: u32,
    /// Kacheln nach so vielen Tagen neu laden, 0 = nie.
    pub refresh_days: u32,
    /// Spurfilter der Karte (Taste f, wie „Trackfilter“ in aprsmap).
    pub track_filter: bool,
    /// Helligkeit und Ausblenden auf der Karte (ANSICHT → HELLIGKEIT).
    pub look: MapLook,
}

/// Helligkeit der Karte wie in aprsmap (Config / Brightness); Prozentwerte 0–100.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct MapLook {
    /// So viele Minuten nach dem letzten Empfang voll sichtbar.
    pub full_min: u32,
    /// Danach über so viele Minuten ausblenden (bis etwa ein Viertel), dann nicht mehr zeigen.
    pub fade_min: u32,
    /// Wegpunkte (empfangene Positionen) als Punkte auf der Spur; 0 = keine.
    pub track_points: u8,
    pub text: u8,
    pub symbol: u8,
    /// Objekte und Items (Symbol und Beschriftung).
    pub object: u8,
    pub track: u8,
    /// Helligkeit einer Karte ohne eigenen Wert in `map_bright`.
    pub map: u8,
    /// Helligkeit je Karte (Kennung → %), wie in aprsmap je Karte gespeichert;
    /// gerechnet in linearem Licht, dann mit `gamma` für den Bildschirm.
    pub map_bright: BTreeMap<String, u8>,
    /// Bildschirm-Gamma (Normalwert 2,2).
    pub gamma: f32,
}

impl Default for MapLook {
    fn default() -> Self {
        // 6 h voll sichtbar wie aprsmap („Full“ 360), danach 30 min ausblenden.
        MapLook {
            full_min: 360,
            fade_min: 30,
            track_points: 100,
            text: 100,
            symbol: 100,
            object: 100,
            track: 100,
            // aprsmap „Brightness Map“ 30 (auf dem Schirm etwa 58 %); Luftbild bleibt hell.
            map: 30,
            map_bright: BTreeMap::from([
                ("standard".to_string(), 30),
                ("topo".to_string(), 30),
                ("sat".to_string(), 100),
            ]),
            gamma: 2.2,
        }
    }
}

/// Eine Karte mit ihren Kachelquellen (in Reihenfolge der Abfrage).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct MapDef {
    pub id: String,
    pub name: String,
    /// Dateiendung der Kacheln: `png` oder `jpg`.
    pub ext: String,
    pub max_zoom: u8,
    pub attribution: String,
    pub sources: Vec<MapSource>,
}

/// URL-Vorlage mit `{z}`, `{x}`, `{y}`; ausgeschaltet wird nie angefragt.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct MapSource {
    pub url: String,
    pub enabled: bool,
}

impl Default for MapSettings {
    fn default() -> Self {
        MapSettings {
            maps: Self::defaults_maps(),
            active: "standard".into(),
            cache_max_mb: 1024,
            refresh_days: 0,
            track_filter: true,
            look: MapLook::default(),
        }
    }
}

impl Default for MapDef {
    fn default() -> Self {
        MapDef {
            id: String::new(),
            name: String::new(),
            ext: "png".into(),
            max_zoom: 18,
            attribution: String::new(),
            sources: Vec::new(),
        }
    }
}

impl Default for MapSource {
    fn default() -> Self {
        MapSource {
            url: String::new(),
            enabled: true,
        }
    }
}

fn source(url: &str) -> MapSource {
    MapSource {
        url: url.into(),
        enabled: true,
    }
}

impl MapSettings {
    /// Vorgegebene Karten (HAMNET-Server OE2XZR zuerst, dann OSM).
    pub fn defaults_maps() -> Vec<MapDef> {
        let attribution = "© OpenStreetMap-Mitwirkende";
        vec![
            MapDef {
                id: "standard".into(),
                name: "Standard".into(),
                ext: "png".into(),
                max_zoom: 19,
                attribution: attribution.into(),
                sources: vec![
                    source("http://osm.oe2xzr.hamnet.radio/osm/tiles/{z}/{x}/{y}.png"),
                    source("https://tile.openstreetmap.org/{z}/{x}/{y}.png"),
                ],
            },
            MapDef {
                id: "topo".into(),
                name: "Topo".into(),
                ext: "png".into(),
                max_zoom: 16,
                attribution: attribution.into(),
                sources: vec![source(
                    "http://osm.oe2xzr.hamnet.radio/osm/tiles_topo/{z}/{x}/{y}.png",
                )],
            },
            MapDef {
                id: "sat".into(),
                name: "Satellit".into(),
                ext: "jpg".into(),
                max_zoom: 14,
                attribution: attribution.into(),
                sources: vec![source(
                    "http://osm.oe2xzr.hamnet.radio/osm/tiles_sat/{z}/{x}/{y}.jpg",
                )],
            },
        ]
    }

    pub fn validate(&self) -> Result<(), String> {
        let mut seen: Vec<&str> = Vec::new();
        for m in &self.maps {
            let id_ok = !m.id.is_empty()
                && m.id.bytes().all(|b| {
                    b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_' || b == b'-'
                });
            if !id_ok {
                return Err(format!("Karten-Id „{}“ ungültig (a-z, 0-9, _ und -)", m.id));
            }
            if seen.contains(&m.id.as_str()) {
                return Err(format!("Karten-Id „{}“ doppelt", m.id));
            }
            seen.push(&m.id);
            if m.ext != "png" && m.ext != "jpg" {
                return Err(format!(
                    "Karte {}: Endung „{}“ ungültig (png oder jpg)",
                    m.id, m.ext
                ));
            }
            if !(1..=20).contains(&m.max_zoom) {
                return Err(format!("Karte {}: höchste Zoomstufe 1 bis 20", m.id));
            }
            for src in &m.sources {
                let scheme = src.url.starts_with("http://") || src.url.starts_with("https://");
                if !scheme || !["{z}", "{x}", "{y}"].iter().all(|p| src.url.contains(p)) {
                    return Err(format!(
                        "Karte {}: URL „{}“ braucht http(s):// sowie {{z}}, {{x}} und {{y}}",
                        m.id, src.url
                    ));
                }
                let host_ok = url::Url::parse(&src.url).ok().is_some_and(|u| {
                    // Platzhalter im Servernamen (z. B. `{s}`) gibt es nicht.
                    u.host_str()
                        .is_some_and(|h| !h.is_empty() && !h.contains(['{', '}']))
                });
                if !host_ok {
                    return Err(format!(
                        "Karte {}: URL „{}“ enthält keinen gültigen Servernamen",
                        m.id, src.url
                    ));
                }
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::Settings;

    #[test]
    fn own_aprs_call_from_profile_and_ssid() {
        let mut s = Settings::default();
        assert_eq!(own_aprs_call(&s), None, "ohne Rufzeichen");
        s.set_single_call("oe2wao", 1);
        s.aprs.profile = s.calls[0].profiles[0].id;
        s.aprs.ssid = 9;
        assert_eq!(own_aprs_call(&s).as_deref(), Some("OE2WAO-9"));
        s.aprs.ssid = 0;
        assert_eq!(own_aprs_call(&s).as_deref(), Some("OE2WAO"));
        s.aprs.profile = 9999;
        assert_eq!(own_aprs_call(&s), None, "unbekannte Unterkonfiguration");
    }

    #[test]
    fn valid_path_hops_only_for_valid_path() {
        let mut a = AprsSettings::default();
        assert_eq!(a.valid_path_hops(), Some(Vec::new()));
        a.path = "wide1-1, OE2XZR-10".into();
        assert_eq!(
            a.valid_path_hops(),
            Some(vec!["WIDE1-1".to_string(), "OE2XZR-10".to_string()])
        );
        a.path = String::new();
        assert_eq!(a.valid_path_hops(), Some(Vec::new()));
        for bad in ["WIDE7-7", "WIDE1-1,WIDE2-1,WIDE2-2", "WIDE2-3", "OE2:XZR"] {
            a.path = bad.into();
            assert_eq!(a.valid_path_hops(), None, "{bad}");
        }
    }

    #[test]
    fn defaults() {
        let a = AprsSettings::default();
        assert!(!a.enabled);
        assert_eq!((a.profile, a.ssid), (0, 0));
        assert_eq!((a.lat, a.lon), (None, None));
        assert_eq!(a.symbol, "/-");
        assert_eq!(a.comment, "");
        assert_eq!(a.path, "", "Voreinstellung: kein Pfad");
        assert_eq!(a.interval_min, 30);
        assert!(a.rx_ports.is_empty() && a.tx_ports.is_empty());
        assert_eq!(a.keep_hours, 24);
        assert_eq!(a.validate(), Ok(()));
        assert!(a.path_hops().is_empty());
        assert_eq!(a.position(), None);

        let m = MapSettings::default();
        assert_eq!(m.maps.len(), 3);
        assert_eq!(m.active, "standard");
        assert_eq!((m.cache_max_mb, m.refresh_days), (1024, 0));
        assert!(m.track_filter);
        assert_eq!(
            (m.look.full_min, m.look.fade_min, m.look.map),
            (360, 30, 30)
        );
        assert_eq!(m.look.map_bright.get("standard"), Some(&30));
        assert_eq!(m.look.map_bright.get("sat"), Some(&100));
        assert_eq!(
            m.maps[0].sources[0].url,
            "http://osm.oe2xzr.hamnet.radio/osm/tiles/{z}/{x}/{y}.png"
        );
        assert_eq!(
            m.maps[0].sources[1].url,
            "https://tile.openstreetmap.org/{z}/{x}/{y}.png"
        );
        assert_eq!(
            m.maps[1].sources[0].url,
            "http://osm.oe2xzr.hamnet.radio/osm/tiles_topo/{z}/{x}/{y}.png"
        );
        assert_eq!(
            m.maps[2].sources[0].url,
            "http://osm.oe2xzr.hamnet.radio/osm/tiles_sat/{z}/{x}/{y}.jpg"
        );
        // Höchste Stufe der besten Quelle je Karte (geprüft 2026-12-19):
        // OSM bis 19, OE2XZR Topo 16, Satellit 14.
        assert_eq!(m.maps[0].max_zoom, 19);
        assert_eq!(m.maps[1].max_zoom, 16);
        assert_eq!(m.maps[2].max_zoom, 14);
        assert_eq!(m.maps[2].ext, "jpg");
        assert!(m.maps.iter().flat_map(|d| &d.sources).all(|s| s.enabled));
        assert_eq!(m.validate(), Ok(()));
    }

    #[test]
    fn ignored_senders() {
        let a = AprsSettings {
            ignored: vec!["OE0AAA".into(), "oe0bbb-9".into(), "OE0CCC-0".into()],
            ..AprsSettings::default()
        };
        assert_eq!(a.validate(), Ok(()));
        for c in ["OE0AAA", "OE0AAA-7", "oe0aaa-L4", "OE0BBB-9", "OE0CCC"] {
            assert!(a.ignores(c), "{c}");
        }
        for c in ["OE0AAAB", "OE0AA", "OE0BBB", "OE0BBB-10", "OE0CCC-1", ""] {
            assert!(!a.ignores(c), "{c}");
        }
        for c in [
            "",
            "-5",
            "OE0AAA-",
            "OE0AAA-1-2",
            "OE0 AAA",
            "OE0AAAAAAA",
            "ÖE0AAA",
        ] {
            let a = AprsSettings {
                ignored: vec![c.into()],
                ..AprsSettings::default()
            };
            assert!(a.validate().is_err(), "{c}");
        }
    }

    #[test]
    fn net_defaults() {
        let a = AprsSettings::default();
        assert!(!a.net_enabled);
        assert_eq!(
            a.net_servers,
            vec![
                NetServer {
                    addr: "aprs.oe2xzr.hamnet.radio:14580".into(),
                    enabled: true
                },
                NetServer {
                    addr: "euro.aprs2.net:14580".into(),
                    enabled: true
                },
            ]
        );
        assert_eq!(a.net_radius_km, 150);
        assert_eq!(a.net_filter, "");
        assert!(a.net_beacon);
        assert_eq!(a.validate(), Ok(()));
    }

    #[test]
    fn old_toml_without_net_fields_loads() {
        let t = "[aprs]\nenabled = true\nsymbol = \"/>\"\ninterval_min = 45\n";
        let s: Settings = toml::from_str(t).unwrap();
        let d = AprsSettings::default();
        assert!(s.aprs.enabled);
        assert_eq!(s.aprs.interval_min, 45);
        assert_eq!(s.aprs.net_servers, d.net_servers);
        assert_eq!(
            (s.aprs.net_enabled, s.aprs.net_radius_km, s.aprs.net_beacon),
            (false, 150, true)
        );
        assert_eq!(s.aprs.net_filter, "");
        // Teilweiser Servereintrag: Vorgabe enabled = true.
        let t = "[aprs]\n[[aprs.net_servers]]\naddr = \"h:1\"\n";
        let s: Settings = toml::from_str(t).unwrap();
        assert_eq!(s.aprs.net_servers, vec![net_server("h:1")]);
    }

    #[test]
    fn net_validation() {
        let with = |f: &dyn Fn(&mut AprsSettings)| {
            let mut a = AprsSettings::default();
            f(&mut a);
            a.validate()
        };
        assert!(with(&|a| a.net_servers[0].addr = "host:abc".into()).is_err());
        assert!(with(&|a| a.net_servers[1].addr = String::new()).is_err());
        assert!(with(&|a| a.net_servers.clear()).is_ok());
        assert!(with(&|a| a.net_radius_km = 0).is_err());
        assert!(with(&|a| a.net_radius_km = 2001).is_err());
        assert!(with(&|a| a.net_radius_km = 1).is_ok());
        assert!(with(&|a| a.net_radius_km = 2000).is_ok());
        assert!(with(&|a| a.net_filter = "m/50 äb".into()).is_err());
        assert!(with(&|a| a.net_filter = "m/50\r\n#x".into()).is_err());
        assert!(with(&|a| a.net_filter = "a\tb".into()).is_err());
        assert!(with(&|a| a.net_filter = "x".repeat(201)).is_err());
        assert!(with(&|a| a.net_filter = "x".repeat(200)).is_ok());
        assert!(with(&|a| a.net_filter = "r/47.8/13.0/50 b/OE2*".into()).is_ok());
    }

    #[test]
    fn old_settings_without_sections_load() {
        let s: Settings = toml::from_str("[ui]\n").unwrap();
        assert_eq!(s.aprs, AprsSettings::default());
        assert_eq!(s.map, MapSettings::default());
    }

    #[test]
    fn validate_rejects() {
        let bad = |f: &dyn Fn(&mut AprsSettings)| {
            let mut a = AprsSettings::default();
            f(&mut a);
            assert!(a.validate().is_err());
        };
        bad(&|a| a.interval_min = 5);
        bad(&|a| a.interval_min = 61);
        bad(&|a| a.comment = "x".repeat(44));
        bad(&|a| a.comment = "Grüße".into());
        bad(&|a| a.comment = "a|b".into());
        bad(&|a| a.comment = "a~b".into());
        bad(&|a| a.comment = "a\tb".into());
        bad(&|a| a.path = "WIDE3-3".into());
        bad(&|a| a.path = "WIDE2-1,WIDE1-1,WIDE1-1".into());
        bad(&|a| a.path = "WIDE2-0".into());
        bad(&|a| a.lat = Some(91.0));
        bad(&|a| a.lon = Some(-181.0));
        bad(&|a| a.symbol = "x-".into());
        bad(&|a| a.symbol = "/".into());
        bad(&|a| a.keep_hours = 7);

        let mut m = MapSettings::default();
        m.maps[0].sources[0].url = "http://x/{z}/{x}.png".into();
        assert!(m.validate().is_err());
        let mut m = MapSettings::default();
        m.maps[1].id = "standard".into();
        assert!(m.validate().is_err());
        let mut m = MapSettings::default();
        m.maps[0].ext = "gif".into();
        assert!(m.validate().is_err());
        let mut m = MapSettings::default();
        m.maps[0].max_zoom = 0;
        assert!(m.validate().is_err());
        for bad_host in [
            "http:///{z}/{x}/{y}.png",
            "http://{s}.tile.example/{z}/{x}/{y}.png",
            "http://a b/{z}/{x}/{y}.png",
        ] {
            let mut m = MapSettings::default();
            m.maps[0].sources[0].url = bad_host.into();
            let e = m.validate().unwrap_err();
            assert!(e.contains("Servernamen"), "{bad_host}: {e}");
        }
    }

    #[test]
    fn path_counts_hops_not_elements() {
        let with = |p: &str| AprsSettings {
            path: p.into(),
            ..AprsSettings::default()
        };
        for good in [
            "WIDE2-2",
            "WIDE1-1,WIDE2-1",
            "OE2XZR-10,WIDE2-1",
            "OE2XZR-10,OE5XBL",
            "WIDE1-1",
        ] {
            let a = with(good);
            assert_eq!(a.validate(), Ok(()), "{good}");
            assert!(a.valid_path_hops().is_some(), "{good}");
        }
        for bad in [
            "WIDE2-2,WIDE2-2",
            "WIDE2-2,WIDE1-1",
            "OE2XZR-10,WIDE2-2",
            "TRACE7-7",
            "TRACE2-1",
            "TRACE",
            "RELAY",
            "WIDE",
            "WIDE-1",
            "WIDE2",
        ] {
            let a = with(bad);
            assert!(a.validate().is_err(), "{bad}");
            assert_eq!(a.valid_path_hops(), None, "{bad}");
        }
    }

    #[test]
    fn validate_accepts_custom_digi_path() {
        let a = AprsSettings {
            path: "OE2XZR-10,WIDE2-1".into(),
            ..AprsSettings::default()
        };
        assert_eq!(a.validate(), Ok(()));
        assert_eq!(a.path_hops(), vec!["OE2XZR-10", "WIDE2-1"]);
        let a = AprsSettings {
            path: String::new(),
            ..AprsSettings::default()
        };
        assert_eq!(a.validate(), Ok(()));
        assert!(a.path_hops().is_empty());
    }

    #[test]
    fn position_and_symbol() {
        let a = AprsSettings {
            lat: Some(47.8),
            lon: Some(13.0),
            symbol: "\\k".into(),
            ..AprsSettings::default()
        };
        assert_eq!(
            a.position(),
            Some(Position {
                lat: 47.8,
                lon: 13.0
            })
        );
        assert_eq!(
            a.symbol(),
            Symbol {
                table: '\\',
                code: 'k'
            }
        );
        let a = AprsSettings {
            lat: Some(47.8),
            ..AprsSettings::default()
        };
        assert_eq!(a.position(), None);
    }

    #[test]
    fn roundtrip_toml() {
        let mut s = Settings::default();
        s.aprs.enabled = true;
        s.aprs.lat = Some(47.8);
        s.aprs.lon = Some(13.05);
        s.aprs.tx_ports = vec![1, 2];
        s.map.active = "topo".into();
        let t = toml::to_string(&s).unwrap();
        let back: Settings = toml::from_str(&t).unwrap();
        assert_eq!(back.aprs, s.aprs);
        assert_eq!(back.map, s.map);
    }

    #[test]
    fn partial_map_entries_and_bad_values_still_load() {
        let t = "[aprs]\ninterval_min = 5\n\n[[map.maps]]\nid = \"x\"\n\n[[map.maps.sources]]\nurl = \"http://h/{z}/{x}/{y}.png\"\n";
        let s: Settings = toml::from_str(t).unwrap();
        assert_eq!(s.aprs.interval_min, 5);
        assert!(s.aprs.validate().is_err());
        let d = &s.map.maps[0];
        assert_eq!(
            (d.ext.as_str(), d.max_zoom, d.attribution.as_str()),
            ("png", 18, "")
        );
        assert!(d.sources[0].enabled);
    }

    #[test]
    fn map_look_missing_in_old_files_uses_defaults() {
        let m: MapSettings = toml::from_str("active = \"topo\"\n").unwrap();
        assert_eq!(m.look, MapLook::default());
        let m: MapSettings = toml::from_str("[look]\nmap = 40\n").unwrap();
        assert_eq!((m.look.map, m.look.track), (40, 100));
        // Die alte Vorgabe `waypoint = 0` schaltet die Spurpunkte nicht aus.
        let alt: MapSettings = toml::from_str("[look]\nwaypoint = 0\n").unwrap();
        assert_eq!(alt.look.track_points, 100);
        // Ältere Dateien ohne Werte je Karte: Vorgaben je Karte.
        assert_eq!(m.look.map_bright.get("standard"), Some(&30));
    }
}
