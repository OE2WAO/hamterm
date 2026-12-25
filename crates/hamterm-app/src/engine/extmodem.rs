//! Externe Modems (ARDOP): Meldungen des Modems gehen an die einzige Sitzung
//! des Ports ([`ModemLink`]), ein `Connected` ohne eigenen Aufbau wird wie ein
//! eingehender AX.25-Connect behandelt (gleiche Zulassungsregeln, Kennzeile
//! und Begrüßung), und der Zustand des Ports geht als
//! [`Event::PortExtModem`] an die Oberfläche.
//!
//! Rufkollision: Meldet das Modem während des eigenen Aufbaus eine
//! Verbindung mit einer anderen Station, endet der eigene Aufbau
//! (`Refused`) und die Verbindung wird als eingehend behandelt – nie bleibt
//! eine fremde Verbindung ohne Sitzung offen (angenommen oder `ABORT`).
//!
//! Nach jedem `ABORT` wartet ein neuer Verbindungsaufbau auf dem Port, bis
//! das Modem `DISCONNECTED` meldet (höchstens [`ABORT_HOLD_MS`]): sonst
//! beendete die verspätete Meldung den neuen Aufbau als abgelehnt.
//!
//! Nutzdaten erscheinen nie im Monitor oder Protokoll, nur ihre Länge.

use hamterm_ax25::{Callsign, DisconnectReason, LinkState};
use hamterm_transport::{ExtModemCmd, ExtModemEvent, PortId};

use super::session_link::SessionLink;
use super::state::{Engine, PortTx, MAX_LIVE_SESSIONS, MODEM_DISCONNECT_MS, MSG_RESTORING};
use super::{Event, ExtModemPortState, SessionId};
use crate::incoming::{self, Decision};

/// So lange wartet ein Verbindungsaufbau nach einem `ABORT` höchstens auf
/// das `DISCONNECTED` des Modems.
pub(super) const ABORT_HOLD_MS: u64 = 3_000;
/// Meldet das Modem `NEWSTATE DISC`, ist es frei: Die Wartezeit nach einem
/// `ABORT` schrumpft auf diese Spanne (für ein `DISCONNECTED` danach).
pub(super) const DISC_HOLD_MS: u64 = 500;

/// Laufzeitzustand eines Modemports.
#[derive(Default)]
pub(crate) struct ExtPort {
    pub state: ExtModemPortState,
    /// Gerufenes eigenes Rufzeichen des nächsten eingehenden Rufs (`TARGET`).
    target: Option<String>,
    /// Nach einem `ABORT`: bis dahin (ms) kein neuer Verbindungsaufbau.
    hold_until: Option<u64>,
}

impl Engine {
    /// Laufende (nicht getrennte) Modemsitzung des Ports.
    pub(super) fn modem_session(&self, port: PortId) -> Option<SessionId> {
        self.sessions
            .iter()
            .find(|(_, s)| {
                s.port == port
                    && matches!(s.link, SessionLink::Modem(_))
                    && s.link.state() != LinkState::Disconnected
            })
            .map(|(id, _)| *id)
    }

    /// Ist `port` laut Einstellungen ein externes Modem?
    pub(super) fn is_modem_port(&self, port: PortId) -> bool {
        self.settings.ports.iter().any(|p| {
            p.id == port && matches!(p.kind, crate::settings::PortKind::ExternalModem { .. })
        })
    }

    /// Nummer der Modemverbindung, an die die verbundene Sitzung des Ports
    /// gebunden ist.
    fn modem_session_bound(&self, port: PortId) -> Option<u64> {
        let s = self.sessions.get(&self.modem_session(port)?)?;
        match &s.link {
            SessionLink::Modem(m) if m.state() == LinkState::Connected => Some(m.session()),
            _ => None,
        }
    }

    /// Prüft einen Verbindungswunsch auf dem Modemport `port` (Name `name`).
    pub(super) fn ext_connect_check(
        &self,
        port: PortId,
        name: &str,
        via: &[String],
    ) -> Result<(), String> {
        if !via.is_empty() {
            return Err(format!(
                "Port {name} ist ein Modemport: keine Digipeater möglich"
            ));
        }
        if self.modem_session(port).is_some() {
            return Err(format!(
                "Das Modem an Port {name} hat schon eine Verbindung"
            ));
        }
        let now = self.now_ms();
        if self
            .ext
            .get(&port)
            .and_then(|e| e.hold_until)
            .is_some_and(|t| now < t)
        {
            return Err(format!(
                "Das Modem an Port {name} beendet noch die letzte Verbindung – bitte gleich \
                 noch einmal"
            ));
        }
        Ok(())
    }

