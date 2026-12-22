//! Prüfung von Webadressen (nur http/https).

/// Nur `http`/`https` mit Host, ohne Zugangsdaten (`user:pw@`) und ohne
/// Steuer- oder Leerzeichen irgendwo in der Adresse.
pub fn validate_url(raw: &str) -> Result<(), String> {
    let err = || "Nur http- und https-Adressen sind erlaubt".to_string();
    if raw.chars().any(|c| c.is_control() || c.is_whitespace()) {
        return Err(err());
    }
    let u = ::url::Url::parse(raw).map_err(|_| err())?;
    if !matches!(u.scheme(), "http" | "https") || u.host_str().is_none_or(str::is_empty) {
        return Err(err());
    }
    // Rohtext selbst prüfen: der Parser ergänzt fehlende Teile großzügig
    // (`https:///x` wird zu Host `x`, `\` gilt als `/`).
    let lower = raw.to_ascii_lowercase();
    let after = lower
        .strip_prefix("https://")
        .or_else(|| lower.strip_prefix("http://"))
        .ok_or_else(err)?;
    let authority = after.split(['/', '?', '#', '\\']).next().unwrap_or("");
    if authority.is_empty()
        || authority.contains('@')
        || !u.username().is_empty()
        || u.password().is_some()
    {
        return Err(err());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn open_url_accepts_only_http_and_https() {
        assert!(validate_url("https://oe5dxl.example.org").is_ok());
        assert!(validate_url("http://example.org/x?y=1").is_ok());
        assert!(validate_url("HTTPS://example.org").is_ok());
        for bad in [
            "javascript:x",
            "file:///C:/Windows/notepad.exe",
            "data:text/html,x",
            "ftp://example.org",
            "https://",
            "https:///x",
            " https://example.org",
            "",
            "mailto:a@b.c",
            "https://a.com\r\nx",
            "https://?x",
            "https://#x",
            "https://@h",
            "https://user:pw@host",
            "https://host/a b",
            "https:javascript:alert(1)",
            "https:\\\\host",
            "https://\\host",
        ] {
            assert!(validate_url(bad).is_err(), "{bad}");
        }
    }
}
