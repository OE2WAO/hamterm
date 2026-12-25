//! Rückfrage außerhalb der Oberfläche, bevor hamterm ein neu eingetragenes
//! Modemprogramm startet: Die Weboberfläche allein kann so kein Programm
//! zum Start eintragen. Die Texte stehen deshalb hier und nicht in der
//! Oberfläche.

use tauri::{AppHandle, Runtime};
use tauri_plugin_dialog::{DialogExt, MessageDialogButtons, MessageDialogKind};

/// Meldung, wenn die Rückfrage abgelehnt wurde (Übersetzung in der
/// Oberfläche, `engineMessages.ts`).
pub(crate) const MSG_NOT_CONFIRMED: &str =
    "Modemprogramm nicht bestätigt – Einstellungen nicht gespeichert";

/// Titel, Text, OK- und Abbrechen-Beschriftung in der Sprache `lang`
/// (unbekannt: Englisch). `programs`: Portname, Programm, Argumente.
pub(crate) fn texts(lang: &str, programs: &[(String, String, String)]) -> [String; 4] {
    let (title, intro, outro, ok, cancel) = match lang {
        "de" => (
            "Modemprogramm starten?",
            "hamterm startet beim Einschalten des Ports dieses Programm:",
            "Nur bestätigen, wenn du das selbst eingetragen hast.",
            "Starten erlauben",
            "Abbrechen",
        ),
        "it" => (
            "Avviare il programma modem?",
            "hamterm avvia questo programma quando la porta viene attivata:",
            "Confermare solo se lo hai inserito tu.",
            "Consenti avvio",
            "Annulla",
        ),
        "es" => (
            "¿Iniciar el programa del módem?",
            "hamterm inicia este programa al activar el puerto:",
            "Confirme solo si lo ha introducido usted.",
            "Permitir inicio",
            "Cancelar",
        ),
        "fr" => (
            "Démarrer le programme du modem ?",
            "hamterm démarre ce programme à l'activation du port :",
            "Ne confirmez que si vous l'avez saisi vous-même.",
            "Autoriser le démarrage",
            "Annuler",
        ),
        _ => (
            "Start modem program?",
            "hamterm starts this program when the port is switched on:",
            "Only confirm if you entered this yourself.",
            "Allow start",
            "Cancel",
        ),
    };
    let list: Vec<String> = programs
        .iter()
        .map(|(port, program, args)| {
            let line = if args.is_empty() {
                program.clone()
            } else {
                format!("{program} {args}")
            };
            format!("{port}: {line}")
        })
        .collect();
    [
        title.to_string(),
        format!("{intro}\n\n{}\n\n{outro}", list.join("\n")),
        ok.to_string(),
        cancel.to_string(),
    ]
}

/// Fragt nach (blockiert; nicht im Hauptthread aufrufen). `true`: erlaubt.
pub(crate) fn confirm<R: Runtime>(
    app: &AppHandle<R>,
    lang: &str,
    programs: &[(String, String, String)],
) -> bool {
    let [title, text, ok, cancel] = texts(lang, programs);
    app.dialog()
        .message(text)
        .title(title)
        .kind(MessageDialogKind::Warning)
        .buttons(MessageDialogButtons::OkCancelCustom(ok, cancel))
        .blocking_show()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(port: &str, program: &str, args: &str) -> (String, String, String) {
        (port.into(), program.into(), args.into())
    }

    #[test]
    fn lists_every_program_with_its_port() {
        let [title, text, ok, cancel] = texts(
            "de",
            &[
                entry("KW", "C:\\ardop\\ardopcf.exe", "{port}"),
                entry("UKW", "ardopcf", ""),
            ],
        );
        assert_eq!(title, "Modemprogramm starten?");
        assert!(
            text.contains("\nKW: C:\\ardop\\ardopcf.exe {port}\nUKW: ardopcf\n"),
            "{text}"
        );
        assert_eq!(
            (ok.as_str(), cancel.as_str()),
            ("Starten erlauben", "Abbrechen")
        );
    }

    #[test]
    fn unknown_language_is_english() {
        let [title, ..] = texts("xx", &[entry("KW", "a", "")]);
        assert_eq!(title, "Start modem program?");
        for lang in ["de", "en", "it", "es", "fr"] {
            let [_, text, ..] = texts(lang, &[entry("KW", "a", "")]);
            assert!(text.contains("KW: a"), "{lang}");
        }
    }
}
