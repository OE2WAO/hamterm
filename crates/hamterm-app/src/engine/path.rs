//! Verbinden über einen Pfad im Terminal: AX.25 zum ersten Knoten, danach
//! je Knoten `C <nächster>` bis zum Ziel (gemeinsamer
//! [`PathStepper`](crate::route::step::PathStepper), wie Mail über Funk).
//!
//! Die Sitzung ist eine gewöhnliche Terminal-Sitzung: Knotenmeldungen
//! laufen im Terminal mit, `*** connected to` führt wie bei Handverbindungen
//! die Kette (`SessionHops`), Anmelde-Automatik und Erkennung wechseln das
//! Ziel. Während der Schritte ist die Eingabe gesperrt; Trennen bricht ab.
//! Scheitert ein Schritt, bleibt die Verbindung zum Knoten bestehen.

use serde::{Deserialize, Serialize};

use super::state::Engine;
use super::{CommandReply, Event, SessionId};
use crate::own_calls::ProfileId;
use crate::route::step::{PathStepper, StepAction, StepError, StepFailure};
use crate::route::Route;
use hamterm_transport::PortId;

/// Eingabe während des Pfad-Aufbaus.
pub const MSG_PATH_BUSY: &str = "Verbindung über Pfad wird aufgebaut";

/// Stand des Pfad-Aufbaus einer Sitzung.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind")]
pub enum PathState {
    /// AX.25-Aufbau zum ersten Schritt bzw. Ruhe am Knoten vor dem Befehl.
    Connecting,
    /// Befehl an den Knoten gesendet, Warten auf `connected to`. `send` wie
    /// bei `CommandReply::Sent` (Bestätigung über `Delivered`): das Terminal
    /// zeigt den Befehl wie eine eigene Eingabe.
    Stepping { command: String, send: u64 },
    /// Ziel erreicht.
    Done,
    /// Ein Knoten erreichte den nächsten Schritt nicht (Verbindung zum
    /// Knoten bleibt, solange sie besteht).
    Failed { error: StepError },
    /// Abgebrochen (Trennen) bzw. der L2-Aufbau kam nicht zustande.
    Aborted,
}

/// Ereignisinhalt `Event::Path`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PathInfo {
    /// Ziel (Gegenstelle am Ende des Pfads).
    pub target: String,
    /// Pfad in einheitlicher Schreibweise (ohne Ziel).
    pub path: String,
    /// Laufender Schritt (1 = AX.25-Aufbau) und Zahl der Schritte.
    pub step: usize,
    pub total: usize,
    pub state: PathState,
}

impl Engine {
    /// `Command::ConnectPath`: Verbindung zum ersten Schritt des Pfads; mit
    /// Knoten übernimmt danach die Pfad-Automatik der Sitzung.
    pub fn connect_path(
        &mut self,
        port: PortId,
        profile: ProfileId,
        route: Route,
    ) -> Result<CommandReply, String> {
        let first = route.first().clone();
        let reply = self.connect(port, profile, &first.call, &first.digis)?;
        if let CommandReply::Session(id) = reply {
            if !route.is_direct() {
                if let Some(s) = self.sessions.get_mut(&id) {
                    s.path = Some(PathStepper::new(route));
                }
                self.emit_path(id, PathState::Connecting);
            }
        }
        Ok(reply)
    }

    /// Meldet den Stand; endet der Aufbau damit, wird die Automatik entfernt.
    fn emit_path(&mut self, id: SessionId, state: PathState) {
        let Some(s) = self.sessions.get_mut(&id) else {
            return;
        };
        let end = matches!(
            state,
            PathState::Done | PathState::Failed { .. } | PathState::Aborted
        );
        let st = if end { s.path.take() } else { None };
        let Some(st) = st.as_ref().or(s.path.as_ref()) else {
            return;
        };
        let (step, total) = st.step();
        let info = PathInfo {
            target: st.route().target().to_string(),
            path: st.route().text(),
            step,
            total,
            state,
        };
        self.emit(Event::Path { id, info });
    }

    /// Pfad-Aufbau der Sitzung läuft noch (Eingabe gesperrt).
    pub(super) fn path_busy(&self, id: SessionId) -> bool {
        self.sessions.get(&id).is_some_and(|s| s.path.is_some())
    }

