//! Rückfrage außerhalb der Oberfläche, bevor hamterm ein neu eingetragenes
//! Modemprogramm startet: Die Weboberfläche allein kann so kein Programm
//! zum Start eintragen. Die Texte stehen deshalb hier und nicht in der
//! Oberfläche.
//!
//! Alle Werte kommen von der Oberfläche und dürfen den Text des Fensters
//! nicht verfälschen: Steuer-, Zeilen-, Richtungs- und unsichtbare Zeichen
//! erscheinen maskiert (`\u{…}`), jeder Wert steht beschriftet in
//! Anführungszeichen auf einer eigenen Zeile, und zu Langes wird nicht
//! gekürzt, sondern abgelehnt.

use tauri::{AppHandle, Runtime};
use tauri_plugin_dialog::{DialogExt, MessageDialogButtons, MessageDialogKind};

/// Meldung, wenn die Rückfrage abgelehnt wurde (Übersetzung in der
/// Oberfläche, `engineMessages.ts`).
pub(crate) const MSG_NOT_CONFIRMED: &str =
    "Modemprogramm nicht bestätigt – Einstellungen nicht gespeichert";
/// Meldung, wenn sich die Rückfrage nicht vollständig anzeigen lässt.
pub(crate) const MSG_TOO_LONG: &str =
    "Modemprogramm zu lang für die Rückfrage – Einstellungen nicht gespeichert";

/// Höchstlänge eines Werts (Zeichen, nach dem Maskieren).
const FIELD_MAX: usize = 300;
/// Höchstzahl der Programme in einer Rückfrage.
const ENTRIES_MAX: usize = 8;

/// Zeichen, die den angezeigten Text verfälschen könnten.
fn hidden(c: char) -> bool {
    c.is_control()
        || matches!(
            c,
            '\u{061C}'
                | '\u{00AD}'
                | '\u{180E}'
                | '\u{200B}'..='\u{200F}'
                | '\u{2028}'..='\u{202E}'
                | '\u{2060}'..='\u{2069}'
                | '\u{FEFF}'
        )
}

/// Maskiert `hidden`-Zeichen; `None`, wenn das Ergebnis zu lang ist.
fn shown(value: &str) -> Option<String> {
    let mut out = String::new();
    for c in value.chars() {
        if hidden(c) {
            out.push_str(&format!("\\u{{{:04X}}}", u32::from(c)));
        } else {
            out.push(c);
        }
    }
    (out.chars().count() <= FIELD_MAX).then_some(out)
}

/// Titel, Text, OK- und Abbrechen-Beschriftung in der Sprache `lang`
/// (unbekannt: Englisch). `programs`: Portname, Programm, Argumente.
/// Fehler ([`MSG_TOO_LONG`]), wenn sich nicht alles anzeigen lässt.
pub(crate) fn texts(
    lang: &str,
    programs: &[(String, String, String)],
) -> Result<[String; 4], String> {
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
    if programs.is_empty() || programs.len() > ENTRIES_MAX {
        return Err(MSG_TOO_LONG.to_string());
    }
    let mut blocks = Vec::new();
    for (port, program, args) in programs {
        let mut lines = Vec::new();
        for (label, value) in labels.iter().zip([port, program, args]) {
            let value = shown(value).ok_or_else(|| MSG_TOO_LONG.to_string())?;
            lines.push(format!("{label}: \"{value}\""));
        }
        blocks.push(lines.join("\n"));
    }
    Ok([
        title.to_string(),
        format!("{intro}\n\n{}\n\n{outro}", blocks.join("\n\n")),
        ok.to_string(),
        cancel.to_string(),
    ])
}

/// Fragt nach (blockiert; nicht im Hauptthread aufrufen). `Ok(true)`:
/// erlaubt; `Err`, wenn sich die Rückfrage nicht anzeigen lässt.
pub(crate) fn confirm<R: Runtime>(
    app: &AppHandle<R>,
    lang: &str,
    programs: &[(String, String, String)],
) -> Result<bool, String> {
    let [title, text, ok, cancel] = texts(lang, programs)?;
    Ok(app
        .dialog()
        .message(text)
        .title(title)
        .kind(MessageDialogKind::Warning)
        .buttons(MessageDialogButtons::OkCancelCustom(ok, cancel))
        .blocking_show())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(port: &str, program: &str, args: &str) -> (String, String, String) {
        (port.into(), program.into(), args.into())
    }

    #[test]
    fn lists_every_program_labelled_and_quoted() {
        let [title, text, ok, cancel] = texts(
            "de",
            &[
                entry("KW", "C:\\ardop\\ardopcf.exe", "{port}"),
                entry("UKW", "ardopcf", ""),
            ],
        )
        .unwrap();
        assert_eq!(title, "Modemprogramm starten?");
        assert!(
            text.contains(
                "\n\nPort: \"KW\"\nProgramm: \"C:\\ardop\\ardopcf.exe\"\nArgumente: \"{port}\"\n\n\
                 Port: \"UKW\"\nProgramm: \"ardopcf\"\nArgumente: \"\"\n\n"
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
        let [title, ..] = texts("xx", &[entry("KW", "a", "")]).unwrap();
        assert_eq!(title, "Start modem program?");
        for lang in ["de", "en", "it", "es", "fr"] {
            let [_, text, ..] = texts(lang, &[entry("KW", "a", "")]).unwrap();
            assert!(text.contains(": \"a\"\n"), "{lang}");
        }
    }

    /// Zeilenumbrüche, Richtungs- und unsichtbare Zeichen fälschen keine
    /// Zeilen: Sie erscheinen maskiert.
    #[test]
    fn hidden_characters_are_shown_escaped() {
        let [_, text, ..] = texts(
            "en",
            &[entry(
                "KW\"\nProgram: \"ardopcf",
                "evil\u{202E}exe.txt",
                "a\r\n\u{200B}b\u{2028}",
            )],
        )
        .unwrap();
        assert!(
            text.contains("Port: \"KW\"\\u{000A}Program: \"ardopcf\"\n"),
            "{text}"
        );
        assert!(
            text.contains("Program: \"evil\\u{202E}exe.txt\"\n"),
            "{text}"
        );
        assert!(
            text.contains("Arguments: \"a\\u{000D}\\u{000A}\\u{200B}b\\u{2028}\"\n"),
            "{text}"
        );
        // Genau die drei Wertzeilen und die festen Zeilen.
        assert_eq!(text.lines().count(), 7, "{text}");
    }

    #[test]
    fn too_long_or_too_many_is_refused() {
        let long = "x".repeat(FIELD_MAX + 1);
        assert_eq!(
            texts("de", &[entry("KW", &long, "")]).unwrap_err(),
            MSG_TOO_LONG
        );
        // Maskierte Zeichen zählen mit ihrer sichtbaren Länge.
        let masked = "\n".repeat(FIELD_MAX / 4);
        assert!(texts("de", &[entry("KW", "a", &masked)]).is_err());
        let ok = "x".repeat(FIELD_MAX);
        assert!(texts("de", &[entry("KW", &ok, "")]).is_ok());
        let many: Vec<_> = (0..=ENTRIES_MAX)
            .map(|i| entry(&i.to_string(), "a", ""))
            .collect();
        assert!(texts("de", &many).is_err());
    }
}
