//! Weiterverbindungen über Knoten (Digi/Node) erkennen.
//!
//! Verbindet man sich mit einem Knoten (XNet, FlexNet, TheNetNode …) und
//! von dort weiter, meldet der Knoten das nur als Text:
//! `*** connected to OE2XZR-8` (weiter zur nächsten Station) und
//! `*** reconnected to OE2XZR` (Ziel hat getrennt, zurück beim Knoten).
//! `HopTracker` liest den empfangenen Text zeilenweise mit und führt die
//! Kette der Stationen hinter der eigentlichen Gegenstelle.

use hamterm_ax25::Callsign;

/// Längere Zeilen werden nicht geprüft (Speicher bleibt begrenzt).
const MAX_LINE: usize = 200;

#[derive(Debug)]
pub struct HopTracker {
    /// Gegenstelle der AX.25-Verbindung (erstes Glied der Kette).
    remote: String,
    /// Stationen hinter der Gegenstelle, in Verbindungsreihenfolge.
    hops: Vec<String>,
    /// Angefangene Zeile (ohne `\n`).
    line: String,
    /// Die angefangene Zeile ist zu lang und wird bis `\n` übersprungen.
    skip: bool,
    /// Beim letzten `push` kam eine `reconnected`-Meldung.
    reconnected: bool,
}

impl HopTracker {
    pub fn new(remote: &str) -> HopTracker {
        HopTracker {
            remote: remote.to_string(),
            hops: Vec::new(),
            line: String::new(),
            skip: false,
            reconnected: false,
        }
    }

    /// Verwirft die angefangene Zeile (z. B. den Prompt eines Knotens, nach
    /// dem ein eigener Befehl ging: die Antwort beginnt eine neue Zeile).
    pub fn clear_line(&mut self) {
        self.line.clear();
        self.skip = false;
    }

    /// Hängt `call` an die Kette, als hätte der Knoten `*** connected to
    /// <call>` gemeldet (Ziel nach einem Befehl am Knoten, `!BEFEHL`).
    pub fn push_hop(&mut self, call: &str) -> Option<Vec<String>> {
        self.clear_line();
        self.push(&format!(
            "*** connected to {call}
"
        ))
    }

    pub fn hops(&self) -> &[String] {
        &self.hops
    }

    /// Der letzte `push` enthielt eine `*** reconnected to`-Meldung (die
    /// Kette wurde gekürzt, geleert oder ersetzt).
    pub fn reconnected(&self) -> bool {
        self.reconnected
    }

