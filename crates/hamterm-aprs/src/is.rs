//! APRS-IS (NET): Bausteine für Adresse, Anmeldung, Filter und Zeilenformat.

/// Standardport für APRS-IS-Clients mit Filter.
pub const DEFAULT_PORT: u16 = 14580;

/// Ergebnis der Server-Antwort auf die Anmeldung.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Logresp {
    Verified,
    Unverified,
}

/// Zerlegt `host`, `host:port`, `[v6]` oder `[v6]:port`.
pub fn parse_server(addr: &str) -> Option<(String, u16)> {
    let addr = addr.trim();
    let (host, port) = if let Some(rest) = addr.strip_prefix('[') {
        let (host, after) = rest.split_once(']')?;
        let port = match after {
            "" => None,
            _ => Some(after.strip_prefix(':')?),
        };
        (host, port)
    } else {
        match addr.split_once(':') {
            Some((host, port)) => (host, Some(port)),
            None => (addr, None),
        }
    };
    if host.is_empty() || host.contains(':') && !addr.starts_with('[') {
        return None;
    }
    let port = match port {
        None => DEFAULT_PORT,
        Some(p) => p.parse::<u16>().ok().filter(|&p| p != 0)?,
    };
    Some((host.to_string(), port))
}

/// Betriebssystem in der Programmkennung: `hamterm(w)` Windows, `hamterm(u)` Linux (Unix),
/// `hamterm(m)` macOS.
pub const OS_TAG: &str = if cfg!(windows) {
    "(w)"
} else if cfg!(target_os = "macos") {
    "(m)"
} else if cfg!(target_os = "linux") {
    "(u)"
} else {
    ""
};

/// Anmeldezeile (mit CRLF), z. B. `user OE2WAO-9 pass 12345 vers hamterm(w) 0.9.5 filter m/150`.
pub fn login_line(call: &str, passcode: Option<&str>, version: &str, filter: &str) -> String {
    let mut line = format!(
        "user {call} pass {} vers hamterm{OS_TAG} {version}",
        passcode.unwrap_or("-1")
    );
    if !filter.is_empty() {
        line.push_str(" filter ");
        line.push_str(filter);
    }
    line.push_str("\r\n");
    line
}

/// Serverfilter: `m/km` mit Passcode, sonst `r/lat/lon/km` um die eigene Position.
pub fn filter(radius_km: u32, verified: bool, pos: Option<(f64, f64)>, extra: &str) -> String {
    let radius = if verified {
        format!("m/{radius_km}")
    } else if let Some((lat, lon)) = pos {
        format!("r/{lat:.4}/{lon:.4}/{radius_km}")
    } else {
        String::new()
    };
    format!("{radius} {}", extra.trim()).trim().to_string()
}

/// Größter Ausschnitt für `area_filter` (Grad Breite, Grad Länge).
pub const AREA_MAX_DEG: (f64, f64) = (10.0, 15.0);

/// Bereichsfilter `a/Nord/West/Süd/Ost` für einen Kartenausschnitt, nach außen
/// auf 0,1° gerundet; `None` bei ungültigen Werten oder einem Ausschnitt
/// größer als `AREA_MAX_DEG` (sonst käme halb Europa herein).
pub fn area_filter(south: f64, west: f64, north: f64, east: f64) -> Option<String> {
    if ![south, west, north, east].iter().all(|v| v.is_finite()) {
        return None;
    }
    let s = ((south * 10.0).floor() / 10.0).max(-90.0);
    let n = ((north * 10.0).ceil() / 10.0).min(90.0);
    let w = ((west * 10.0).floor() / 10.0).max(-180.0);
    let e = ((east * 10.0).ceil() / 10.0).min(180.0);
    if n <= s || e <= w || n - s > AREA_MAX_DEG.0 || e - w > AREA_MAX_DEG.1 {
        return None;
    }
    Some(format!("a/{n:.1}/{w:.1}/{s:.1}/{e:.1}"))
}

/// Wertet `# logresp <call> verified|unverified` aus.
pub fn parse_logresp(line: &[u8], call: &str) -> Option<Logresp> {
    let text = String::from_utf8_lossy(line);
    let mut tokens = text.split_whitespace();
    if tokens.next()? != "#" || tokens.next()? != "logresp" {
        return None;
    }
    if !tokens.next()?.eq_ignore_ascii_case(call) {
        return None;
    }
    let state = tokens.next()?;
    // „unverified“ zuerst prüfen, „verified“ ist darin nicht Präfix.
    if state.starts_with("unverified") {
        Some(Logresp::Unverified)
    } else if state.starts_with("verified") {
        Some(Logresp::Verified)
    } else {
        None
    }
}

