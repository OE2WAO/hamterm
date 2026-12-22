//! Schrittweiser Aufbau eines Pfads über Knoten, ohne Ein-/Ausgabe: Der
//! Aufrufer meldet den L2-Aufbau, empfangenen Text, die Zeit und das
//! Trennen; der Stepper sagt, was zu senden ist, wann das Ziel erreicht ist
//! oder warum es scheiterte. Genutzt von Mail über Funk (`EngineLink`) und
//! vom Terminal (Engine).
//!
//! Je Knotenschritt: Ruhe am Knoten abwarten (3 s ohne Daten, höchstens
//! 20 s), dann `C <nächster>` und höchstens 120 s auf
//! `*** connected to <nächster>` warten; Fehlermeldungen des Knotens
//! beenden den Aufbau.

use serde::{Deserialize, Serialize};

use super::{hop_command, Route};

/// Ruhe am Knoten vor dem nächsten `C`: so lange ohne Daten …
pub const QUIET_MS: u64 = 3_000;
/// … höchstens aber so lange warten.
pub const QUIET_MAX_MS: u64 = 20_000;
/// Frist je Knotenschritt bis `*** connected to`.
pub const HOP_TIMEOUT_MS: u64 = 120_000;

/// Längere angefangene Zeilen werden nicht aufgehoben.
const MAX_LINE: usize = 400;

/// Meldungen eines Knotens, dass der nächste Schritt gescheitert ist
/// (klein geschrieben; Vergleich ohne Groß/Klein). Erweiterbar.
const NODE_FAILURES: &[&str] = &[
    "*** failure with",
    "*** busy",
    "link failure",
    "*** no route",
    "not reachable",
    "disconnected",
    "*** reconnected to",
];

/// Einordnung einer Zeile des Knotens nach `C <ziel>`.
#[derive(Debug, PartialEq, Eq)]
pub enum HopLine {
    Connected,
    Failed,
    Other,
}

/// Rufzeichen ohne `-0`, groß.
fn norm_call(c: &str) -> String {
    let c = c.trim().to_ascii_uppercase();
    match c.strip_suffix("-0") {
        Some(base) => base.to_string(),
        None => c,
    }
}

/// Prüft eine Zeile auf `*** connected to <ziel>` (SSID genau) bzw. ein
/// Fehlermuster.
pub fn hop_line(line: &str, target: &str) -> HopLine {
    let low = line.to_ascii_lowercase();
    if NODE_FAILURES.iter().any(|p| low.contains(p)) {
        return HopLine::Failed;
    }
    if let Some(i) = low.find("connected to") {
        let rest = &line[i + "connected to".len()..];
        let word = rest
            .split(|c: char| c.is_whitespace() || c == ':' || c == ',')
            .find(|w| !w.is_empty())
            .unwrap_or("")
            // Satzzeichen davor/danach (`OE2XZR-8.`, `(OE2XZR-8)`).
            .trim_matches(|c: char| !c.is_ascii_alphanumeric());
        if norm_call(word) == norm_call(target) {
            return HopLine::Connected;
        }
    }
    HopLine::Other
}

/// Zeile der Anwendung (SID): `[` … `$]`, z. B. `[BPQ-6.0.24.1-IHJM$]`.
fn is_sid(line: &str) -> bool {
    let l = line.trim();
    l.starts_with('[') && l.ends_with("$]")
}

/// Prüft eine Zeile nach einem Befehl am Knoten (`!BEFEHL`): erreicht bei
/// `connected to` (ohne Rufzeichenvergleich) oder einer SID-Zeile, gescheitert
/// bei den Fehlermustern und `invalid command`.
pub fn app_line(line: &str) -> HopLine {
    let low = line.to_ascii_lowercase();
    if NODE_FAILURES.iter().any(|p| low.contains(p)) || low.contains("invalid command") {
        return HopLine::Failed;
    }
    if low.contains("connected to") || is_sid(line) {
        return HopLine::Connected;
    }
    HopLine::Other
}

