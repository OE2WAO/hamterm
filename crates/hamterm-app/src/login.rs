//! Anmeldeabfragen von Mailboxen und Knoten erkennen und beantworten.
//!
//! Reine Logik ohne I/O: `detect` erkennt eine Abfrage in einer Textzeile,
//! `numbers_answer` bildet die Antwort auf eine Zahlenabfrage und
//! `LineWatch` zerlegt den Empfangstext in Zeilen.

use rand::Rng;
use serde::{Deserialize, Serialize};
use zeroize::Zeroizing;

/// Längere Zeilen werden nicht geprüft (Speicher bleibt begrenzt).
const MAX_LINE: usize = 200;

/// Füllzeichen der Zahlenantwort (unabhängig vom Passwort).
const FILLER: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789";

/// Anmeldeverfahren einer Station.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LoginMethod {
    #[default]
    None,
    Password,
    Numbers,
}

impl LoginMethod {
    pub fn as_str(self) -> &'static str {
        match self {
            LoginMethod::None => "none",
            LoginMethod::Password => "password",
            LoginMethod::Numbers => "numbers",
        }
    }

    /// Unbekannte Werte ergeben `None`.
    pub fn parse(s: &str) -> LoginMethod {
        match s {
            "password" => LoginMethod::Password,
            "numbers" => LoginMethod::Numbers,
            _ => LoginMethod::None,
        }
    }
}

/// Erkannte Abfrage.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Prompt {
    /// Positionen (ab 1) der gefragten Passwortzeichen.
    Numbers(Vec<usize>),
    Password,
    User,
}

/// Prüft eine Zeile (ohne Zeilenende) auf eine Abfrage des Verfahrens.
pub fn detect(method: LoginMethod, line: &str) -> Option<Prompt> {
    match method {
        LoginMethod::None => None,
        LoginMethod::Numbers => detect_numbers(line).map(Prompt::Numbers),
        LoginMethod::Password => {
            let lower = line.trim_end().to_lowercase();
            if ["password:", "passwort:", "pw:"]
                .iter()
                .any(|p| lower.ends_with(p))
            {
                Some(Prompt::Password)
            } else if ["login:", "user:", "username:", "benutzer:"]
                .iter()
                .any(|p| lower.ends_with(p))
            {
                Some(Prompt::User)
            } else {
                None
            }
        }
    }
}

/// Optionales Präfix (Nicht-Leerzeichen, endet auf `>` oder `:`), dann
/// 3 bis 8 Zahlen mit je 1 bis 3 Ziffern, sonst nichts.
fn detect_numbers(line: &str) -> Option<Vec<usize>> {
    let mut tokens = line.split_whitespace().peekable();
    if let Some(first) = tokens.peek() {
        if first.ends_with('>') || first.ends_with(':') {
            tokens.next();
        }
    }
    let mut nums = Vec::new();
    for t in tokens {
        if t.is_empty() || t.len() > 3 || !t.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        nums.push(t.parse().ok()?);
    }
    (3..=8).contains(&nums.len()).then_some(nums)
}

/// Antwort auf eine Zahlenabfrage: Lösung eingebettet in Zufallsfolge.
///
/// Die Lösung (Zeichen an den Positionen, Zählung ab 1) steht an zufälliger
/// Stelle in einer Folge von 20 bis 40 Zeichen. Die Füllung stammt aus einem
/// festen Alphabet (A–Z, a–z, 0–9), unabhängig vom Passwort und nie ein
/// Leerzeichen. Fehlertexte enthalten weder Zeichen noch Länge des Passworts.
pub fn numbers_answer<R: Rng>(
    secret: &str,
    positions: &[usize],
    rng: &mut R,
) -> Result<Zeroizing<String>, String> {
    let chars: Zeroizing<Vec<char>> = Zeroizing::new(secret.chars().collect());
    if chars.is_empty() {
        return Err("kein Passwort gespeichert".to_string());
    }
    if positions.is_empty() {
        return Err("keine Positionen in der Abfrage".to_string());
    }
    let mut solution: Zeroizing<Vec<char>> = Zeroizing::new(Vec::with_capacity(positions.len()));
    for &p in positions {
        if p == 0 || p > chars.len() {
            // Ohne Länge: der Text erscheint in Monitor und Terminal.
            return Err(format!("Position {p} liegt außerhalb des Passworts"));
        }
        solution.push(chars[p - 1]);
    }
    let total = rng.gen_range(20..=40usize).max(solution.len());
    let start = rng.gen_range(0..=total - solution.len());
    let mut out = Zeroizing::new(String::with_capacity(total * 4));
    for i in 0..total {
        if i == start {
            out.extend(solution.iter());
        }
        if i < total - solution.len() {
            out.push(FILLER[rng.gen_range(0..FILLER.len())] as char);
        }
    }
    Ok(out)
}