/// Zeile zum Senden ins NET (mit CRLF).
pub fn net_line(src: &str, dest: &str, info: &str) -> String {
    format!("{src}>{dest},TCPIP*:{info}\r\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn area_filter_rounds_outward_and_limits() {
        assert_eq!(
            area_filter(46.37, 9.53, 49.02, 17.16).as_deref(),
            Some("a/49.1/9.5/46.3/17.2")
        );
        assert_eq!(area_filter(40.0, 0.0, 51.0, 10.0), None, "zu hoch");
        assert_eq!(area_filter(45.0, 0.0, 50.0, 16.0), None, "zu breit");
        assert_eq!(area_filter(48.0, 13.0, 47.0, 14.0), None);
        assert_eq!(area_filter(f64::NAN, 13.0, 47.0, 14.0), None);
    }

    #[test]
    fn server_defaults_port() {
        assert_eq!(
            parse_server("euro.aprs2.net"),
            Some(("euro.aprs2.net".into(), 14580))
        );
        assert_eq!(
            parse_server("aprs.oe2xzr.hamnet.radio:14580"),
            Some(("aprs.oe2xzr.hamnet.radio".into(), 14580))
        );
        assert_eq!(
            parse_server("[2001:db8::1]:10152"),
            Some(("2001:db8::1".into(), 10152))
        );
        assert_eq!(
            parse_server("[2001:db8::1]"),
            Some(("2001:db8::1".into(), 14580))
        );
        assert_eq!(parse_server(" host:1 "), Some(("host".into(), 1)));
        for bad in [
            "",
            "  ",
            "host:",
            "host:99999",
            "host:0",
            ":14580",
            "2001:db8::1",
            "[]",
            "[::1",
        ] {
            assert_eq!(parse_server(bad), None, "{bad}");
        }
    }

    #[test]
    fn login_with_and_without_passcode() {
        assert_eq!(
            login_line("OE2WAO-9", Some("12345"), "0.9.5", "m/150"),
            format!("user OE2WAO-9 pass 12345 vers hamterm{OS_TAG} 0.9.5 filter m/150\r\n")
        );
        assert_eq!(
            login_line("OE2WAO-9", None, "0.9.5", "m/150"),
            format!("user OE2WAO-9 pass -1 vers hamterm{OS_TAG} 0.9.5 filter m/150\r\n")
        );
        assert!(login_line("OE2WAO-9", None, "0.9.5", "")
            .ends_with(&format!("vers hamterm{OS_TAG} 0.9.5\r\n")));
        #[cfg(windows)]
        assert!(login_line("OE2WAO-9", None, "0.9.5", "").contains("vers hamterm(w) 0.9.5"));
    }

    #[test]
    fn filter_variants() {
        assert_eq!(filter(150, true, Some((47.8, 13.04)), "p/OE"), "m/150 p/OE");
        assert_eq!(filter(150, true, None, ""), "m/150");
        assert_eq!(
            filter(150, false, Some((47.8, 13.04)), ""),
            "r/47.8000/13.0400/150"
        );
        assert_eq!(filter(150, false, None, ""), "");
        assert_eq!(filter(150, false, None, " p/OE "), "p/OE");
    }

    #[test]
    fn logresp_parsing() {
        assert_eq!(
            parse_logresp(b"# logresp OE2WAO-9 verified, server T2AUSTRIA", "OE2WAO-9"),
            Some(Logresp::Verified)
        );
        assert_eq!(
            parse_logresp(b"# logresp oe2wao-9 unverified, server X", "OE2WAO-9"),
            Some(Logresp::Unverified)
        );
        assert_eq!(parse_logresp(b"# aprsc 2.1.14", "OE2WAO-9"), None);
        assert_eq!(
            parse_logresp(b"# logresp DL1ABC verified, server X", "OE2WAO-9"),
            None
        );
    }

    #[test]
    fn net_line_format() {
        assert_eq!(
            net_line("OE2WAO-9", "APHMTM", "!4748.21N/01302.59E-x"),
            "OE2WAO-9>APHMTM,TCPIP*:!4748.21N/01302.59E-x\r\n"
        );
    }
}