    /// Gibt die gesammelten Aufträge einer Modemsitzung an ihren Port.
    pub(super) fn flush_modem_cmds(&mut self, id: SessionId) {
        let Some(s) = self.sessions.get_mut(&id) else {
            return;
        };
        let port = s.port;
        for cmd in s.link.take_modem_cmds() {
            self.ext_send(port, cmd);
        }
    }

    /// Auftrag an das Modem des Ports (ohne Warten; der Treiber puffert).
    pub(super) fn ext_send(&mut self, port: PortId, cmd: ExtModemCmd) {
        if cmd == ExtModemCmd::Abort {
            let until = self.now_ms() + ABORT_HOLD_MS;
            self.ext.entry(port).or_default().hold_until = Some(until);
        }
        // Die Schlange ist unbegrenzt: Nur ein beendeter Treiber verwirft.
        let res = match self.ports.get(&port).map(|p| &p.tx) {
            Some(PortTx::ExtModem(tx)) => tx.send(cmd),
            Some(PortTx::Frames(_)) | None => {
                self.debug(port, "Kein Modemport – Auftrag an das Modem verworfen");
                return;
            }
        };
        if res.is_err() {
            self.debug(port, "Modem nicht offen – Auftrag verworfen");
        }
    }

    /// Ändert den Zustand des Modemports; meldet ihn, wenn er sich ändert.
    fn ext_update(&mut self, port: PortId, f: impl FnOnce(&mut ExtModemPortState)) {
        let st = &mut self.ext.entry(port).or_default().state;
        let old = st.clone();
        f(st);
        if *st != old {
            let state = st.clone();
            self.emit(Event::PortExtModem { id: port, state });
        }
    }

    /// Port meldet „bereit“: frischer Zustand ohne Verbindung.
    pub fn ext_port_up(&mut self, port: PortId) {
        self.ext.insert(port, ExtPort::default());
        let state = ExtModemPortState::default();
        self.emit(Event::PortExtModem { id: port, state });
    }

    /// Verbindung zum Modem verloren (Port getrennt oder beendet): eine
    /// laufende Sitzung endet mit Zeitüberschreitung.
    pub fn ext_port_lost(&mut self, port: PortId) {
        if let Some(id) = self.modem_session(port) {
            self.debug(port, "Verbindung zum Modem verloren");
            let out = self
                .sessions
                .get_mut(&id)
                .and_then(|s| s.link.as_modem_mut())
                .map(|m| m.end(DisconnectReason::Timeout))
                .unwrap_or_default();
            self.handle_outputs(id, out);
        }
        if let Some(e) = self.ext.get_mut(&port) {
            e.target = None;
            e.hold_until = None;
        }
        self.ext_update(port, |s| *s = ExtModemPortState::default());
    }