    /// Nimmt dekodierten Empfangstext (Zeilenende `\n`) auf. Liefert die
    /// neue Kette, wenn sie sich geändert hat.
    pub fn push(&mut self, text: &str) -> Option<Vec<String>> {
        let before = self.hops.clone();
        self.reconnected = false;
        let mut rest = text;
        while let Some(i) = rest.find('\n') {
            self.append(&rest[..i]);
            let line = std::mem::take(&mut self.line);
            if !std::mem::take(&mut self.skip) {
                self.on_line(&line);
            }
            rest = &rest[i + 1..];
        }
        self.append(rest);
        (self.hops != before).then(|| self.hops.clone())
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

    fn on_line(&mut self, line: &str) {
        let Some((reconnect, call)) = parse(line) else {
            return;
        };
        if !reconnect {
            if self.hops.last() != Some(&call) {
                self.hops.push(call);
            }
            return;
        }
        self.reconnected = true;
        if call == self.remote {
            self.hops.clear();
        } else if let Some(i) = self.hops.iter().position(|h| *h == call) {
            self.hops.truncate(i + 1);
        } else {
            // Unbekannter Knoten: dort ist man jetzt.
            self.hops = vec![call];
        }
    }
}

/// `*** connected to CALL` → `(false, CALL)`,
/// `*** reconnected to CALL` → `(true, CALL)`. Groß-/Kleinschreibung egal,
/// das Rufzeichen wird normalisiert (`oe2xzr-0` → `OE2XZR`).
fn parse(line: &str) -> Option<(bool, String)> {
    let rest = line.trim_start().strip_prefix("***")?.trim_start();
    let lower = rest.to_ascii_lowercase();
    let (reconnect, n) = if lower.starts_with("reconnected to ") {
        (true, "reconnected to ".len())
    } else if lower.starts_with("connected to ") {
        (false, "connected to ".len())
    } else {
        return None;
    };
    let token = rest[n..].split_whitespace().next()?;
    // Manche Knoten hängen Satzzeichen oder `:Alias` an.
    let token = token
        .split(':')
        .next()?
        .trim_end_matches(|c: char| !c.is_ascii_alphanumeric());
    let call = Callsign::parse(token).ok()?;
    Some((reconnect, call.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn h(t: &HopTracker) -> Vec<&str> {
        t.hops().iter().map(String::as_str).collect()
    }

    #[test]
    fn xnet_mailbox_and_back() {
        // Ablauf aus dem echten Mitschnitt (OE2XZR → OE2XZR-8 → zurück).
        let mut t = HopTracker::new("OE2XZR");
        assert_eq!(t.push("\nlink setup (14)...\n"), None);
        assert_eq!(
            t.push("*** connected to OE2XZR-8\n"),
            Some(vec!["OE2XZR-8".to_string()])
        );
        assert_eq!(t.push("\nOE2XZR>  35 19 27 39 29\n"), None);
        assert_eq!(t.push("\n*** reconnected to OE2XZR\n=>"), Some(vec![]));
        assert!(h(&t).is_empty());
    }

    #[test]
    fn push_hop_acts_like_connected_line() {
        let mut t = HopTracker::new("OE2XZR");
        t.push("OE2XZR> ");
        assert_eq!(t.push_hop("OE2XZR-8"), Some(vec!["OE2XZR-8".to_string()]));
        assert_eq!(t.push_hop("OE2XZR-8"), None);
    }

    #[test]
    fn chain_and_reconnect_to_middle() {
        let mut t = HopTracker::new("OE2XZR");
        t.push("*** connected to OE5XBL\n");
        t.push("*** connected to OE5DXL\n");
        assert_eq!(h(&t), ["OE5XBL", "OE5DXL"]);
        assert_eq!(
            t.push("*** reconnected to OE5XBL\n"),
            Some(vec!["OE5XBL".to_string()])
        );
        assert!(t.reconnected());
        // Unbekannter Knoten: ersetzt die Kette.
        t.push("*** reconnected to DB0ABC\n");
        assert_eq!(h(&t), ["DB0ABC"]);
        assert!(t.reconnected());
        t.push("*** connected to OE5DXL\n");
        assert!(!t.reconnected());
    }

    #[test]
    fn clear_line_drops_prompt() {
        let mut t = HopTracker::new("OE2XZR");
        assert_eq!(t.push("=>"), None);
        t.clear_line();
        assert_eq!(
            t.push(
                "*** connected to OE2XZR-8
"
            ),
            Some(vec!["OE2XZR-8".to_string()])
        );
    }

    #[test]
    fn line_split_across_blocks() {
        let mut t = HopTracker::new("OE2XZR");
        assert_eq!(t.push("*** conn"), None);
        assert_eq!(t.push("ected to oe2xzr-8"), None);
        assert_eq!(t.push("\n"), Some(vec!["OE2XZR-8".to_string()]));
    }

    #[test]
    fn variants_and_non_matches() {
        let mut t = HopTracker::new("OE2XZR");
        t.push("***CONNECTED to DB0XYZ-1:XYZ1\n");
        assert_eq!(h(&t), ["DB0XYZ-1"]);
        // gleiches Ziel nicht doppelt
        t.push("*** connected to DB0XYZ-1.\n");
        assert_eq!(h(&t), ["DB0XYZ-1"]);
        // keine Meldungen eines Knotens
        for line in [
            "connected to OE1ABC\n",
            "Text *** connected to OE1ABC\n",
            "*** failure with OE1ABC\n",
            "*** busy from OE1ABC\n",
            "*** connected to\n",
            "*** connected to dies-ist-kein-call\n",
        ] {
            assert_eq!(t.push(line), None, "{line:?}");
        }
        assert_eq!(h(&t), ["DB0XYZ-1"]);
    }

    #[test]
    fn overlong_line_is_skipped() {
        let mut t = HopTracker::new("OE2XZR");
        let long = "x".repeat(MAX_LINE + 1);
        assert_eq!(t.push(&long), None);
        assert_eq!(t.push("*** connected to OE1ABC\n"), None);
        assert_eq!(
            t.push("*** connected to OE1ABC\n"),
            Some(vec!["OE1ABC".to_string()])
        );
    }
}
