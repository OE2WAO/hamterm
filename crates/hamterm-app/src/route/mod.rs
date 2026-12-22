//! Pfad zu einer Gegenstelle: Digipeater (`V`) und Knoten-Kette.
//!
//! Gemeinsam für Kontakte, „Neue Verbindung“ und Mail über Funk.
//! Einträge durch Komma und/oder Leerzeichen getrennt, Groß/Klein egal:
//! - Ein Eintrag ohne `V` ist ein **Knoten**: hamterm verbindet sich zu ihm
//!   und gibt dort den Connect zum nächsten Eintrag.
//! - `V <Rufzeichen>` ist ein **Digipeater** für den nächsten Eintrag (Knoten
//!   oder, wenn keiner mehr folgt, das Ziel); höchstens 8 je Schritt.
//!
//! - `!BEFEHL` (als letzter Eintrag) ist ein **Befehl am Knoten**: statt
//!   `C <Ziel>` wird `BEFEHL` am vorherigen Knoten gesendet (z. B.
//!   `OE2XZR, !BBS`); das Ziel ist dann der Name der Anwendung.
//!
//! Erster Schritt: AX.25-Verbindung zum ersten Knoten (bzw. zum Ziel) mit
//! seinen Digis im Adressfeld; jeder weitere: `C <Rufzeichen>` bzw.
//! `C <Rufzeichen> V <D1>,<D2>` am vorherigen Knoten.

pub mod contacts;
pub mod step;

use hamterm_ax25::Callsign;

/// Höchstzahl der V-Digipeater je Schritt (AX.25).
pub const MAX_DIGIS: usize = 8;

/// Ein Schritt des Pfads: Station und die Digipeater auf dem Weg dorthin.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Hop {
    pub call: String,
    pub digis: Vec<String>,
    /// `Some(befehl)`: nur beim letzten Schritt; am vorherigen Knoten wird
    /// `befehl` gesendet (Groß/Klein bleibt); `call` ist dann der Name des Ziels.
    pub app: Option<String>,
}

/// Zerlegter Pfad samt Ziel. `hops` ist nie leer; der letzte Schritt ist
/// das Ziel, alle davor sind Knoten.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Route {
    pub hops: Vec<Hop>,
}

impl Route {
    /// Erster Schritt (AX.25-Verbindung).
    pub fn first(&self) -> &Hop {
        &self.hops[0]
    }

    /// Rufzeichen des Ziels.
    pub fn target(&self) -> &str {
        &self.hops[self.hops.len() - 1].call
    }

    /// Knoten (alle Schritte vor dem Ziel), in Reihenfolge.
    pub fn nodes(&self) -> impl Iterator<Item = &str> {
        self.hops[..self.hops.len() - 1]
            .iter()
            .map(|h| h.call.as_str())
    }

    /// Das Ziel wird über einen Befehl am letzten Knoten erreicht (`!BEFEHL`).
    pub fn reaches_by_command(&self) -> bool {
        self.hops[self.hops.len() - 1].app.is_some()
    }

    /// Nur ein Schritt (direkt oder nur über Digipeater).
    pub fn is_direct(&self) -> bool {
        self.hops.len() == 1
    }

    /// Pfad in einheitlicher Schreibweise (ohne Ziel), z. B.
    /// `V DB0ABC, OE2XGR, V DB0XYZ, OE2XZR`; leer bei direkter Verbindung.
    pub fn text(&self) -> String {
        let mut parts: Vec<String> = Vec::new();
        for (i, h) in self.hops.iter().enumerate() {
            parts.extend(h.digis.iter().map(|d| format!("V {d}")));
            if i + 1 < self.hops.len() {
                parts.push(h.call.clone());
            } else if let Some(cmd) = &h.app {
                parts.push(format!("!{cmd}"));
            }
        }
        parts.join(", ")
    }
}

/// Befehl am Knoten für den Schritt `hop`: bei `!BEFEHL` der Befehl selbst,
/// sonst `C <Rufzeichen>` bzw. mit Digipeatern `C <Rufzeichen> V <D1>,<D2>`.
pub fn hop_command(hop: &Hop) -> String {
    if let Some(cmd) = &hop.app {
        return cmd.clone();
    }
    if hop.digis.is_empty() {
        format!("C {}", hop.call)
    } else {
        format!("C {} V {}", hop.call, hop.digis.join(","))
    }
}

/// Prüft ein Rufzeichen (mit SSID; jedes gültige AX.25-Rufzeichen, auch
/// Aliasse wie `SALZBG` oder `RELAY`) und liefert es in Großbuchstaben.
fn call(word: &str) -> Result<String, String> {
    let w = word.to_ascii_uppercase();
    match Callsign::parse(&w) {
        Ok(_) => Ok(w),
        Err(_) => Err(format!("Ungültiges Rufzeichen „{word}“")),
    }
}

