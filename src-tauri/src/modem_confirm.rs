//! Rückfrage außerhalb der Oberfläche, bevor hamterm ein neu eingetragenes
//! Modemprogramm startet: Die Weboberfläche allein kann so kein Programm
//! zum Start eintragen. Die Texte stehen deshalb hier und nicht in der
//! Oberfläche.
//!
//! Alle Werte kommen von der Oberfläche und dürfen den Text des Fensters
//! nicht verfälschen:
//! - Sichtbar bleiben nur ASCII-Zeichen und lateinische Buchstaben (Positiv-
//!   liste); alles andere, auch `"`, Tabulatoren, Zeilenumbrüche, Richtungs-
//!   und unsichtbare Zeichen und jedes Leerzeichen nach einem Leerzeichen,
//!   erscheint maskiert (`\u{…}`).
//! - Jeder Wert steht beschriftet in Anführungszeichen auf einer eigenen
//!   Zeile, jedes Programm in einem eigenen Fenster (alle müssen bestätigt
//!   werden).
//! - Zu Langes wird nicht gekürzt, sondern abgelehnt, bevor ein Fenster
//!   erscheint.

use tauri::{AppHandle, Runtime};
use tauri_plugin_dialog::{DialogExt, MessageDialogButtons, MessageDialogKind};

/// Meldung, wenn die Rückfrage abgelehnt wurde (Übersetzung in der
/// Oberfläche, `engineMessages.ts`).
pub(crate) const MSG_NOT_CONFIRMED: &str =
    "Modemprogramm nicht bestätigt – Einstellungen nicht gespeichert";
/// Meldung, wenn sich die Rückfrage nicht vollständig anzeigen lässt.
pub(crate) const MSG_TOO_LONG: &str =
    "Modemprogramm zu lang für die Rückfrage – Einstellungen nicht gespeichert";

/// Höchstlänge von Programm und Argumenten (Zeichen, nach dem Maskieren).
const FIELD_MAX: usize = 300;
/// Höchstlänge des Portnamens (nach dem Maskieren).
const PORT_MAX: usize = 40;
/// Höchstzahl der Programme in einem Speichervorgang.
const ENTRIES_MAX: usize = 8;

/// Darf `c` unverändert erscheinen? ASCII ohne Steuerzeichen und `"`,
/// dazu lateinische Buchstaben (Umlaute, Akzente).
fn plain(c: char) -> bool {
    (c.is_ascii_graphic() && c != '"')
        || c == ' '
        || (matches!(c, '\u{00C0}'..='\u{024F}') && c.is_alphabetic())
}

/// Maskiert alles außer [`plain`] und jedes weitere Leerzeichen einer
/// Folge; `None`, wenn das Ergebnis länger als `max` ist.
fn shown(value: &str, max: usize) -> Option<String> {
    let mut out = String::new();
    let mut prev_space = false;
    for c in value.chars() {
        let space = c == ' ';
        if plain(c) && !(space && prev_space) {
            out.push(c);
        } else {
            out.push_str(&format!("\\u{{{:04X}}}", u32::from(c)));
        }
        prev_space = space;
    }
    (out.chars().count() <= max).then_some(out)
}

/// Titel, Text, OK- und Abbrechen-Beschriftung für ein Programm
/// (`entry`: Portname, Programm, Argumente) in der Sprache `lang`
/// (unbekannt: Englisch). Fehler ([`MSG_TOO_LONG`]), wenn sich nicht alles
/// anzeigen lässt.
pub(crate) fn texts(lang: &str, entry: &(String, String, String)) -> Result<[String; 4], String> {
    let (title, intro, outro, ok, cancel, labels) = match lang {
        "de" => (
            "Modemprogramm starten?",
            "hamterm startet beim Einschalten des Ports dieses Programm:",
            "Nur bestätigen, wenn du das selbst eingetragen hast.",
            "Starten erlauben",
            "Abbrechen",
            ["Port", "Programm", "Argumente"],
        ),
        "it" => (
            "Avviare il programma modem?",
            "hamterm avvia questo programma quando la porta viene attivata:",
            "Confermare solo se lo hai inserito tu.",
            "Consenti avvio",
            "Annulla",
            ["Porta", "Programma", "Argomenti"],
        ),
        "es" => (
            "¿Iniciar el programa del módem?",
            "hamterm inicia este programa al activar el puerto:",
            "Confirme solo si lo ha introducido usted.",
            "Permitir inicio",
            "Cancelar",
            ["Puerto", "Programa", "Argumentos"],
        ),
        "fr" => (
            "Démarrer le programme du modem ?",
            "hamterm démarre ce programme à l'activation du port :",
            "Ne confirmez que si vous l'avez saisi vous-même.",
            "Autoriser le démarrage",
            "Annuler",
            ["Port", "Programme", "Arguments"],
        ),
        _ => (
            "Start modem program?",
            "hamterm starts this program when the port is switched on:",
            "Only confirm if you entered this yourself.",
            "Allow start",
            "Cancel",
            ["Port", "Program", "Arguments"],
        ),
    };
    let (port, program, args) = entry;
    let mut lines = Vec::new();
    for ((label, value), max) in labels
        .iter()
        .zip([port, program, args])
        .zip([PORT_MAX, FIELD_MAX, FIELD_MAX])
    {
        let value = shown(value, max).ok_or_else(|| MSG_TOO_LONG.to_string())?;
        lines.push(format!("{label}: \"{value}\""));
    }
    Ok([
        title.to_string(),
        format!("{intro}\n\n{}\n\n{outro}", lines.join("\n")),
        ok.to_string(),
        cancel.to_string(),
    ])
}