    fn path_do(&mut self, id: SessionId, act: Option<StepAction>) {
        match act {
            None => {}
            Some(StepAction::Send(line)) => {
                // Die Antwort des Knotens beginnt eine neue Zeile (Prompt davor).
                if let Some(s) = self.sessions.get_mut(&id) {
                    s.hops.clear_line();
                }
                match self.send_id(id, &format!("{line}\n")) {
                    Ok(send) => {
                        self.emit_path(
                            id,
                            PathState::Stepping {
                                command: line,
                                send,
                            },
                        );
                    }
                    Err(message) => {
                        // Nicht gesendet: der Schritt endet sofort (nicht erst nach 120 s).
                        let act = self
                            .sessions
                            .get_mut(&id)
                            .and_then(|s| s.path.as_mut())
                            .and_then(|st| st.abort_step(StepFailure::SendFailed { message }));
                        self.path_do(id, act);
                    }
                }
            }
            Some(StepAction::Reached { .. }) => {
                self.path_target_reached(id);
                self.emit_path(id, PathState::Done);
            }
            Some(StepAction::Failed(error)) => {
                if let Some(port) = self.sessions.get(&id).map(|s| s.port) {
                    self.debug(port, format!("Pfad: {}", error.text()));
                }
                self.emit_path(id, PathState::Failed { error });
            }
        }
    }

    /// Ziel nach `!BEFEHL` erreicht: Es steht in der Kette wie nach einer
    /// Meldung `*** connected to <Ziel>` des Knotens (Tab-Name, Anmelde-
    /// Automatik, Erkennung).
    fn path_target_reached(&mut self, id: SessionId) {
        let Some(s) = self.sessions.get_mut(&id) else {
            return;
        };
        let Some(route) = s.path.as_ref().map(|p| p.route()) else {
            return;
        };
        if !route.reaches_by_command() {
            return;
        }
        let target = route.target().to_string();
        if let Some(hops) = s.hops.push_hop(&target) {
            self.emit(Event::SessionHops { id, hops });
            self.target_changed(id);
            self.login_target_changed(id);
        }
    }

    /// L2-Verbindung steht (Zustand `Connected`).
    pub(super) fn path_link_up(&mut self, id: SessionId) {
        let now = self.now_ms();
        let act = match self.sessions.get_mut(&id).and_then(|s| s.path.as_mut()) {
            Some(st) => st.link_up(now),
            None => return,
        };
        let stepping = self
            .sessions
            .get(&id)
            .and_then(|s| s.path.as_ref())
            .is_some_and(|st| st.stepping());
        if act.is_none() && stepping {
            // Erster Knoten erreicht: Schritt 2 beginnt mit der Ruhe am Knoten.
            self.emit_path(id, PathState::Connecting);
        }
        self.path_do(id, act);
    }

    /// Link neu aufgebaut (`LinkOutput::Reset`): ein laufender Knotenschritt
    /// endet sofort mit Fehler (der Knoten hat die Weiterverbindung verloren).
    pub(super) fn path_reset(&mut self, id: SessionId) {
        let act = match self.sessions.get_mut(&id).and_then(|s| s.path.as_mut()) {
            Some(st) => st.abort_step(StepFailure::Reset),
            None => return,
        };
        self.path_do(id, act);
    }

    /// Empfangener Text (ohne Steuerzeilen).
    pub(super) fn path_text(&mut self, id: SessionId, text: &str) {
        let now = self.now_ms();
        let (act, moved) = match self.sessions.get_mut(&id).and_then(|s| s.path.as_mut()) {
            Some(st) => {
                let before = st.step();
                let act = st.on_text(text, now);
                (act, st.step() != before)
            }
            None => return,
        };
        if act.is_none() && moved {
            // Zwischenknoten erreicht: nächster Schritt beginnt mit der Ruhe.
            self.emit_path(id, PathState::Connecting);
        }
        self.path_do(id, act);
    }

    /// Fristen (Ruhe am Knoten, 120 s je Schritt).
    pub(super) fn path_tick(&mut self, id: SessionId, now: u64) {
        let act = match self.sessions.get_mut(&id).and_then(|s| s.path.as_mut()) {
            Some(st) => st.poll(now),
            None => return,
        };
        self.path_do(id, act);
    }

    /// Verbindung getrennt: während der Knotenschritte ein Pfadfehler, sonst
    /// abgebrochen.
    pub(super) fn path_closed(&mut self, id: SessionId) {
        let act = match self.sessions.get_mut(&id).and_then(|s| s.path.as_mut()) {
            Some(st) => st.disconnected(),
            None => return,
        };
        match act {
            Some(a) => self.path_do(id, Some(a)),
            None => self.emit_path(id, PathState::Aborted),
        }
    }

    /// Trennen durch den Nutzer bricht den Aufbau ab.
    pub(super) fn path_abort(&mut self, id: SessionId) {
        if self.path_busy(id) {
            self.emit_path(id, PathState::Aborted);
        }
    }
}

#[cfg(test)]
mod tests;