    /// Meldung des Modems am Port `port`.
    pub fn on_ext_modem(&mut self, port: PortId, ev: ExtModemEvent) {
        match ev {
            ExtModemEvent::Connected {
                remote,
                bandwidth,
                session,
            } => {
                let remote = remote.trim().to_string();
                let target = self.ext.get_mut(&port).and_then(|e| e.target.take());
                self.ext_connected(port, remote.clone(), bandwidth, session, target);
                // Die Portanzeige nennt nur eine Verbindung mit Sitzung, nie
                // einen abgewiesenen Anrufer.
                if self.modem_session_bound(port) == Some(session) {
                    self.ext_update(port, |s| {
                        s.remote = Some(remote);
                        s.bandwidth = bandwidth;
                    });
                }
            }
            ExtModemEvent::Target(call) => {
                self.ext.entry(port).or_default().target = Some(call.trim().to_string());
            }
            ExtModemEvent::Disconnected => {
                if let Some(e) = self.ext.get_mut(&port) {
                    e.hold_until = None;
                    e.target = None;
                }
                self.ext_update(port, |s| {
                    s.remote = None;
                    s.bandwidth = None;
                    s.buffer = 0;
                });
                self.ext_forward(port, &ExtModemEvent::Disconnected);
                // Ein ABORT als Antwort darauf (ModemLink im Aufbau) sperrt
                // nicht: Das Modem hat eben getrennt gemeldet.
                if let Some(e) = self.ext.get_mut(&port) {
                    e.hold_until = None;
                }
            }
            ExtModemEvent::Data(d) => {
                if self.modem_session(port).is_some() {
                    self.ext_forward(port, &ExtModemEvent::Data(d));
                } else {
                    self.debug(
                        port,
                        format!("Modem: {} Byte ohne Verbindung verworfen", d.len()),
                    );
                }
            }
            ExtModemEvent::Buffer(n) => {
                self.ext_update(port, |s| s.buffer = n);
                self.ext_forward(port, &ExtModemEvent::Buffer(n));
            }
            ExtModemEvent::Busy(b) => self.ext_update(port, |s| s.busy = b),
            ExtModemEvent::NewState(st) => {
                self.debug(port, format!("Modem: Zustand {st}"));
                // `DISC` beendet einen eigenen Aufbau (ardopcf meldet einen
                // gescheiterten Ruf womöglich nur so).
                let disc = st.trim().eq_ignore_ascii_case("DISC");
                self.ext_forward(port, &ExtModemEvent::NewState(st));
                if disc {
                    let until = self.now_ms() + DISC_HOLD_MS;
                    if let Some(h) = self.ext.get_mut(&port).and_then(|e| e.hold_until.as_mut()) {
                        *h = (*h).min(until);
                    }
                }
            }
            ExtModemEvent::Fault(t) => self.debug(port, format!("Modem meldet Fehler: {t}")),
            ExtModemEvent::Info(t) => self.debug(port, format!("Modem: {t}")),
            ExtModemEvent::Id(raw) => {
                let text = String::from_utf8_lossy(&raw).trim().to_string();
                self.debug(port, format!("Modem: Kennung {text}"));
            }
            // PTT kommt als `PortEvent::Transmit`; Anrufe zeigt erst `Connected`.
            ExtModemEvent::Ptt(_) | ExtModemEvent::Pending | ExtModemEvent::CancelPending => {}
        }
    }

    /// Meldung an die laufende Modemsitzung des Ports. Sinkt der Puffer
    /// des Modems, verlängert das ein wartendes sanftes Trennen.
    fn ext_forward(&mut self, port: PortId, ev: &ExtModemEvent) {
        let Some(id) = self.modem_session(port) else {
            return;
        };
        let now = self.now_ms();
        let Some(s) = self.sessions.get_mut(&id) else {
            return;
        };
        let Some(m) = s.link.as_modem_mut() else {
            return;
        };
        let before = m.tx_buffer();
        let out = m.on_event(ev, now);
        let progress = matches!(ev, ExtModemEvent::Buffer(n) if *n < before);
        if progress && s.disc_deadline.is_some() {
            s.disc_deadline = Some(now + MODEM_DISCONNECT_MS);
        }
        self.handle_outputs(id, out);
    }

    /// `CONNECTED`: bindet den eigenen Aufbau zur gerufenen Station; sonst
    /// endet eine laufende Sitzung des Ports und die Verbindung ist eingehend.
    fn ext_connected(
        &mut self,
        port: PortId,
        remote: String,
        bandwidth: Option<u32>,
        session: u64,
        target: Option<String>,
    ) {
        let parsed = Callsign::parse(&remote).ok();
        if let Some(id) = self.modem_session(port) {
            let Some(s) = self.sessions.get(&id) else {
                return;
            };
            let state = s.link.state();
            let own = s.link.remote().clone();
            let same = parsed.as_ref() == Some(&own);
            // Wiederholte Meldung derselben Verbindung: nichts Neues.
            let bound = match &s.link {
                SessionLink::Modem(m) => m.session(),
                SessionLink::Ax25(_) => 0,
            };
            if same && state != LinkState::Connecting && bound == session {
                return;
            }
            if state == LinkState::Connecting && same {
                let ev = ExtModemEvent::Connected {
                    remote,
                    bandwidth,
                    session,
                };
                self.ext_forward(port, &ev);
                return;
            }
            let reason = if state == LinkState::Connecting {
                self.debug(
                    port,
                    format!(
                        "Modem meldet Verbindung mit {remote} – eigener Verbindungsaufbau zu \
                         {own} beendet"
                    ),
                );
                DisconnectReason::Refused
            } else {
                self.debug(
                    port,
                    format!(
                        "Modem meldet neue Verbindung mit {remote} – Verbindung mit {own} \
                         beendet"
                    ),
                );
                DisconnectReason::Remote
            };
            let out = self
                .sessions
                .get_mut(&id)
                .and_then(|s| s.link.as_modem_mut())
                .map(|m| m.end(reason))
                .unwrap_or_default();
            self.handle_outputs(id, out);
        }
        self.ext_incoming(port, &remote, parsed, session, target);
    }

