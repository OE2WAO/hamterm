//! Leitung zur Box: Zeilen senden, Text empfangen, plus `Dialog`, der auf
//! Prompts der Box wartet. Seitenumbrüche beantwortet er selbst: ohne
//! eigene Erkennung `+?>` der OpenBCM-Box mit `C`, sonst nach
//! [`Dialog::set_pager`] und [`Dialog::set_pager_answer`].

use std::fmt;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use super::openbcm::prompt_dir;
use crate::settings::MailCharset;

/// Größte Antwort der Box auf einen Befehl.
const MAX_REPLY_BYTES: usize = 4 * 1024 * 1024;
/// Längste Gesamtdauer eines Befehls (zusätzlich zur Leerlauf-Frist).
const MAX_COMMAND_TIME: Duration = Duration::from_secs(30 * 60);

/// Seitenumbruch `+?>` nur am Zeilenanfang (nicht mitten in Mail-Text).
fn paging_prompt(buf: &str) -> bool {
    buf == "+?>" || buf.ends_with("\n+?>")
}

/// Fehler auf der Leitung zur Box; die Texte nennen den Schritt.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RadioError {
    /// Weg zur Box nicht aufbaubar.
    Route(String),
    /// Winlink-Gateway nicht erreicht (direkt kein UA, Knoten meldet
    /// Fehler oder keine Erfolgsmeldung).
    Gateway(String),
    /// Gegenstelle hat getrennt.
    Disconnected(String),
    /// Keine Daten innerhalb der Frist (Text nennt Dauer und Befehl).
    Timeout(String),
    /// Vom Nutzer abgebrochen.
    Aborted,
    /// Die Box beginnt eine Binärübertragung (DIDADIT oder AutoBIN), die die
    /// Mail-Automatik hier nicht führt; die Leitung ist damit nicht mehr nutzbar.
    Binary(String),
    Io(String),
}

impl fmt::Display for RadioError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            RadioError::Route(s) => write!(f, "Weg zur Box nicht möglich: {s}"),
            RadioError::Gateway(s) => write!(f, "Gateway nicht erreicht: {s}"),
            RadioError::Disconnected(s) => write!(f, "Verbindung zur Box getrennt ({s})"),
            RadioError::Timeout(s) => write!(f, "Box antwortet nicht ({s})"),
            RadioError::Aborted => write!(f, "Abgebrochen"),
            RadioError::Binary(s) => write!(
                f,
                "Binärmail – die Box startet bei „{s}“ eine Dateiübertragung; holen mit „Über Funk holen …“ in der Mail"
            ),
            RadioError::Io(s) => write!(f, "Fehler auf der Leitung: {s}"),
        }
    }
}

impl std::error::Error for RadioError {}

/// Verbindung zur Box. `recv` liefert dekodierten Text mit `\n` als
/// Zeilenende (CR und CRLF sind gewandelt) oder `None` nach `wait` ohne Daten.
pub trait BoxLink {
    /// Sendet `line` im Zeichensatz `mail.charset`, CR angehängt.
    fn send_line(&mut self, line: &str) -> Result<(), RadioError>;
    /// Sendet rohe Bytes unverändert (z. B. 7plus).
    fn send_raw(&mut self, data: &[u8]) -> Result<(), RadioError>;
    fn recv(&mut self, wait: Duration) -> Result<Option<String>, RadioError>;
    fn close(&mut self);
    /// (gesendete, empfangene) Bytes.
    fn bytes(&self) -> (u64, u64);
    /// Zeichensatz der Mailtexte (`mail.charset`), mit dem die Leitung
    /// dekodiert; der Abgleich bildet damit die Rohbytes empfangener
    /// 7plus-Mails nach.
    fn charset(&self) -> MailCharset;
    /// DIDADIT-Empfang erlauben (Binärmail holen) bzw. sperren. Erlauben
    /// vergisst den Stand einer früheren Übertragung. Ohne Unterstützung:
    /// Fehler.
    fn set_binary(&mut self, on: bool) -> Result<(), RadioError> {
        if on {
            Err(RadioError::Io(
                "Binärempfang auf dieser Leitung nicht möglich".into(),
            ))
        } else {
            Ok(())
        }
    }
    /// Letzter Stand der Übertragung seit `set_binary(true)`.
    fn transfer(&self) -> Option<crate::TransferInfo> {
        None
    }
    /// Laufende Übertragung abbrechen.
    fn abort_transfer(&mut self) {}
    /// Datei per DIDADIT senden (Binärmail im Texteingabe-Modus der Box).
    /// Kehrt sofort zurück; den Verlauf meldet `transfer`, das Ende die Box.
    fn send_file(&mut self, _path: &std::path::Path) -> Result<(), RadioError> {
        Err(RadioError::Io(
            "Dateiübertragung auf dieser Leitung nicht möglich".into(),
        ))
    }
}