/// Fragt je Programm nach (blockiert; nicht im Hauptthread aufrufen).
/// `Ok(true)`: alle erlaubt; `Err`, wenn sich eine Rückfrage nicht
/// anzeigen lässt (dann erscheint keine).
pub(crate) fn confirm<R: Runtime>(
    app: &AppHandle<R>,
    lang: &str,
    programs: &[(String, String, String)],
) -> Result<bool, String> {
    if programs.len() > ENTRIES_MAX {
        return Err(MSG_TOO_LONG.to_string());
    }
    let all = programs
        .iter()
        .map(|e| texts(lang, e))
        .collect::<Result<Vec<_>, _>>()?;
    for [title, text, ok, cancel] in all {
        let yes = app
            .dialog()
            .message(text)
            .title(title)
            .kind(MessageDialogKind::Warning)
            .buttons(MessageDialogButtons::OkCancelCustom(ok, cancel))
            .blocking_show();
        if !yes {
            return Ok(false);
        }
    }
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(port: &str, program: &str, args: &str) -> (String, String, String) {
        (port.into(), program.into(), args.into())
    }

    #[test]
    fn shows_the_program_labelled_and_quoted() {
        let [title, text, ok, cancel] = texts(
            "de",
            &entry("KW Süd", "C:\\ardop\\ardopcf.exe", "{port} -l"),
        )
        .unwrap();
        assert_eq!(title, "Modemprogramm starten?");
        assert!(
            text.contains(
                "\n\nPort: \"KW Süd\"\nProgramm: \"C:\\ardop\\ardopcf.exe\"\n\
                 Argumente: \"{port} -l\"\n\n"
            ),
            "{text}"
        );
        assert_eq!(
            (ok.as_str(), cancel.as_str()),
            ("Starten erlauben", "Abbrechen")
        );
    }

    #[test]
    fn unknown_language_is_english() {
        let [title, ..] = texts("xx", &entry("KW", "a", "")).unwrap();
        assert_eq!(title, "Start modem program?");
        for lang in ["de", "en", "it", "es", "fr"] {
            let [_, text, ..] = texts(lang, &entry("KW", "a", "")).unwrap();
            assert!(text.contains(": \"a\"\n"), "{lang}");
        }
    }

    /// Zeilenumbrüche, Anführungszeichen, Leerzeichenfolgen, Richtungs- und
    /// unsichtbare Zeichen fälschen keine Zeilen und Felder.
    #[test]
    fn hidden_characters_are_shown_escaped() {
        let [_, text, ..] = texts(
            "en",
            &entry(
                "K\"  P: \"x",
                "evil\u{202E}exe.txt\u{3164}\u{2800}\u{00A0}",
                "a\r\n\t\u{200B}b\u{2028}",
            ),
        )
        .unwrap();
        assert!(
            text.contains("Port: \"K\\u{0022} \\u{0020}P: \\u{0022}x\"\n"),
            "{text}"
        );
        assert!(
            text.contains("Program: \"evil\\u{202E}exe.txt\\u{3164}\\u{2800}\\u{00A0}\"\n"),
            "{text}"
        );
        assert!(
            text.contains("Arguments: \"a\\u{000D}\\u{000A}\\u{0009}\\u{200B}b\\u{2028}\"\n"),
            "{text}"
        );
        // Genau die drei Wertzeilen und die festen Zeilen.
        assert_eq!(text.lines().count(), 7, "{text}");
    }

    #[test]
    fn too_long_is_refused() {
        let long = "x".repeat(FIELD_MAX + 1);
        assert_eq!(
            texts("de", &entry("KW", &long, "")).unwrap_err(),
            MSG_TOO_LONG
        );
        let ok = "x".repeat(FIELD_MAX);
        assert!(texts("de", &entry("KW", &ok, &ok)).is_ok());
        // Maskierte Zeichen zählen mit ihrer sichtbaren Länge.
        let masked = "\n".repeat(FIELD_MAX / 8 + 1);
        assert!(texts("de", &entry("KW", "a", &masked)).is_err());
        // Der Portname ist kürzer begrenzt.
        assert!(texts("de", &entry(&"P".repeat(PORT_MAX), "a", "")).is_ok());
        assert!(texts("de", &entry(&"P".repeat(PORT_MAX + 1), "a", "")).is_err());
    }
}
