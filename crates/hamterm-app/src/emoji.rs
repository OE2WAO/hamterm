//! Emojis für Gegenstellen ohne UTF-8: Beim Senden über einen Port mit
//! Windows-1252 oder CP437 werden bekannte Emojis durch ihre übliche
//! Textform ersetzt (🙂 → `:-)`, 👍 → `(y)`), andere Bildzeichen durch
//! `(?)`. Im hamterm-Modus und auf UTF-8-Ports gehen sie unverändert hinaus.
//!
//! Die Liste ist dieselbe wie die Auswahl im Eingabefeld
//! (`ui/src/lib/emoji.ts`); ein Test prüft, dass beide übereinstimmen.

use std::borrow::Cow;

/// (Emoji, Textform). Reihenfolge wie in der Auswahl.
pub const EMOJIS: &[(&str, &str)] = &[
    ("🙂", ":-)"),
    ("😀", ":-D"),
    ("😂", ":'-D"),
    ("😉", ";-)"),
    ("😊", "^_^"),
    ("😍", "<3"),
    ("😘", ":-*"),
    ("😎", "B-)"),
    ("🤔", ":-/"),
    ("😐", ":-|"),
    ("😮", ":-O"),
    ("😛", ":-P"),
    ("🙁", ":-("),
    ("😢", ":'-("),
    ("😡", ">:-("),
    ("😴", "(zzz)"),
    ("👍", "(y)"),
    ("👎", "(n)"),
    ("👌", "(ok)"),
    ("👋", "(wave)"),
    ("🙏", "(thx)"),
    ("👏", "(clap)"),
    ("💪", "(strong)"),
    ("❤️", "<3"),
    ("🎉", "(party)"),
    ("🍺", "(beer)"),
    ("☕", "(coffee)"),
    ("🔥", "(fire)"),
    ("⚡", "(zap)"),
    ("☀️", "(sun)"),
    ("🌧️", "(rain)"),
    ("❄️", "(snow)"),
    ("📻", "(radio)"),
    ("📡", "(antenna)"),
    ("📞", "(phone)"),
    ("✉️", "(mail)"),
    ("🔋", "(battery)"),
    ("🚑", "(ambulance)"),
    ("⚠️", "(!)"),
    ("✅", "[x]"),
    ("❌", "[-]"),
    ("❓", "(?)"),
];

/// Ersetzt Emojis durch ihre Textform (für Ports ohne UTF-8). Text ohne
/// Emojis wird nicht kopiert.
pub fn to_text(s: &str) -> Cow<'_, str> {
    if s.chars().all(|c| !is_pictographic(c) && !is_joiner(c)) {
        return Cow::Borrowed(s);
    }
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    'outer: while let Some(c) = rest.chars().next() {
        // Verbinder, Selektoren und Hautfarben ohne Bildzeichen entfallen.
        if is_joiner(c) {
            rest = &rest[c.len_utf8()..];
            continue;
        }
        if is_pictographic(c) {
            // Längste bekannte Form zuerst (mit Varianten-Selektor).
            for (e, t) in EMOJIS {
                let bare = e.trim_end_matches('\u{FE0F}');
                for form in [*e, bare] {
                    if rest.starts_with(form) {
                        out.push_str(t);
                        rest = &rest[form.len()..];
                        // Nachlaufender Varianten-Selektor gehört dazu.
                        rest = rest.strip_prefix('\u{FE0F}').unwrap_or(rest);
                        continue 'outer;
                    }
                }
            }
            out.push_str("(?)");
            rest = &rest[c.len_utf8()..];
            continue;
        }
        out.push(c);
        rest = &rest[c.len_utf8()..];
    }
    Cow::Owned(out)
}

/// Bildzeichen (Emoji-Blöcke), die kein Zeichensatz außer UTF-8 kennt.
fn is_pictographic(c: char) -> bool {
    matches!(c as u32,
        0x1F000..=0x1FAFF // Emoticons, Symbole, Piktogramme, Erweiterungen
        | 0x2600..=0x27BF // Verschiedene Symbole, Dingbats
        | 0x2B00..=0x2BFF // Pfeile, Sterne
    )
}

/// Unsichtbare Verbinder: Nullbreiten-Verbinder, Varianten-Selektoren,
/// Hautfarben.
fn is_joiner(c: char) -> bool {
    matches!(c as u32, 0x200D | 0xFE0E | 0xFE0F | 0x1F3FB..=0x1F3FF)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn replaces_known_and_unknown() {
        assert_eq!(to_text("Hallo 🙂 👍"), "Hallo :-) (y)");
        assert_eq!(to_text("❤️ und ❤"), "<3 und <3");
        assert_eq!(to_text("Sonne ☀️ Regen 🌧"), "Sonne (sun) Regen (rain)");
        // Unbekanntes Bildzeichen, Hautfarbe und Verbinder.
        assert_eq!(to_text("🦖 👍🏽 x"), "(?) (y) x");
        assert_eq!(to_text("👨‍👩‍👧"), "(?)(?)(?)");
        // Umlaute und Sonderzeichen bleiben.
        assert_eq!(to_text("Grüße ° ± €"), "Grüße ° ± €");
        assert!(matches!(to_text("ohne"), Cow::Borrowed(_)));
    }

    #[test]
    fn list_matches_ui_picker() {
        let ui = include_str!("../../../ui/src/lib/emoji.ts");
        for (e, t) in EMOJIS {
            let line = format!("[\"{e}\", \"{t}\"]");
            assert!(ui.contains(&line), "fehlt in emoji.ts: {line}");
        }
        assert_eq!(
            ui.matches("\", \"").count(),
            EMOJIS.len(),
            "Anzahl in emoji.ts"
        );
    }
}