/// Grund, warum ein Knoten den nächsten Schritt nicht erreichte.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind")]
pub enum StepFailure {
    /// Fehlermeldung des Knotens (die Zeile).
    Node { line: String },
    /// Keine Meldung `connected to` innerhalb der Frist (Sekunden).
    Timeout { secs: u64 },
    /// Verbindung zum Knoten getrennt.
    Disconnected,
    /// Der Befehl an den Knoten ließ sich nicht senden.
    SendFailed { message: String },
    /// Die Verbindung zum Knoten wurde während des Schritts neu aufgebaut.
    Reset,
}

/// Knoten `at` erreichte `next` nicht.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct StepError {
    pub at: String,
    pub next: String,
    pub why: StepFailure,
}

impl StepError {
    /// Deutscher Text, z. B. „Knoten OE0NOD erreichte OE0BOX-8 nicht
    /// (*** failure with OE0BOX-8)“.
    pub fn text(&self) -> String {
        let why = match &self.why {
            StepFailure::Node { line } => line.clone(),
            StepFailure::Timeout { secs } => format!("{secs} s ohne „connected to“"),
            StepFailure::Disconnected => "Verbindung getrennt".into(),
            StepFailure::SendFailed { message } => format!("Befehl nicht gesendet: {message}"),
            StepFailure::Reset => "Verbindung zum Knoten neu aufgebaut".into(),
        };
        format!("Knoten {} erreichte {} nicht ({why})", self.at, self.next)
    }
}

/// Was der Aufrufer tun soll.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StepAction {
    /// Diese Zeile an den Knoten senden (ohne Zeilenende).
    Send(String),
    /// Ziel erreicht; `rest` = nach der Meldung schon empfangener Text
    /// (gehört dem Ziel, z. B. Anmeldeabfrage).
    Reached { rest: String },
    /// Gescheitert; der Aufbau ist beendet.
    Failed(StepError),
}

#[derive(Debug)]
enum Phase {
    /// Warten auf den L2-Aufbau zum ersten Schritt.
    Link,
    /// Ruhe am Knoten abwarten (Begrüßung und Prompt verwerfen).
    Quiet { start: u64, last: u64 },
    /// `C …` gesendet, Warten auf die Meldung.
    Wait { start: u64, buf: String },
    /// Beendet (erreicht oder gescheitert).
    Done,
}

/// Aufbau eines Pfads (siehe Modul).
#[derive(Debug)]
pub struct PathStepper {
    route: Route,
    /// Index des Schritts, der gerade aufgebaut wird (0 = L2-Aufbau).
    idx: usize,
    phase: Phase,
}

impl PathStepper {
    pub fn new(route: Route) -> PathStepper {
        PathStepper {
            route,
            idx: 0,
            phase: Phase::Link,
        }
    }

    pub fn route(&self) -> &Route {
        &self.route
    }

    /// Schritt (1-basiert) und Zahl der Schritte; Schritt 1 = L2-Aufbau.
    pub fn step(&self) -> (usize, usize) {
        (self.idx + 1, self.route.hops.len())
    }

    /// Läuft noch (weder erreicht noch gescheitert).
    pub fn active(&self) -> bool {
        !matches!(self.phase, Phase::Done)
    }

    /// Schon über den L2-Aufbau hinaus (Knotenschritte laufen).
    pub fn stepping(&self) -> bool {
        matches!(self.phase, Phase::Quiet { .. } | Phase::Wait { .. })
    }

    /// Befehl des laufenden Knotenschritts (nach dem Senden).
    pub fn command(&self) -> Option<String> {
        match self.phase {
            Phase::Wait { .. } => Some(hop_command(&self.route.hops[self.idx])),
            _ => None,
        }
    }

    /// L2-Verbindung zum ersten Schritt steht.
    pub fn link_up(&mut self, now: u64) -> Option<StepAction> {
        if !matches!(self.phase, Phase::Link) {
            return None;
        }
        if self.route.is_direct() {
            self.phase = Phase::Done;
            return Some(StepAction::Reached {
                rest: String::new(),
            });
        }
        self.idx = 1;
        self.phase = Phase::Quiet {
            start: now,
            last: now,
        };
        None
    }