/// Liest den Pfad `path` (Schreibweise siehe Modul) zum Ziel `target`.
/// Fehler: Ziel fehlt („Gegenstelle fehlt“), `V` ohne folgendes Rufzeichen,
/// mehr als 8 Digipeater je Schritt, ungültiges Rufzeichen.
pub fn parse_path(path: &str, target: &str) -> Result<Route, String> {
    let target = target.trim();
    if target.is_empty() {
        return Err("Gegenstelle fehlt".into());
    }
    let target = call(target)?;
    let words: Vec<&str> = path
        .split(|c: char| c == ',' || c.is_whitespace())
        .filter(|w| !w.is_empty())
        .collect();
    let mut hops = Vec::new();
    let mut digis: Vec<String> = Vec::new();
    let mut app: Option<String> = None;
    let mut i = 0;
    while i < words.len() {
        if words[i].eq_ignore_ascii_case("v") {
            let Some(next) = words.get(i + 1) else {
                return Err("Rufzeichen nach V fehlt".into());
            };
            if digis.len() >= MAX_DIGIS {
                return Err(format!(
                    "Höchstens {MAX_DIGIS} Digipeater (V) je Schritt erlaubt"
                ));
            }
            digis.push(call(next)?);
            i += 2;
        } else if let Some(cmd) = words[i].strip_prefix('!') {
            if cmd.is_empty() {
                return Err("Befehl nach ! fehlt".into());
            }
            if hops.is_empty() {
                return Err("Befehl am Knoten braucht einen Knoten davor".into());
            }
            if !digis.is_empty() {
                return Err("Vor einem Befehl am Knoten ist kein V erlaubt".into());
            }
            if i + 1 < words.len() {
                return Err("Befehl am Knoten muss der letzte Eintrag sein".into());
            }
            app = Some(cmd.to_string());
            i += 1;
        } else {
            hops.push(Hop {
                call: call(words[i])?,
                digis: std::mem::take(&mut digis),
                app: None,
            });
            i += 1;
        }
    }
    hops.push(Hop {
        call: target,
        digis,
        app,
    });
    Ok(Route { hops })
}