/// Höchstdauer eines Befehls mit Binärübertragung (große Anhänge bei
/// 1200 Bd).
const MAX_BINARY_TIME: Duration = Duration::from_secs(6 * 3600);

/// Wandelt CR und CRLF in `\n`, auch wenn CR und LF in verschiedenen
/// Stücken ankommen.
#[derive(Debug, Default)]
pub struct LineNormalizer {
    after_cr: bool,
}

impl LineNormalizer {
    pub fn push(&mut self, text: &str) -> String {
        let mut out = String::with_capacity(text.len());
        for c in text.chars() {
            match c {
                '\r' => {
                    out.push('\n');
                    self.after_cr = true;
                }
                '\n' if self.after_cr => self.after_cr = false,
                c => {
                    self.after_cr = false;
                    out.push(c);
                }
            }
        }
        out
    }
}

/// Frist als Text: `60 s` bzw. `120 ms`.
fn dur_text(d: Duration) -> String {
    if d.as_secs() >= 1 {
        format!("{} s", d.as_secs())
    } else {
        format!("{} ms", d.as_millis())
    }
}

/// Wie oft `abort` mindestens geprüft wird.
const ABORT_SLICE: Duration = Duration::from_millis(500);
/// Nach einer DIDADIT- oder AutoBIN-Ankündigung: so lange ohne Daten und ohne Prompt,
/// dann gilt die Übertragung als echt (die Box wartet auf den Partner).
const DIDADIT_QUIET: Duration = Duration::from_secs(10);

/// Erkennt eine Umbruch-Aufforderung am Pufferende; liefert die Länge, die
/// am Ende abgeschnitten wird. Ein Funktionszeiger (kein Box-Abschluss), damit
/// `Dialog` ohne Drop-Glue bleibt und die Leitung nach dem letzten Gebrauch
/// wieder frei ist.
pub type Pager = fn(&str) -> Option<usize>;

/// Prompt-gesteuerter Dialog mit der Box.
pub struct Dialog<'a> {
    link: &'a mut dyn BoxLink,
    abort: &'a AtomicBool,
    buf: String,
    last_cmd: String,
    /// Zuletzt gesehenes Prompt-Verzeichnis.
    dir: Option<String>,
    max_reply: usize,
    max_time: Duration,
    started: Instant,
    /// Binärübertragung erwartet (DIDADIT-Ankündigung ist kein Fehler).
    binary: bool,
    /// Eigene Umbruch-Erkennung statt `+?>` (OpenBCM).
    pager: Option<Pager>,
    /// Antwort auf eine Umbruch-Aufforderung.
    pager_answer: &'static str,
}

impl<'a> Dialog<'a> {
    pub fn new(link: &'a mut dyn BoxLink, abort: &'a AtomicBool) -> Self {
        Self::with_limits(link, abort, MAX_REPLY_BYTES, MAX_COMMAND_TIME)
    }

    /// Wie `new`, mit eigenen Grenzen für Antwortgröße und Gesamtdauer.
    pub fn with_limits(
        link: &'a mut dyn BoxLink,
        abort: &'a AtomicBool,
        max_reply: usize,
        max_time: Duration,
    ) -> Self {
        Dialog {
            link,
            abort,
            buf: String::new(),
            last_cmd: String::from("Anmeldung"),
            dir: None,
            max_reply,
            max_time,
            started: Instant::now(),
            binary: false,
            pager: None,
            pager_answer: "C",
        }
    }