    fn fail(&mut self, why: StepFailure) -> StepAction {
        self.phase = Phase::Done;
        let at = self.route.hops[self.idx.saturating_sub(1)].call.clone();
        let next = self.route.hops[self.idx].call.clone();
        StepAction::Failed(StepError { at, next, why })
    }

    /// Empfangener Text (Zeilenende `\n`, Stücke beliebig geteilt).
    pub fn on_text(&mut self, text: &str, now: u64) -> Option<StepAction> {
        match &mut self.phase {
            Phase::Quiet { last, .. } => {
                if !text.is_empty() {
                    *last = now;
                }
                None
            }
            Phase::Wait { buf, .. } => {
                buf.push_str(text);
                let mut buf = std::mem::take(buf);
                let hop = &self.route.hops[self.idx];
                let next = hop.call.clone();
                let by_command = hop.app.is_some();
                while let Some(i) = buf.find('\n') {
                    let raw: String = buf.drain(..=i).collect();
                    let line = raw.trim();
                    let kind = if by_command {
                        app_line(line)
                    } else {
                        hop_line(line, &next)
                    };
                    match kind {
                        HopLine::Connected => {
                            if self.idx + 1 == self.route.hops.len() {
                                self.phase = Phase::Done;
                                // Erfolg über die SID-Zeile: sie gehört dem Ziel.
                                let rest = if by_command
                                    && !line.to_ascii_lowercase().contains("connected to")
                                {
                                    raw + &buf
                                } else {
                                    buf
                                };
                                return Some(StepAction::Reached { rest });
                            }
                            // Nächster Knoten: der Rest ist seine Begrüßung.
                            self.idx += 1;
                            self.phase = Phase::Quiet {
                                start: now,
                                last: now,
                            };
                            return None;
                        }
                        HopLine::Failed => {
                            return Some(self.fail(StepFailure::Node {
                                line: line.to_string(),
                            }))
                        }
                        HopLine::Other => {}
                    }
                }
                if buf.len() > MAX_LINE {
                    buf.clear();
                }
                if let Phase::Wait { buf: b, .. } = &mut self.phase {
                    *b = buf;
                }
                None
            }
            Phase::Link | Phase::Done => None,
        }
    }

    /// Zeit fortschreiben: nach der Ruhe den Befehl senden, nach der Frist
    /// scheitern.
    pub fn poll(&mut self, now: u64) -> Option<StepAction> {
        match self.phase {
            Phase::Quiet { start, last } => {
                if now.saturating_sub(last) < QUIET_MS && now.saturating_sub(start) < QUIET_MAX_MS {
                    return None;
                }
                self.phase = Phase::Wait {
                    start: now,
                    buf: String::new(),
                };
                Some(StepAction::Send(hop_command(&self.route.hops[self.idx])))
            }
            Phase::Wait { start, .. } if now.saturating_sub(start) >= HOP_TIMEOUT_MS => {
                Some(self.fail(StepFailure::Timeout {
                    secs: HOP_TIMEOUT_MS / 1000,
                }))
            }
            _ => None,
        }
    }

    /// Nächster Zeitpunkt, zu dem `poll` etwas tun kann.
    pub fn deadline(&self) -> Option<u64> {
        match self.phase {
            Phase::Quiet { start, last } => Some((last + QUIET_MS).min(start + QUIET_MAX_MS)),
            Phase::Wait { start, .. } => Some(start + HOP_TIMEOUT_MS),
            Phase::Link | Phase::Done => None,
        }
    }

    /// Laufenden Knotenschritt sofort mit `why` beenden (Befehl nicht
    /// gesendet, Verbindung neu aufgebaut); außerhalb der Schritte nichts.
    pub fn abort_step(&mut self, why: StepFailure) -> Option<StepAction> {
        self.stepping().then(|| self.fail(why))
    }