/// Zeilenpuffer für Empfangstext.
#[derive(Debug, Default)]
pub struct LineWatch {
    line: String,
    skip: bool,
}

impl LineWatch {
    pub fn new() -> LineWatch {
        LineWatch::default()
    }

    /// Nimmt Text auf (Zeilenende `\n`) und liefert die fertigen Zeilen.
    /// Zu lange Zeilen werden bis zum nächsten `\n` übersprungen.
    pub fn push(&mut self, text: &str) -> Vec<String> {
        let mut done = Vec::new();
        let mut rest = text;
        while let Some(i) = rest.find('\n') {
            self.append(&rest[..i]);
            let line = std::mem::take(&mut self.line);
            if !std::mem::take(&mut self.skip) {
                done.push(line);
            }
            rest = &rest[i + 1..];
        }
        self.append(rest);
        done
    }

    /// Angefangene letzte Zeile.
    pub fn partial(&self) -> &str {
        &self.line
    }

    pub fn clear(&mut self) {
        self.line.clear();
        self.skip = false;
    }

    fn append(&mut self, s: &str) {
        if self.skip {
            return;
        }
        if self.line.len() + s.len() > MAX_LINE {
            self.line.clear();
            self.skip = true;
        } else {
            self.line.push_str(s);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rand::rngs::StdRng;
    use rand::SeedableRng;

    #[test]
    fn method_roundtrip() {
        for m in [
            LoginMethod::None,
            LoginMethod::Password,
            LoginMethod::Numbers,
        ] {
            assert_eq!(LoginMethod::parse(m.as_str()), m);
        }
        assert_eq!(LoginMethod::parse("quatsch"), LoginMethod::None);
        assert_eq!(
            serde_json::to_string(&LoginMethod::Numbers).unwrap(),
            "\"numbers\""
        );
    }

    #[test]
    fn detects_openbcm_challenge() {
        assert_eq!(
            detect(LoginMethod::Numbers, "OE2XZR>  35 19 27 39 29"),
            Some(Prompt::Numbers(vec![35, 19, 27, 39, 29]))
        );
        assert_eq!(
            detect(LoginMethod::Numbers, "12 3 45 6 7"),
            Some(Prompt::Numbers(vec![12, 3, 45, 6, 7]))
        );
    }

    #[test]
    fn rejects_non_challenges() {
        for line in [
            "2(OE2WAO)-->",
            " 114 GUEST  19.12.25 20:03    348  OE2XZR",
            "1 2",
            "1 2 3 4 5 6 7 8 9",
            "OE2XZR> 1234 5 6 7 8",
        ] {
            assert_eq!(detect(LoginMethod::Numbers, line), None, "{line:?}");
        }
        assert_eq!(
            detect(LoginMethod::Password, "OE2XZR>  35 19 27 39 29"),
            None
        );
        assert_eq!(detect(LoginMethod::None, "Password:"), None);
    }

    #[test]
    fn detects_password_prompts() {
        for line in ["Password:", "Passwort: ", "Your PW:"] {
            assert_eq!(
                detect(LoginMethod::Password, line),
                Some(Prompt::Password),
                "{line:?}"
            );
        }
        assert_eq!(detect(LoginMethod::Password, "Login:"), Some(Prompt::User));
        assert_eq!(
            detect(LoginMethod::Password, "Passwords are case sensitive"),
            None
        );
        assert_eq!(detect(LoginMethod::Numbers, "Password:"), None);
    }

    #[test]
    fn numbers_answer_embeds_solution() {
        let mut lens = std::collections::HashSet::new();
        let mut offsets = std::collections::HashSet::new();
        for seed in 0..200 {
            let mut rng = StdRng::seed_from_u64(seed);
            let a = numbers_answer("ÄÖ!§$%&/()", &[1, 3, 10], &mut rng).unwrap();
            assert!((20..=40).contains(&a.chars().count()), "{}", a.len());
            let off = a.find("Ä!)");
            // Füllung aus festem Alphabet, unabhängig vom Passwort.
            let filler: String = a.replacen("Ä!)", "", 1);
            assert!(
                filler.chars().all(|c| c.is_ascii_alphanumeric()),
                "{filler:?}"
            );
            // Teilfolge kann zufällig auch in der Füllung vorkommen, Lage ist egal.
            assert!(off.is_some());
            lens.insert(a.len());
            offsets.insert(off.unwrap());
        }
        assert!(lens.len() > 5);
        assert!(offsets.len() > 5);
    }

    #[test]
    fn numbers_answer_rejects_bad_positions() {
        let mut rng = StdRng::seed_from_u64(1);
        let e0 = numbers_answer("ÖÜ§%&$", &[1, 0], &mut rng).unwrap_err();
        let e1 = numbers_answer("ÄÖÜ§%&$~@#", &[11], &mut rng).unwrap_err();
        let e2 = numbers_answer("", &[1], &mut rng).unwrap_err();
        assert!(!e0.is_empty() && !e1.is_empty() && !e2.is_empty());
        for c in "ÖÜ§%&$".chars() {
            assert!(!e0.contains(c), "{e0:?}");
        }
        for c in "ÄÖÜ§%&$~@#".chars() {
            assert!(!e1.contains(c), "{e1:?}");
        }
        // Auch die Länge des Passworts verrät der Fehlertext nicht.
        assert!(!e1.contains("10"), "{e1:?}");
        assert!(!e1.contains("Länge"), "{e1:?}");
    }

    #[test]
    fn numbers_answer_counts_chars_not_bytes() {
        let mut rng = StdRng::seed_from_u64(1);
        let a = numbers_answer("äbc", &[1], &mut rng).unwrap();
        assert!(a.contains('ä'));
        assert!(numbers_answer("äbc", &[3], &mut rng).is_ok());
        assert!(numbers_answer("äbc", &[4], &mut rng).is_err());
    }

    #[test]
    fn filler_never_uses_space() {
        for seed in 0..100 {
            let mut rng = StdRng::seed_from_u64(seed);
            let a = numbers_answer("a b", &[1], &mut rng).unwrap();
            assert_eq!(a.matches(' ').count(), 0, "{a:?}");
        }
        // Lösung darf ein Leerzeichen enthalten.
        let mut rng = StdRng::seed_from_u64(3);
        let a = numbers_answer("a b", &[2], &mut rng).unwrap();
        assert_eq!(a.matches(' ').count(), 1);
    }

    #[test]
    fn filler_fallback_when_only_spaces() {
        let mut rng = StdRng::seed_from_u64(5);
        let a = numbers_answer("   ", &[1], &mut rng).unwrap();
        assert!(a.chars().count() >= 20);
        assert_eq!(a.matches(' ').count(), 1);
    }

    #[test]
    fn line_watch_splits_and_keeps_partial() {
        let mut w = LineWatch::new();
        let lines = w.push("\nOE2XZR>  35 19 27 39 29\nPass");
        assert_eq!(
            lines,
            vec!["".to_string(), "OE2XZR>  35 19 27 39 29".to_string()]
        );
        assert_eq!(w.partial(), "Pass");
        assert!(w.push("word:").is_empty());
        assert_eq!(w.partial(), "Password:");
        w.clear();
        assert_eq!(w.partial(), "");
    }

    #[test]
    fn line_watch_skips_overlong_line() {
        let mut w = LineWatch::new();
        assert!(w.push(&"x".repeat(MAX_LINE + 1)).is_empty());
        assert_eq!(w.partial(), "");
        assert!(w.push("yy\n").is_empty());
        assert_eq!(w.push("ok\n"), vec!["ok".to_string()]);
    }
}