    /// Eigene Erkennung der Umbruch-Aufforderung (z. B. `Profile::paging`);
    /// ersetzt die `+?>`-Erkennung der OpenBCM-Box.
    pub fn set_pager(&mut self, f: Pager) {
        self.pager = Some(f);
    }

    /// Antwort auf eine Umbruch-Aufforderung (Vorgabe `C`; MBL-Boxen: leere
    /// Zeile, also nur CR).
    pub fn set_pager_answer(&mut self, s: &'static str) {
        self.pager_answer = s;
    }

    /// DIDADIT-Empfang erlauben bzw. sperren (Binärmail holen).
    pub fn set_binary(&mut self, on: bool) -> Result<(), RadioError> {
        self.link.set_binary(on)?;
        self.binary = on;
        Ok(())
    }

    /// Stand der Übertragung (seit `set_binary(true)`).
    pub fn transfer(&self) -> Option<crate::TransferInfo> {
        self.link.transfer()
    }

    /// Laufende Übertragung abbrechen.
    pub fn abort_transfer(&mut self) {
        self.link.abort_transfer();
    }

    /// Datei per DIDADIT senden (verwirft Ungelesenes im Puffer). Bis
    /// [`Dialog::end_file`] gilt die lange Gesamtfrist der Binärübertragung.
    pub fn send_file(&mut self, path: &std::path::Path) -> Result<(), RadioError> {
        self.buf.clear();
        self.last_cmd = String::from("Dateiübertragung");
        self.started = Instant::now();
        self.binary = true;
        self.link.send_file(path)
    }

    /// Ende der Dateiübertragung: wieder normale Fristen.
    pub fn end_file(&mut self) {
        self.binary = false;
    }

    /// Leitung trennen (ohne Abmeldezeile an die Box).
    pub fn close(&mut self) {
        self.link.close();
    }

    /// Zeichensatz der Leitung (siehe [`BoxLink::charset`]).
    pub fn charset(&self) -> MailCharset {
        self.link.charset()
    }

    /// Zuletzt gesehenes Prompt-Verzeichnis.
    pub fn dir(&self) -> Option<&str> {
        self.dir.as_deref()
    }

    /// Sendet eine Zeile (verwirft Ungelesenes im Puffer).
    pub fn send(&mut self, line: &str) -> Result<(), RadioError> {
        self.buf.clear();
        self.last_cmd = line.to_string();
        self.started = Instant::now();
        self.link.send_line(line)
    }

    /// Sendet rohe Bytes (verwirft Ungelesenes im Puffer).
    pub fn send_raw(&mut self, data: &[u8]) -> Result<(), RadioError> {
        self.buf.clear();
        self.last_cmd = String::from("Datenübertragung");
        self.started = Instant::now();
        self.link.send_raw(data)
    }

    /// Liest weiter, bis `done` auf den Puffer zutrifft. Eine
    /// Umbruch-Aufforderung wird beantwortet und aus dem Puffer entfernt.
    fn read_until(
        &mut self,
        idle: Duration,
        done: &dyn Fn(&str) -> bool,
    ) -> Result<(), RadioError> {
        self.read_until_quiet(idle, done, None)
    }