    /// Verbindung getrennt: während der Knotenschritte ein Fehler, sonst
    /// (noch im L2-Aufbau, schon beendet) nichts.
    pub fn disconnected(&mut self) -> Option<StepAction> {
        match self.phase {
            Phase::Quiet { .. } | Phase::Wait { .. } => Some(self.fail(StepFailure::Disconnected)),
            Phase::Link => {
                self.phase = Phase::Done;
                None
            }
            Phase::Done => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::parse_path;
    use super::*;

    #[test]
    fn hop_line_matches_target_exactly() {
        assert_eq!(
            hop_line("*** connected to OE0BOX-8", "OE0BOX-8"),
            HopLine::Connected
        );
        assert_eq!(
            hop_line("OE0NOD:OE0NOD} *** Connected to oe0box-8", "OE0BOX-8"),
            HopLine::Connected
        );
        assert_eq!(
            hop_line("*** connected to OE0BOX", "OE0BOX-0"),
            HopLine::Connected
        );
        assert_eq!(
            hop_line("*** connected to OE0BOX-9", "OE0BOX-8"),
            HopLine::Other
        );
        assert_eq!(hop_line("Willkommen am Knoten", "OE0BOX-8"), HopLine::Other);
        for l in [
            "*** connected to OE0BOX-8.",
            "*** connected to (OE0BOX-8)",
            "*** Connected to OE0BOX-8!",
            "*** connected to OE0BOX-8:BOX",
        ] {
            assert_eq!(hop_line(l, "OE0BOX-8"), HopLine::Connected, "{l}");
        }
        assert_eq!(
            hop_line("*** connected to OE0BOX-80.", "OE0BOX-8"),
            HopLine::Other
        );
        for l in [
            "*** failure with OE0BOX-8",
            "*** Busy from OE0BOX-8",
            "Link failure with OE0BOX-8",
            "*** no route to OE0BOX-8",
            "OE0BOX-8 not reachable",
            "*** disconnected from OE0BOX-8",
            "*** reconnected to OE0NOD",
        ] {
            assert_eq!(hop_line(l, "OE0BOX-8"), HopLine::Failed, "{l}");
        }
    }

    fn stepper(path: &str) -> PathStepper {
        PathStepper::new(parse_path(path, "OE2XZR-8").unwrap())
    }

    #[test]
    fn direct_route_is_reached_on_link_up() {
        let mut s = stepper("V DB0ABC");
        assert_eq!(s.step(), (1, 1));
        assert_eq!(
            s.link_up(0),
            Some(StepAction::Reached {
                rest: String::new()
            })
        );
        assert!(!s.active());
    }

    #[test]
    fn steps_through_two_nodes() {
        let mut s = stepper("OE2XGR, V DB0XYZ, OE2XZR");
        assert_eq!(s.step(), (1, 3));
        assert_eq!(s.poll(100_000), None, "vor dem L2-Aufbau nichts");
        assert_eq!(s.link_up(1_000), None);
        assert_eq!(s.step(), (2, 3));
        // Begrüßung verlängert die Ruhe.
        assert_eq!(s.on_text("Willkommen\nOE2XGR> ", 2_000), None);
        assert_eq!(s.deadline(), Some(5_000));
        assert_eq!(s.poll(4_999), None);
        assert_eq!(
            s.poll(5_000),
            Some(StepAction::Send("C OE2XZR V DB0XYZ".into()))
        );
        assert_eq!(s.command().as_deref(), Some("C OE2XZR V DB0XYZ"));
        // Meldung über zwei Stücke geteilt.
        assert_eq!(s.on_text("*** conn", 6_000), None);
        assert_eq!(s.on_text("ected to OE2XZR\nHallo vom ", 6_100), None);
        assert_eq!(s.step(), (3, 3));
        assert_eq!(s.poll(8_000), None);
        assert_eq!(s.on_text("Knoten\n", 8_000), None);
        assert_eq!(s.poll(11_000), Some(StepAction::Send("C OE2XZR-8".into())));
        assert_eq!(
            s.on_text("*** connected to OE2XZR-8\nlogin: ", 12_000),
            Some(StepAction::Reached {
                rest: "login: ".into()
            })
        );
        assert!(!s.active());
    }

    #[test]
    fn app_line_classifies() {
        assert_eq!(app_line("Connected to BBS"), HopLine::Connected);
        assert_eq!(app_line("*** connected to whatever"), HopLine::Connected);
        assert_eq!(app_line("[BPQ-6.0.24.1-IHJM$]"), HopLine::Connected);
        assert_eq!(app_line("Invalid command - Enter ?"), HopLine::Failed);
        assert_eq!(app_line("*** busy"), HopLine::Failed);
        assert_eq!(app_line("Willkommen"), HopLine::Other);
    }

    fn app_stepper() -> PathStepper {
        let mut s = stepper("OE2XZR, !BBS");
        s.link_up(0);
        assert_eq!(s.poll(3_000), Some(StepAction::Send("BBS".into())));
        assert_eq!(s.command().as_deref(), Some("BBS"));
        s
    }

    #[test]
    fn app_step_reached_after_connected_line() {
        let mut s = app_stepper();
        assert_eq!(
            s.on_text("Connected to BBS\n[BPQ-6.0.24.1-IHJM$]\nHello\n", 4_000),
            Some(StepAction::Reached {
                rest: "[BPQ-6.0.24.1-IHJM$]\nHello\n".into()
            })
        );
        assert!(!s.active());
    }

    #[test]
    fn app_step_reached_at_sid_line() {
        let mut s = app_stepper();
        assert_eq!(
            s.on_text("[FBB-7.05f-AB1FHMR$]\n", 4_000),
            Some(StepAction::Reached {
                rest: "[FBB-7.05f-AB1FHMR$]\n".into()
            })
        );
    }

    #[test]
    fn app_step_invalid_command_fails() {
        let mut s = app_stepper();
        let Some(StepAction::Failed(e)) = s.on_text("Invalid command - Enter ?\n", 4_000) else {
            panic!("kein Fehler");
        };
        assert!(matches!(e.why, StepFailure::Node { .. }));
        assert_eq!(e.at, "OE2XZR");
    }

    #[test]
    fn quiet_has_an_upper_limit() {
        let mut s = stepper("OE2XGR");
        s.link_up(0);
        for t in (1..20).map(|x| x * 1_000) {
            s.on_text("x\n", t);
            assert_eq!(s.poll(t), None);
        }
        assert_eq!(s.poll(20_000), Some(StepAction::Send("C OE2XZR-8".into())));
    }

    #[test]
    fn node_failure_timeout_and_disconnect() {
        let mut s = stepper("OE2XGR");
        s.link_up(0);
        s.poll(3_000);
        let Some(StepAction::Failed(e)) = s.on_text("*** busy from OE2XZR-8\n", 4_000) else {
            panic!("kein Fehler");
        };
        assert_eq!(
            e.text(),
            "Knoten OE2XGR erreichte OE2XZR-8 nicht (*** busy from OE2XZR-8)"
        );
        assert!(!s.active());

        let mut s = stepper("OE2XGR, OE2XZR");
        s.link_up(0);
        s.poll(3_000);
        s.on_text("*** connected to OE2XZR\n", 4_000);
        s.poll(7_000);
        assert_eq!(s.poll(126_999), None);
        let Some(StepAction::Failed(e)) = s.poll(127_000) else {
            panic!("keine Frist");
        };
        assert_eq!(e.at, "OE2XZR");
        assert_eq!(e.next, "OE2XZR-8");
        assert_eq!(e.why, StepFailure::Timeout { secs: 120 });
        assert_eq!(
            e.text(),
            "Knoten OE2XZR erreichte OE2XZR-8 nicht (120 s ohne „connected to“)"
        );

        let mut s = stepper("OE2XGR");
        s.link_up(0);
        let Some(StepAction::Failed(e)) = s.disconnected() else {
            panic!("kein Fehler");
        };
        assert_eq!(e.why, StepFailure::Disconnected);
        // Im L2-Aufbau getrennt: kein Pfadfehler.
        let mut s = stepper("OE2XGR");
        assert_eq!(s.disconnected(), None);
        assert!(!s.active());
    }
}