/// Prüft einen Pfad ohne Ziel (z. B. beim Speichern eines Kontakts) und
/// liefert ihn in einheitlicher Schreibweise (leer bleibt leer).
pub fn normalize_path(path: &str, target: &str) -> Result<String, String> {
    if path.trim().is_empty() {
        return Ok(String::new());
    }
    parse_path(path, target).map(|r| r.text())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hop(call: &str, digis: &[&str]) -> Hop {
        Hop {
            call: call.into(),
            digis: digis.iter().map(|d| d.to_string()).collect(),
            app: None,
        }
    }

    fn commands(r: &Route) -> Vec<String> {
        r.hops[1..].iter().map(hop_command).collect()
    }

    #[test]
    fn design_examples() {
        // `V DB0ABC, V DB0XYZ, OE2XGR, OE2XZR` → AX.25 zu OE2XGR via
        // DB0ABC,DB0XYZ; dort `C OE2XZR`; dort `C OE2XZR-8`.
        let r = parse_path("V DB0ABC, V DB0XYZ, OE2XGR, OE2XZR", "OE2XZR-8").unwrap();
        assert_eq!(r.first(), &hop("OE2XGR", &["DB0ABC", "DB0XYZ"]));
        assert_eq!(commands(&r), vec!["C OE2XZR", "C OE2XZR-8"]);
        assert_eq!(r.target(), "OE2XZR-8");
        assert_eq!(r.nodes().collect::<Vec<_>>(), vec!["OE2XGR", "OE2XZR"]);
        // `OE2XGR, V DB0XYZ, OE2XZR` → AX.25 zu OE2XGR; dort
        // `C OE2XZR V DB0XYZ`; dort `C OE2XZR-8`.
        let r = parse_path("OE2XGR, V DB0XYZ, OE2XZR", "OE2XZR-8").unwrap();
        assert_eq!(r.first(), &hop("OE2XGR", &[]));
        assert_eq!(commands(&r), vec!["C OE2XZR V DB0XYZ", "C OE2XZR-8"]);
        // `V DB0ABC` → AX.25 zu OE2XZR-8 via DB0ABC.
        let r = parse_path("V DB0ABC", "OE2XZR-8").unwrap();
        assert!(r.is_direct());
        assert_eq!(r.first(), &hop("OE2XZR-8", &["DB0ABC"]));
        // `OE2XZR, V DB0XYZ` → AX.25 zu OE2XZR; dort `C OE2XZR-8 V DB0XYZ`.
        let r = parse_path("OE2XZR, V DB0XYZ", "OE2XZR-8").unwrap();
        assert_eq!(r.first(), &hop("OE2XZR", &[]));
        assert_eq!(commands(&r), vec!["C OE2XZR-8 V DB0XYZ"]);
        // Mehrere Digis am späteren Schritt.
        let r = parse_path("oe2xgr v db0a v db0b oe2xzr", "OE2XZR-8").unwrap();
        assert_eq!(commands(&r), vec!["C OE2XZR V DB0A,DB0B", "C OE2XZR-8"]);
    }

    #[test]
    fn text_is_canonical_and_round_trips() {
        let r = parse_path("v db0abc  v db0xyz,oe2xgr ,, OE2XZR v db0q", "oe2xzr-8").unwrap();
        assert_eq!(r.text(), "V DB0ABC, V DB0XYZ, OE2XGR, OE2XZR, V DB0Q");
        assert_eq!(parse_path(&r.text(), "OE2XZR-8").unwrap(), r);
        assert_eq!(parse_path("", "OE2XZR-8").unwrap().text(), "");
        assert_eq!(normalize_path("  ", "OE2XZR-8").unwrap(), "");
        assert_eq!(
            normalize_path("oe2xgr", "OE2XZR-8").unwrap(),
            "OE2XGR".to_string()
        );
    }

    /// Aliasse von Knoten und Digis (ohne Ziffer) sind gültige Rufzeichen.
    #[test]
    fn aliases_are_accepted() {
        let r = parse_path("V relay, salzbg", "ECHO").unwrap();
        assert_eq!(r.first(), &hop("SALZBG", &["RELAY"]));
        assert_eq!(r.target(), "ECHO");
        let r = parse_path("V WIDE2-2", "salzbg-1").unwrap();
        assert_eq!(r.first(), &hop("SALZBG-1", &["WIDE2-2"]));
    }

    #[test]
    fn app_entry_after_node() {
        let r = parse_path("OE2XZR, !BBS", "OE2XZR-8").unwrap();
        assert_eq!(r.hops.len(), 2);
        assert_eq!(
            r.hops[1],
            Hop {
                call: "OE2XZR-8".into(),
                digis: vec![],
                app: Some("BBS".into())
            }
        );
        assert!(r.reaches_by_command());
        assert_eq!(r.text(), "OE2XZR, !BBS");
        assert_eq!(hop_command(&r.hops[1]), "BBS");
        assert_eq!(r.nodes().collect::<Vec<_>>(), vec!["OE2XZR"]);
        assert!(!parse_path("OE2XZR", "OE2XZR-8")
            .unwrap()
            .reaches_by_command());
    }

    #[test]
    fn app_entry_keeps_case_and_errors() {
        assert_eq!(
            parse_path("OE2XZR !bpqBBS", "X1X").unwrap().hops[1]
                .app
                .as_deref(),
            Some("bpqBBS")
        );
        assert_eq!(
            parse_path("!BBS", "X1X").unwrap_err(),
            "Befehl am Knoten braucht einen Knoten davor"
        );
        assert_eq!(
            parse_path("OE2XZR, !BBS, OE5XBL", "X1X").unwrap_err(),
            "Befehl am Knoten muss der letzte Eintrag sein"
        );
        assert_eq!(
            parse_path("OE2XZR, V DB0ABC, !BBS", "X1X").unwrap_err(),
            "Vor einem Befehl am Knoten ist kein V erlaubt"
        );
        assert_eq!(
            parse_path("OE2XZR, !", "X1X").unwrap_err(),
            "Befehl nach ! fehlt"
        );
    }

    #[test]
    fn normalize_keeps_app() {
        assert_eq!(
            normalize_path("oe2xzr !BBS", "X1X").unwrap(),
            "OE2XZR, !BBS"
        );
    }

    #[test]
    fn empty_path_is_direct() {
        let r = parse_path("", "oe2xzr-8").unwrap();
        assert!(r.is_direct());
        assert_eq!(r.first(), &hop("OE2XZR-8", &[]));
        assert_eq!(r.nodes().count(), 0);
    }

    #[test]
    fn errors() {
        let e = parse_path(&"V DB0AA ".repeat(9), "OE2XZR-8").unwrap_err();
        assert!(e.contains("Höchstens 8"), "{e}");
        assert!(parse_path(&"V DB0AA ".repeat(8), "OE2XZR-8").is_ok());
        // Je Schritt gezählt: 8 vor dem Knoten und 8 danach gehen.
        let p = format!("{}OE2XGR {}", "V DB0AA ".repeat(8), "V DB0BB ".repeat(8));
        assert!(parse_path(&p, "OE2XZR-8").is_ok());
        let e = parse_path("V", "OE2XZR-8").unwrap_err();
        assert_eq!(e, "Rufzeichen nach V fehlt");
        let e = parse_path("OE2XGR, V", "OE2XZR-8").unwrap_err();
        assert_eq!(e, "Rufzeichen nach V fehlt");
        let e = parse_path("OE2XZR, OE2XZR-16", "OE2XZR-8").unwrap_err();
        assert_eq!(e, "Ungültiges Rufzeichen „OE2XZR-16“");
        let e = parse_path("V DB0ABCDE", "OE2XZR-8").unwrap_err();
        assert!(e.contains("DB0ABCDE"), "{e}");
        assert!(parse_path("", "OE2_XZ").is_err());
        assert_eq!(parse_path("", " ").unwrap_err(), "Gegenstelle fehlt");
        assert!(normalize_path("V", "OE2XZR-8").is_err());
    }
}