    /// Wie `read_until`; mit `quiet` erst fertig, wenn `done` zutrifft und
    /// danach so lange keine Daten mehr kamen.
    fn read_until_quiet(
        &mut self,
        idle: Duration,
        done: &dyn Fn(&str) -> bool,
        quiet: Option<Duration>,
    ) -> Result<(), RadioError> {
        let mut last_data = Instant::now();
        // Ankündigung gesehen; entscheidend ist erst die Stille danach: Ein
        // Mailtext mit denselben Zeilen endet mit dem Prompt der Box.
        let mut didadit = binary_start(&self.buf);
        loop {
            if self.abort.load(Ordering::Relaxed) {
                return Err(RadioError::Aborted);
            }
            // Restzeit bis zur Ruhe, wenn `done` schon zutrifft.
            let calm = if done(&self.buf) {
                match quiet {
                    None => return Ok(()),
                    Some(q) => {
                        let left = q.saturating_sub(last_data.elapsed());
                        if left.is_zero() {
                            return Ok(());
                        }
                        Some(left)
                    }
                }
            } else {
                None
            };
            let max_time = if self.binary {
                self.max_time.max(MAX_BINARY_TIME)
            } else {
                self.max_time
            };
            if self.started.elapsed() > max_time {
                return Err(RadioError::Timeout(format!(
                    "{} Gesamtdauer überschritten bei „{}“",
                    dur_text(max_time),
                    self.last_cmd
                )));
            }
            let silence = if didadit && !self.binary {
                idle.min(DIDADIT_QUIET)
            } else {
                idle
            };
            let left = silence.saturating_sub(last_data.elapsed());
            // Während der Ruhe-Frist endet das Warten mit Erfolg, nicht mit
            // der Leerlauf-Frist.
            let left = calm.unwrap_or(left);
            if left.is_zero() {
                if didadit && !self.binary {
                    return Err(RadioError::Binary(self.last_cmd.clone()));
                }
                return Err(RadioError::Timeout(format!(
                    "{} ohne Daten bei „{}“",
                    dur_text(idle),
                    self.last_cmd
                )));
            }
            if let Some(chunk) = self.link.recv(left.min(ABORT_SLICE))? {
                last_data = Instant::now();
                // Nur das neue Stück samt etwas davor prüfen (Ankündigung
                // über Stückgrenzen), nicht die ganze Antwort je Stück.
                let mut from = self.buf.len().saturating_sub(64);
                self.buf.push_str(&chunk);
                if self.buf.len() > self.max_reply {
                    return Err(RadioError::Io(format!(
                        "Antwort der Box zu groß ({} Bytes bei „{}“)",
                        self.buf.len(),
                        self.last_cmd
                    )));
                }
                while !self.buf.is_char_boundary(from) {
                    from -= 1;
                }
                didadit = didadit || binary_start(&self.buf[from..]);
                let cut = match &self.pager {
                    Some(p) => p(&self.buf),
                    None => paging_prompt(&self.buf).then_some(3),
                };
                if let Some(cut) = cut {
                    let mut keep = self.buf.len().saturating_sub(cut);
                    while !self.buf.is_char_boundary(keep) {
                        keep -= 1;
                    }
                    self.buf.truncate(keep);
                    self.link.send_line(self.pager_answer)?;
                }
            }
        }
    }

    /// Wartet auf den Prompt; liefert die Ausgabe davor und das Verzeichnis.
    pub fn wait_prompt(&mut self, idle: Duration) -> Result<(String, String), RadioError> {
        self.wait_prompt_in(idle, None)
    }

    /// Wie `wait_prompt`; mit `expect` zählt nur ein Prompt dieses
    /// Verzeichnisses (ohne Groß-/Kleinschreibung), damit eine Zeile im
    /// Mail-Text nicht als Prompt gilt.
    pub fn wait_prompt_in(
        &mut self,
        idle: Duration,
        expect: Option<&str>,
    ) -> Result<(String, String), RadioError> {
        self.wait_prompt_or(idle, expect, &|_| false)
            .map(|r| r.unwrap_or_default())
    }

    /// Wie `wait_prompt_in`; endet aber auch, sobald `stop` auf den Puffer
    /// zutrifft, bevor der Prompt kam: dann `Ok(Err(text))` mit allem
    /// Gelesenen.
    pub fn wait_prompt_or(
        &mut self,
        idle: Duration,
        expect: Option<&str>,
        stop: &dyn Fn(&str) -> bool,
    ) -> Result<Result<(String, String), String>, RadioError> {
        let ok = |b: &str| {
            prompt_dir(b).is_some_and(|d| expect.is_none_or(|e| d.eq_ignore_ascii_case(e)))
        };
        self.read_until(idle, &|b| ok(b) || stop(b))?;
        if !ok(&self.buf) {
            return Ok(Err(std::mem::take(&mut self.buf)));
        }
        let dir = prompt_dir(&self.buf).unwrap_or_default();
        self.dir = Some(dir.clone());
        let all = std::mem::take(&mut self.buf);
        let cut = all.rfind('\n').map_or(0, |i| i + 1);
        Ok(Ok((all[..cut].to_string(), dir)))
    }

