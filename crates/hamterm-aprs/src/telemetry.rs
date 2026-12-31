//! Messwerte im Kommentar einer Bake: ausgeschriebene Werte, wie sie
//! Radiosonden-Empfänger und Igates anhängen (`Clb=4.9m/s p=558.9hPa
//! t=-15.5C h=27.6% batt=2.7V`), und Kurzform-Telemetrie `|ss11…|` (Base91).

/// Messwerte eines Kommentars; fehlende sind `None` bzw. leer.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Telemetry {
    /// Steigrate (m/s), Sinken negativ.
    pub climb_ms: Option<f32>,
    pub press_hpa: Option<f32>,
    pub temp_c: Option<f32>,
    pub hum_pct: Option<f32>,
    pub volt: Option<f32>,
    /// Kanäle 1 bis 5 der Kurzform (Rohwerte 0–8280).
    pub analog: Vec<u16>,
}

/// Zahl am Anfang von `s` und der Rest dahinter.
fn number(s: &str) -> Option<(f32, &str)> {
    let sign = usize::from(s.starts_with(['-', '+']));
    let len = s[sign..]
        .find(|c: char| !c.is_ascii_digit() && c != '.')
        .unwrap_or(s.len() - sign);
    let (n, rest) = s.split_at(sign + len);
    Some((n.parse().ok()?, rest))
}

/// Erster Wert `Name=Zahl Einheit` (auch mit `:`) im Bereich `range`. Name und
/// Einheit müssen für sich stehen, damit nicht irgendein Text gemeint ist.
fn value(
    text: &str,
    names: &[&str],
    unit: &str,
    range: std::ops::RangeInclusive<f32>,
) -> Option<f32> {
    for (i, _) in text.match_indices(['=', ':']) {
        let before = text[..i].trim_end();
        let named = names.iter().any(|n| {
            before
                .strip_suffix(n)
                .is_some_and(|p| !p.ends_with(|c: char| c.is_alphanumeric()))
        });
        if !named {
            continue;
        }
        let Some((v, rest)) = number(text[i + 1..].trim_start()) else {
            continue;
        };
        // Gradzeichen kommen je nach Zeichensatz verschieden an.
        let rest = rest.trim_start_matches(|c: char| c == ' ' || !c.is_ascii());
        let unit_ok = rest
            .strip_prefix(unit)
            .is_some_and(|r| !r.starts_with(|c: char| c.is_ascii_alphanumeric()));
        if unit_ok && range.contains(&v) {
            return Some(v);
        }
    }
    None
}

/// Kurzform `|ss1122…|`: Zähler, bis zu fünf Kanäle, danach evtl. Schaltzustände.
fn base91(text: &str) -> Option<Vec<u16>> {
    let parts: Vec<&str> = text.split('|').collect();
    // Nur Teile zwischen zwei Strichen.
    let inner = parts.get(1..parts.len().checked_sub(1)?)?;
    let part = inner.iter().find(|p| {
        (4..=14).contains(&p.len())
            && p.len() % 2 == 0
            && p.bytes().all(|b| (b'!'..=b'{').contains(&b))
    })?;
    let vals = part
        .as_bytes()
        .chunks(2)
        .map(|c| u16::from(c[0] - 33) * 91 + u16::from(c[1] - 33));
    Some(vals.skip(1).take(5).collect())
}

/// Liest die Messwerte aus dem Kommentar einer Bake.
pub fn from_comment(text: &str) -> Telemetry {
    Telemetry {
        climb_ms: value(text, &["Clb"], "m/s", -200.0..=200.0),
        press_hpa: value(text, &["p", "Pres"], "hPa", 0.1..=1100.0),
        temp_c: value(text, &["t", "T", "Temp"], "C", -100.0..=100.0),
        hum_pct: value(text, &["h", "Hum"], "%", 0.0..=100.0),
        volt: value(
            text,
            &["batt", "Batt", "bat", "Bat", "U", "Voltage"],
            "V",
            0.0..=100.0,
        ),
        analog: base91(text).unwrap_or_default(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sonde_comment() {
        let t = from_comment(
            "Clb=-9.2m/s p=130.9hPa t=-58.8C h=6.0% 402.70MHz Type=RS41-SGP batt=2.7V rssi=-90dB",
        );
        assert_eq!(t.climb_ms, Some(-9.2));
        assert_eq!(t.press_hpa, Some(130.9));
        assert_eq!(t.temp_c, Some(-58.8));
        assert_eq!(t.hum_pct, Some(6.0));
        assert_eq!(t.volt, Some(2.7));
        assert!(t.analog.is_empty());
    }

    #[test]
    fn other_spellings() {
        assert_eq!(
            from_comment("WX3in1Plus2.0 U=14.0V,T=5.0C").volt,
            Some(14.0)
        );
        assert_eq!(
            from_comment("WX3in1Plus2.0 U=14.0V,T=5.0C").temp_c,
            Some(5.0)
        );
        assert_eq!(from_comment("Sys-Voltage:  24.4V ").volt, Some(24.4));
        assert_eq!(from_comment("Temp: 2.4°C * Hum: 78.9%").temp_c, Some(2.4));
        assert_eq!(
            from_comment("Temp: 2.4\u{fffd}C * Hum: 78.9%").hum_pct,
            Some(78.9)
        );
        assert_eq!(from_comment("/IGATE U=13.7V.").volt, Some(13.7));
    }

    /// Ohne passende Einheit oder als Teil eines Wortes ist es kein Messwert.
    #[test]
    fn plain_text_is_no_value() {
        for s in [
            "",
            "t=",
            "U=",
            "Pump=90mA 9.1V",
            "shift=5C",
            "t=12Cable",
            "t=5",
            "p=375.5",
            "h=250%",
            "t=999C",
            "TxOff=3h",
            "438.0125MHz +0.0MHz",
            "=|:",
            "t=-C",
            "U=1.2.3V",
        ] {
            assert_eq!(from_comment(s), Telemetry::default(), "{s}");
        }
    }

    #[test]
    fn base91_channels() {
        // Beispiel aus der Beschreibung des Verfahrens: „|ss11|“ mit Zähler und
        // einem Kanal; „!!“ ist 0, „!\"“ ist 1, „{{“ der größte Wert.
        assert_eq!(from_comment("LoRa |!!!\"|").analog, vec![1]);
        assert_eq!(from_comment("|!!{{\"!|x").analog, vec![8280, 91]);
        // Fünf Kanäle und die Schaltzustände: nur die Kanäle.
        assert_eq!(from_comment("|!!!!!!!!!!!!!!|").analog.len(), 5);
        for s in ["|", "||", "|abc|", "|ab|", "|!!!\"", "| !!!|", "a|b"] {
            assert!(from_comment(s).analog.is_empty(), "{s}");
        }
    }
}