    /// Eingehende Modemverbindung: annehmen (Sitzung, Kennzeile, Begrüßung)
    /// oder sofort `ABORT`.
    fn ext_incoming(
        &mut self,
        port: PortId,
        remote_text: &str,
        remote: Option<Callsign>,
        session: u64,
        target: Option<String>,
    ) {
        let Some(remote) = remote else {
            self.debug(
                port,
                format!("Verbindung mit „{remote_text}“ abgewiesen: Rufzeichen ungültig"),
            );
            self.ext_send(port, ExtModemCmd::Abort);
            return;
        };
        // Eigenes Rufzeichen: das gerufene, sonst das Hauptrufzeichen des Modems.
        let local = target
            .as_deref()
            .and_then(|t| Callsign::parse(t).ok())
            .or_else(|| {
                self.settings
                    .ext_modem_calls(port)
                    .first()
                    .and_then(|c| Callsign::parse(c).ok())
            });
        let Some(local) = local else {
            self.debug(
                port,
                format!(
                    "Verbindungswunsch von {remote} abgewiesen: kein eigenes Rufzeichen für \
                     das Modem"
                ),
            );
            self.ext_send(port, ExtModemCmd::Abort);
            return;
        };
        if self.restoring {
            self.debug(
                port,
                format!("Verbindungswunsch von {remote}: eingehend abgewiesen: {MSG_RESTORING}"),
            );
            self.ext_send(port, ExtModemCmd::Abort);
            return;
        }
        if self.live_count() >= MAX_LIVE_SESSIONS {
            self.debug(
                port,
                format!(
                    "Verbindungswunsch von {remote} abgelehnt: schon \
                     {MAX_LIVE_SESSIONS} Verbindungen offen"
                ),
            );
            self.ext_send(port, ExtModemCmd::Abort);
            self.report_rejected(port, local.to_string(), remote.to_string(), Vec::new());
            return;
        }
        // Mit SSID: genau die beim Modem angemeldeten Rufzeichen.
        if !self
            .settings
            .ext_modem_calls(port)
            .contains(&local.to_string())
        {
            self.debug(
                port,
                format!(
                    "Verbindungswunsch von {remote} an {local} nicht beantwortet: \
                     Port nicht für {local} freigegeben"
                ),
            );
            self.ext_send(port, ExtModemCmd::Abort);
            return;
        }
        let Some(params) = self.ports.get(&port).map(|p| p.cfg.link.clone()) else {
            return;
        };
        let (decision, note) = match self.directory.as_deref() {
            Some(dir) => incoming::decide_noted(
                &self.settings,
                dir,
                &local.to_string(),
                &remote.to_string(),
                chrono::Local::now().naive_local(),
            ),
            None => (Decision::Accept { greeting: None }, None),
        };
        let greeting = match decision {
            Decision::Reject => {
                let why = match &note {
                    Some(n) => format!("{n}; Einstellung eingehende Verbindungen"),
                    None => "Einstellung eingehende Verbindungen".to_string(),
                };
                self.debug(
                    port,
                    format!("Verbindungswunsch von {remote} an {local} abgewiesen ({why})"),
                );
                self.ext_send(port, ExtModemCmd::Abort);
                self.report_rejected(port, local.to_string(), remote.to_string(), Vec::new());
                return;
            }
            Decision::Accept { greeting } => {
                if let Some(n) = &note {
                    self.debug(port, format!("Verbindungswunsch von {remote}: {n}"));
                }
                greeting
            }
        };
        // Zur Sicherheit: Ein Port, der nicht annimmt, bekommt keine Sitzung,
        // auch wenn das Modem trotzdem eine Verbindung meldet.
        if !self
            .settings
            .ext_modem_config(port)
            .is_some_and(|c| c.listen)
        {
            self.debug(
                port,
                format!("Verbindungswunsch von {remote} abgewiesen: Port nimmt keine Rufe an"),
            );
            self.ext_send(port, ExtModemCmd::Abort);
            return;
        }
        let (link, out) =
            super::modem_link::ModemLink::new_incoming(local, remote.clone(), params, session);
        let id = self.add_session(port, SessionLink::Modem(link), Vec::new(), true, false, out);
        self.greet_incoming(id, port, &remote, greeting.as_deref());
    }
}

#[cfg(test)]
mod tests;