    /// Sendet `cmd` und wartet auf den Prompt.
    pub fn command(&mut self, cmd: &str) -> Result<(String, String), RadioError> {
        self.command_in(cmd, None)
    }

    /// Sendet `cmd` und wartet auf den Prompt des erwarteten Verzeichnisses.
    pub fn command_in(
        &mut self,
        cmd: &str,
        expect: Option<&str>,
    ) -> Result<(String, String), RadioError> {
        self.send(cmd)?;
        self.wait_prompt_in(Duration::from_secs(60), expect)
    }

    /// Wartet, bis `pred` auf den gesammelten Text zutrifft; liefert ihn.
    pub fn wait_for(
        &mut self,
        pred: &dyn Fn(&str) -> bool,
        idle: Duration,
    ) -> Result<String, RadioError> {
        self.read_until(idle, pred)?;
        Ok(std::mem::take(&mut self.buf))
    }

    /// Wartet, bis `pred` auf den gesammelten Text zutrifft **und** danach
    /// `quiet` lang keine Daten mehr kamen (MBL-Prompt: eine Zeile auf `>`
    /// kann auch ein Titel sein); liefert den Text. Kommen in der Ruhe-Frist
    /// Daten, wird `pred` am gewachsenen Text neu geprüft.
    pub fn wait_quiet(
        &mut self,
        pred: &dyn Fn(&str) -> bool,
        quiet: Duration,
        idle: Duration,
    ) -> Result<String, RadioError> {
        self.read_until_quiet(idle, pred, Some(quiet))?;
        Ok(std::mem::take(&mut self.buf))
    }
}

/// Die Box beginnt eine Binärübertragung: DIDADIT oder AutoBIN.
fn binary_start(buf: &str) -> bool {
    didadit_start(buf) || autobin_start(buf)
}

/// AutoBIN: eine Kopfzeile `#BIN#<Länge>…` am Zeilenanfang (Konto der Box
/// mit `ALTER BINMODE` AutoBIN). Die Box wartet danach auf `#OK#`; ein
/// gewöhnlicher Mailtext mit einer solchen Zeile endet dagegen mit dem
/// Prompt (siehe Ruhe-Frist in `read_until_quiet`).
fn autobin_start(buf: &str) -> bool {
    buf.split('\n')
        .any(|l| crate::transfer::autobin::BinHeader::parse(l).is_some())
}

/// Die Box beginnt eine DIDADIT-Übertragung: Zeile `#DIDADIT#` direkt nach
/// „Starte DIDADIT-Download“ (Mitschnitt 05.12.2026, `R` einer Binärmail).
fn didadit_start(buf: &str) -> bool {
    let mut prev = "";
    for line in buf.split('\n') {
        if line.trim() == "#DIDADIT#" && prev.trim_start().starts_with("Starte DIDADIT") {
            return true;
        }
        if !line.trim().is_empty() {
            prev = line;
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn didadit_start_needs_box_announcement() {
        assert!(didadit_start(
            "X-Info: Sent with login password\n\nStarte DIDADIT-Download\n\n#DIDADIT#\n"
        ));
        assert!(!didadit_start("Text einer Mail\n#DIDADIT#\nweiter\n"));
        assert!(!didadit_start("Starte DIDADIT-Download\n"));
    }

    #[test]
    fn autobin_start_needs_header_at_line_start() {
        assert!(autobin_start(
            "Text der Mail\n\n#BIN#10528#|48628#bild.png\n"
        ));
        assert!(binary_start("#BIN#5\n"));
        assert!(!autobin_start("Text mit #BIN#5 mitten in der Zeile\n"));
        assert!(!autobin_start("#BIN#\n#BIN#x\n"));
    }

    #[test]
    fn normalizer_handles_cr_lf_across_chunks() {
        let mut n = LineNormalizer::default();
        let s = format!("{}{}{}", n.push("a\r"), n.push("\nb\r\r"), n.push("\nc\n"));
        assert_eq!(s, "a\nb\n\nc\n");
        let mut n = LineNormalizer::default();
        assert_eq!(n.push("x\r\ny\rz\n"), "x\ny\nz\n");
    }

    /// Gibt vorbereitete Stücke aus; `endless` liefert danach ständig Daten.
    /// Ein Stück mit Verzögerung kommt erst so lange nach dem vorigen.
    struct ScriptLink {
        chunks: std::collections::VecDeque<(Duration, String)>,
        endless: bool,
        sent: Vec<String>,
        last: Instant,
    }

    impl ScriptLink {
        fn new(chunks: &[&str]) -> Self {
            let timed: Vec<(u64, &str)> = chunks.iter().map(|c| (0, *c)).collect();
            Self::timed(&timed)
        }

        /// Stücke mit Verzögerung in Millisekunden.
        fn timed(chunks: &[(u64, &str)]) -> Self {
            ScriptLink {
                chunks: chunks
                    .iter()
                    .map(|(ms, c)| (Duration::from_millis(*ms), c.to_string()))
                    .collect(),
                endless: false,
                sent: vec![],
                last: Instant::now(),
            }
        }
    }

    impl BoxLink for ScriptLink {
        fn send_line(&mut self, line: &str) -> Result<(), RadioError> {
            self.sent.push(line.to_string());
            Ok(())
        }
        fn send_raw(&mut self, _: &[u8]) -> Result<(), RadioError> {
            Ok(())
        }
        fn recv(&mut self, wait: Duration) -> Result<Option<String>, RadioError> {
            if let Some((delay, _)) = self.chunks.front() {
                let left = delay.saturating_sub(self.last.elapsed());
                if left > wait {
                    std::thread::sleep(wait);
                    return Ok(None);
                }
                std::thread::sleep(left);
                self.last = Instant::now();
                return Ok(self.chunks.pop_front().map(|(_, c)| c));
            }
            if self.endless {
                std::thread::sleep(Duration::from_millis(10));
                return Ok(Some("x\n".into()));
            }
            std::thread::sleep(wait.min(Duration::from_millis(20)));
            Ok(None)
        }
        fn close(&mut self) {}
        fn bytes(&self) -> (u64, u64) {
            (0, 0)
        }
        fn charset(&self) -> MailCharset {
            MailCharset::Latin1
        }
    }

    #[test]
    fn didadit_needs_silence_without_prompt() {
        // Echte Übertragung: Ankündigung, Blockkopf, dann Stille.
        let mut link = ScriptLink::new(&[
            "Kopf\n\nStarte DIDADIT-Download\n\n#DIDADIT#\n",
            "\u{1}FILENAME=x.zip\n",
        ]);
        let abort = AtomicBool::new(false);
        let mut d = Dialog::new(&mut link, &abort);
        d.send("R OE2WAO 116").unwrap();
        let err = d.wait_prompt(Duration::from_millis(300)).unwrap_err();
        assert!(
            matches!(&err, RadioError::Binary(c) if c == "R OE2WAO 116"),
            "{err:?}"
        );
        // Nachgemachte Zeilen im Mailtext: der Prompt folgt, kein Abbruch.
        let mut link = ScriptLink::new(&[
            "Starte DIDADIT-Download\n#DIDADIT#\n",
            "weiter im Text\n",
            "1(OE2WAO)-->",
        ]);
        let mut d = Dialog::new(&mut link, &abort);
        d.send("R OE2WAO 5").unwrap();
        let (out, _) = d.wait_prompt(Duration::from_millis(300)).unwrap();
        assert!(out.contains("weiter im Text"));
    }

    #[test]
    fn reply_size_is_capped() {
        let mut link = ScriptLink::new(&["0123456789\n", "0123456789\n"]);
        let abort = AtomicBool::new(false);
        let mut d = Dialog::with_limits(&mut link, &abort, 15, Duration::from_secs(5));
        d.send("R OE2WAO 1").unwrap();
        let err = d.wait_prompt(Duration::from_secs(1)).unwrap_err();
        let RadioError::Io(t) = err else {
            panic!("{err:?}")
        };
        assert!(t.starts_with("Antwort der Box zu groß ("), "{t}");
        assert!(t.contains("„R OE2WAO 1“"), "{t}");
    }

    #[test]
    fn command_total_time_is_capped() {
        let mut link = ScriptLink::new(&[]);
        link.endless = true;
        let abort = AtomicBool::new(false);
        let mut d = Dialog::with_limits(&mut link, &abort, 1 << 30, Duration::from_millis(100));
        d.send("D").unwrap();
        let err = d.wait_prompt(Duration::from_secs(10)).unwrap_err();
        assert!(
            matches!(&err, RadioError::Timeout(t) if t.contains("Gesamtdauer")),
            "{err:?}"
        );
    }

    #[test]
    fn prompt_with_wrong_dir_in_body_is_ignored() {
        let mut link = ScriptLink::new(&["Text\n", "foo (EVIL)-->", "\nweiter\n", "1(OE2WAO)-->"]);
        let abort = AtomicBool::new(false);
        let mut d = Dialog::new(&mut link, &abort);
        d.send("R OE2WAO 1").unwrap();
        let (out, dir) = d
            .wait_prompt_in(Duration::from_secs(1), Some("oe2wao"))
            .unwrap();
        assert_eq!(dir, "OE2WAO");
        assert_eq!(out, "Text\nfoo (EVIL)-->\nweiter\n");
        assert_eq!(d.dir(), Some("OE2WAO"));
    }

    #[test]
    fn paging_only_at_line_start() {
        let mut link = ScriptLink::new(&["Zeile +?>", "\nSeite\n+?>", "\n1(OE2WAO)-->"]);
        let abort = AtomicBool::new(false);
        let mut d = Dialog::new(&mut link, &abort);
        d.send("R OE2WAO 1").unwrap();
        let (out, _) = d.wait_prompt(Duration::from_secs(1)).unwrap();
        assert_eq!(out, "Zeile +?>\nSeite\n\n");
        assert_eq!(link.sent, vec!["R OE2WAO 1", "C"]);
    }

    /// Letzte nicht leere Zeile endet auf `>` (wie ein MBL-Prompt).
    fn mbl_prompt(b: &str) -> bool {
        b.lines()
            .rev()
            .find(|l| !l.trim().is_empty())
            .is_some_and(|l| l.trim_end().ends_with('>'))
    }

    #[test]
    fn prompt_needs_quiet() {
        // Ein Titel `Re: <OE2XZR>` endet auf `>`, ist aber kein Prompt: es
        // kommen danach noch Daten.
        let mut link =
            ScriptLink::timed(&[(0, "12 Re: <OE2XZR>\n"), (100, "13 Weiter\nde OE0BOX>\n")]);
        let abort = AtomicBool::new(false);
        let mut d = Dialog::new(&mut link, &abort);
        d.send("L 12-").unwrap();
        let t0 = Instant::now();
        let out = d
            .wait_quiet(
                &mbl_prompt,
                Duration::from_millis(500),
                Duration::from_secs(5),
            )
            .unwrap();
        assert_eq!(out, "12 Re: <OE2XZR>\n13 Weiter\nde OE0BOX>\n");
        assert!(
            t0.elapsed() >= Duration::from_millis(550),
            "{:?}",
            t0.elapsed()
        );
        // Der Puffer ist danach leer.
        let err = d
            .wait_quiet(
                &mbl_prompt,
                Duration::from_millis(50),
                Duration::from_millis(100),
            )
            .unwrap_err();
        assert!(
            matches!(&err, RadioError::Timeout(t) if t == "100 ms ohne Daten bei „L 12-“"),
            "{err:?}"
        );
    }

    #[test]
    fn quiet_longer_than_idle_still_ends() {
        let mut link = ScriptLink::new(&["de OE0BOX>\n"]);
        let abort = AtomicBool::new(false);
        let mut d = Dialog::new(&mut link, &abort);
        let out = d
            .wait_quiet(
                &mbl_prompt,
                Duration::from_millis(300),
                Duration::from_millis(100),
            )
            .unwrap();
        assert_eq!(out, "de OE0BOX>\n");
    }

    #[test]
    fn wait_quiet_honours_abort_and_max_time() {
        let mut link = ScriptLink::new(&["de OE0BOX>\n"]);
        let abort = AtomicBool::new(true);
        let mut d = Dialog::new(&mut link, &abort);
        let err = d
            .wait_quiet(
                &mbl_prompt,
                Duration::from_millis(100),
                Duration::from_secs(1),
            )
            .unwrap_err();
        assert_eq!(err, RadioError::Aborted);
        let mut link = ScriptLink::new(&[]);
        link.endless = true;
        let abort = AtomicBool::new(false);
        let mut d = Dialog::with_limits(&mut link, &abort, 1 << 30, Duration::from_millis(100));
        d.send("L 1-").unwrap();
        let err = d
            .wait_quiet(
                &mbl_prompt,
                Duration::from_millis(100),
                Duration::from_secs(10),
            )
            .unwrap_err();
        assert!(
            matches!(&err, RadioError::Timeout(t) if t.contains("Gesamtdauer")),
            "{err:?}"
        );
    }

    #[test]
    fn sid_split_across_chunks() {
        use super::super::mbl::parse_sid;
        let mut link = ScriptLink::new(&["[BPQ-6.0", ".24.1-IHJM$]\n", "Hello Mike.\n"]);
        let abort = AtomicBool::new(false);
        let mut d = Dialog::new(&mut link, &abort);
        let sid_seen = |b: &str| b.lines().any(|l| parse_sid(l).is_some());
        let out = d.wait_for(&sid_seen, Duration::from_secs(1)).unwrap();
        assert_eq!(out, "[BPQ-6.0.24.1-IHJM$]\n");
        let sid = parse_sid(out.lines().next().unwrap()).unwrap();
        assert_eq!(sid.version, "6.0.24.1");
    }

    #[test]
    fn custom_pager_answers_with_empty_line() {
        use super::super::mbl::{Bpq, Profile};
        let mut link = ScriptLink::new(&[
            "12345  09-Dec PN     512 OE2WAO @OE0BOX DL1ABC Test\n<A>bort, <R Msg(s)>, <CR> = Continue..>",
            "12344  08-Dec BN    1024 ALL            N1ABC  Zeile +?>\n+?>",
            "\nde OE0BOX>\n",
        ]);
        let abort = AtomicBool::new(false);
        let mut d = Dialog::new(&mut link, &abort);
        d.set_pager(|b| Bpq.paging(b));
        d.set_pager_answer("");
        d.send("L 1-").unwrap();
        let out = d
            .wait_quiet(
                &mbl_prompt,
                Duration::from_millis(100),
                Duration::from_secs(1),
            )
            .unwrap();
        assert_eq!(
            out,
            "12345  09-Dec PN     512 OE2WAO @OE0BOX DL1ABC Test\n\
             12344  08-Dec BN    1024 ALL            N1ABC  Zeile +?>\n+?>\nde OE0BOX>\n"
        );
        // Nur die BPQ-Pause wird beantwortet, `+?>` nicht (OpenBCM-Erkennung aus).
        assert_eq!(link.sent, vec!["L 1-", ""]);
    }

    #[test]
    fn error_texts_name_the_step() {
        let e = RadioError::Timeout("60 s ohne Daten bei „D OE2WAO -1“".into());
        assert_eq!(
            e.to_string(),
            "Box antwortet nicht (60 s ohne Daten bei „D OE2WAO -1“)"
        );
    }
}
