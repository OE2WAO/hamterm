//! Verbindung über ein externes Modem (ARDOP), für die Engine wie ein
//! AX.25-Link, ohne I/O: Aufträge ans Modem sammeln sich bis
//! [`ModemLink::take_cmds`], Meldungen des Modems kommen über
//! [`ModemLink::on_event`]. Aufbau, Wiederholung und Bestätigung macht das
//! Modem selbst.

use hamterm_ax25::{
    Callsign, DisconnectReason, LinkOutput, LinkParams, LinkState, LinkStats, SendId,
};
use hamterm_transport::{ExtModemCmd, ExtModemEvent};

/// Höchstdauer des Verbindungsaufbaus.
const CONNECT_TIMEOUT_MS: u64 = 180_000;
/// So lange darf das Modem nach `DISCONNECT` auf `DISCONNECTED` warten lassen.
const DISCONNECT_TIMEOUT_MS: u64 = 30_000;

/// Sitzung über ein externes Modem.
pub(super) struct ModemLink {
    local: Callsign,
    remote: Callsign,
    params: LinkParams,
    state: LinkState,
    /// Nummer der Modemverbindung dieser Sitzung (aus `Connected`). Daten
    /// gehen nur an sie, nie an eine spätere Verbindung.
    session: u64,
    stats: LinkStats,
    /// Frist für Aufbau bzw. Abbau.
    deadline: Option<u64>,
    /// Nächste zu vergebende `SendId`.
    next_id: u64,
    /// Noch nicht zugestellte `send`-Aufrufe, der älteste zuerst, je mit
    /// dem Stand von `sent_total` nach seinen Bytes.
    pending: std::collections::VecDeque<(SendId, u64)>,
    /// Bytes, die diese Verbindung dem Modem übergeben hat.
    sent_total: u64,
    /// Vom Modem gemeldete, noch nicht gesendete Bytes.
    tx_buffer: usize,
    /// Noch nicht abgeholte Aufträge ans Modem.
    cmds: Vec<ExtModemCmd>,
    /// Das Modem hat seit dem Ruf `ISS` gemeldet (es sendet den Ruf):
    /// Erst danach beendet `NEWSTATE DISC` den Aufbau (eine verspätete
    /// Meldung der vorigen Verbindung nicht).
    call_started: bool,
}

impl ModemLink {
    /// Ausgehende Sitzung; der Aufbau beginnt mit [`ModemLink::connect`].
    pub(super) fn new_outgoing(local: Callsign, remote: Callsign, params: LinkParams) -> ModemLink {
        ModemLink {
            local,
            remote,
            params,
            state: LinkState::Disconnected,
            session: 0,
            stats: LinkStats::default(),
            deadline: None,
            next_id: 0,
            pending: Default::default(),
            sent_total: 0,
            tx_buffer: 0,
            cmds: Vec::new(),
            call_started: false,
        }
    }

    /// Angenommener Ruf: die Modemverbindung `session` besteht schon.
    pub(super) fn new_incoming(
        local: Callsign,
        remote: Callsign,
        params: LinkParams,
        session: u64,
    ) -> (ModemLink, Vec<LinkOutput>) {
        let mut link = Self::new_outgoing(local, remote, params);
        link.session = session;
        link.state = LinkState::Connected;
        (link, vec![LinkOutput::State(LinkState::Connected)])
    }

    pub(super) fn state(&self) -> LinkState {
        self.state
    }

    pub(super) fn paclen(&self) -> usize {
        self.params.paclen
    }

    pub(super) fn params(&self) -> &LinkParams {
        &self.params
    }

    /// Gilt für ab jetzt übergebene Daten.
    pub(super) fn set_params(&mut self, params: LinkParams) {
        self.params = params;
    }

    /// Gezählt werden nur die Nutzdaten.
    pub(super) fn stats(&self) -> LinkStats {
        self.stats
    }

    pub(super) fn local(&self) -> &Callsign {
        &self.local
    }

    pub(super) fn remote(&self) -> &Callsign {
        &self.remote
    }

    /// Nummer der Modemverbindung (0 vor `Connected`).
    pub(super) fn session(&self) -> u64 {
        self.session
    }

    /// Vom Modem gemeldete, noch nicht gesendete Bytes.
    pub(super) fn tx_buffer(&self) -> usize {
        self.tx_buffer
    }

    pub(super) fn connect(&mut self, now_ms: u64) -> Vec<LinkOutput> {
        if self.state != LinkState::Disconnected {
            return Vec::new();
        }
        self.cmds.push(ExtModemCmd::Connect {
            local: self.local.to_string(),
            remote: self.remote.to_string(),
        });
        self.state = LinkState::Connecting;
        self.deadline = Some(now_ms.saturating_add(CONNECT_TIMEOUT_MS));
        vec![LinkOutput::State(LinkState::Connecting)]
    }

    pub(super) fn disconnect(&mut self, now_ms: u64) -> Vec<LinkOutput> {
        if matches!(
            self.state,
            LinkState::Disconnected | LinkState::Disconnecting
        ) {
            return Vec::new();
        }
        if self.state == LinkState::Connecting {
            // Der Anruf sendet womöglich noch lange: sofort abbrechen.
            return self.disconnect_now();
        }
        self.cmds.push(ExtModemCmd::Disconnect);
        self.state = LinkState::Disconnecting;
        self.deadline = Some(now_ms.saturating_add(DISCONNECT_TIMEOUT_MS));
        vec![LinkOutput::State(LinkState::Disconnecting)]
    }

    pub(super) fn disconnect_now(&mut self) -> Vec<LinkOutput> {
        let mut out = Vec::new();
        if self.state != LinkState::Disconnected {
            self.cmds.push(ExtModemCmd::Abort);
            self.close(DisconnectReason::Local, &mut out);
        }
        out
    }

    /// Übergibt Daten ans Modem; nur bei bestehender Verbindung. Sonst wird
    /// nichts übergeben und es folgt kein `Delivered`.
    pub(super) fn send(&mut self, data: &[u8], _now_ms: u64) -> (SendId, Vec<LinkOutput>) {
        let id = SendId(self.next_id);
        self.next_id += 1;
        if self.state != LinkState::Connected {
            let msg = format!("Modem nicht verbunden: {} Byte verworfen", data.len());
            return (id, vec![LinkOutput::Debug(msg)]);
        }
        if data.is_empty() {
            return (id, vec![LinkOutput::Delivered(id)]);
        }
        self.stats.tx_bytes += data.len() as u64;
        self.sent_total += data.len() as u64;
        self.pending.push_back((id, self.sent_total));
        // Noch nicht abgeholt: an den letzten Auftrag anhängen. //COMP sendet
        // je Stück von höchstens 255 Byte; so wird daraus ein Auftrag.
        match self.cmds.last_mut() {
            Some(ExtModemCmd::Data { session, bytes }) if *session == self.session => {
                bytes.extend_from_slice(data)
            }
            _ => self.cmds.push(ExtModemCmd::Data {
                session: self.session,
                bytes: data.to_vec(),
            }),
        }
        (id, Vec::new())
    }

    /// Meldung des Modems. Was den Port und nicht die Sitzung betrifft, bleibt
    /// ohne Ausgabe.
    pub(super) fn on_event(&mut self, ev: &ExtModemEvent, _now_ms: u64) -> Vec<LinkOutput> {
        let mut out = Vec::new();
        if self.state == LinkState::Disconnected {
            return out;
        }
        let up = self.state != LinkState::Connecting;
        match ev {
            // Nur die gerufene Gegenstelle bindet die Sitzung; einen Anruf
            // dazwischen (Rufkollision) behandelt die Engine.
            ExtModemEvent::Connected {
                remote, session, ..
            } if !up && Callsign::parse(remote).is_ok_and(|c| c == self.remote) => {
                self.session = *session;
                self.state = LinkState::Connected;
                self.deadline = None;
                out.push(LinkOutput::State(LinkState::Connected));
            }
            ExtModemEvent::NewState(st) if self.state == LinkState::Connecting => {
                let st = st.trim();
                if st.eq_ignore_ascii_case("ISS") {
                    // ardopcf sendet den Ruf als ISS.
                    self.call_started = true;
                } else if st.eq_ignore_ascii_case("DISC") && self.call_started {
                    // Wie `Disconnected` im Aufbau.
                    self.cmds.push(ExtModemCmd::Abort);
                    self.close(DisconnectReason::Refused, &mut out);
                }
            }
            ExtModemEvent::Disconnected => {
                if !up {
                    // Falls die Meldung noch zu einer früheren Verbindung
                    // gehörte: den laufenden Anruf beenden.
                    self.cmds.push(ExtModemCmd::Abort);
                }
                let reason = match self.state {
                    LinkState::Connecting => DisconnectReason::Refused,
                    LinkState::Disconnecting => DisconnectReason::Local,
                    _ => DisconnectReason::Remote,
                };
                self.close(reason, &mut out);
            }
            ExtModemEvent::Data(d) if up => {
                self.stats.rx_bytes += d.len() as u64;
                out.push(LinkOutput::Data(d.clone()));
            }
            // Fortschritt statt erst `BUFFER 0`: Was nicht mehr im Puffer
            // des Modems liegt, ist gesendet (und von ARQ bestätigt).
            ExtModemEvent::Buffer(n) if up => {
                self.tx_buffer = *n;
                let acked = self.sent_total.saturating_sub(*n as u64);
                while let Some(&(id, end)) = self.pending.front() {
                    if end > acked {
                        break;
                    }
                    self.pending.pop_front();
                    out.push(LinkOutput::Delivered(id));
                }
            }
            _ => {}
        }
        out
    }

    pub(super) fn tick(&mut self, now_ms: u64) -> Vec<LinkOutput> {
        let mut out = Vec::new();
        if self.deadline.is_some_and(|d| now_ms >= d) {
            let reason = if self.state == LinkState::Disconnecting {
                DisconnectReason::Local
            } else {
                DisconnectReason::Timeout
            };
            self.cmds.push(ExtModemCmd::Abort);
            self.close(reason, &mut out);
        }
        out
    }

    /// Beendet die Sitzung ohne Auftrag ans Modem: Das Modem hat schon eine
    /// andere Verbindung (Rufkollision) bzw. ist nicht mehr erreichbar.
    pub(super) fn end(&mut self, reason: DisconnectReason) -> Vec<LinkOutput> {
        let mut out = Vec::new();
        if self.state != LinkState::Disconnected {
            self.close(reason, &mut out);
        }
        out
    }

    /// Ein `send` ist noch nicht zugestellt (das Modem hat noch zu senden).
    pub(super) fn has_pending_data(&self) -> bool {
        !self.pending.is_empty()
    }

    pub(super) fn next_deadline(&self) -> Option<u64> {
        self.deadline
    }

    /// Holt die gesammelten Aufträge ans Modem ab.
    pub(super) fn take_cmds(&mut self) -> Vec<ExtModemCmd> {
        std::mem::take(&mut self.cmds)
    }

    /// Ende der Verbindung; wie bei AX.25 erst `Closed`, dann der Zustand.
    fn close(&mut self, reason: DisconnectReason, out: &mut Vec<LinkOutput>) {
        if !self.pending.is_empty() {
            out.push(LinkOutput::Debug(format!(
                "{} unbestätigte Datenblöcke verworfen",
                self.pending.len()
            )));
            self.pending.clear();
        }
        self.tx_buffer = 0;
        self.deadline = None;
        self.state = LinkState::Disconnected;
        out.push(LinkOutput::Closed(reason));
        out.push(LinkOutput::State(LinkState::Disconnected));
    }
}

#[cfg(test)]
mod tests {
    use hamterm_ax25::DisconnectReason::{self, Local, Refused, Remote, Timeout};
    use LinkState::{Connected, Connecting, Disconnected, Disconnecting};

    use super::*;

    fn call(s: &str) -> Callsign {
        Callsign::parse(s).unwrap()
    }

    fn outgoing() -> ModemLink {
        ModemLink::new_outgoing(call("N0CALL"), call("N1CALL-2"), LinkParams::default())
    }

    fn connected_ev(session: u64) -> ExtModemEvent {
        ExtModemEvent::Connected {
            remote: "N1CALL-2".into(),
            bandwidth: Some(500),
            session,
        }
    }

    /// Ausgehend, verbunden (Verbindung 7), Aufträge abgeholt.
    fn connected() -> ModemLink {
        let mut l = outgoing();
        l.connect(0);
        l.on_event(&connected_ev(7), 10);
        l.take_cmds();
        l
    }

    fn closed(r: DisconnectReason) -> Vec<LinkOutput> {
        vec![LinkOutput::Closed(r), LinkOutput::State(Disconnected)]
    }

    /// Ohne Debug-Meldungen.
    fn quiet(out: Vec<LinkOutput>) -> Vec<LinkOutput> {
        out.into_iter()
            .filter(|o| !matches!(o, LinkOutput::Debug(_)))
            .collect()
    }

    fn data_cmd(session: u64, b: &[u8]) -> ExtModemCmd {
        ExtModemCmd::Data {
            session,
            bytes: b.to_vec(),
        }
    }

    #[test]
    fn connect_queues_command_and_connected_establishes() {
        let mut l = outgoing();
        assert_eq!(l.state(), Disconnected);
        assert_eq!(l.connect(0), vec![LinkOutput::State(Connecting)]);
        assert_eq!(
            l.take_cmds(),
            vec![ExtModemCmd::Connect {
                local: "N0CALL".into(),
                remote: "N1CALL-2".into()
            }]
        );
        assert!(l.take_cmds().is_empty());
        assert_eq!(
            l.on_event(&connected_ev(3), 10),
            vec![LinkOutput::State(Connected)]
        );
        assert_eq!(l.state(), Connected);
        assert_eq!(l.next_deadline(), None);
        // Zweiter Aufruf ohne Wirkung.
        assert!(l.connect(20).is_empty());
        assert!(l.take_cmds().is_empty());
    }

    #[test]
    fn incoming_is_connected_and_bound_to_its_session() {
        let (mut l, out) =
            ModemLink::new_incoming(call("N0CALL"), call("N1CALL"), LinkParams::default(), 9);
        assert_eq!(out, vec![LinkOutput::State(Connected)]);
        assert_eq!(l.state(), Connected);
        assert!(l.take_cmds().is_empty());
        l.send(b"hi", 0);
        assert_eq!(l.take_cmds(), vec![data_cmd(9, b"hi")]);
    }

    #[test]
    fn a_later_connected_does_not_rebind_the_session() {
        let mut l = connected();
        assert!(l.on_event(&connected_ev(8), 20).is_empty());
        l.send(b"x", 20);
        assert_eq!(l.take_cmds(), vec![data_cmd(7, b"x")]);
    }

    #[test]
    fn disconnected_gives_reason_by_state() {
        let mut l = connected();
        assert_eq!(l.on_event(&ExtModemEvent::Disconnected, 20), closed(Remote));
        assert_eq!(l.state(), Disconnected);
        assert!(l.on_event(&ExtModemEvent::Disconnected, 21).is_empty());

        let mut l = outgoing();
        l.connect(0);
        assert_eq!(
            l.on_event(&ExtModemEvent::Disconnected, 20),
            closed(Refused)
        );
        assert_eq!(l.next_deadline(), None);

        let mut l = connected();
        l.disconnect(20);
        assert_eq!(l.on_event(&ExtModemEvent::Disconnected, 30), closed(Local));
        assert_eq!(l.next_deadline(), None);
    }

    #[test]
    fn data_is_passed_on_and_counted() {
        let mut l = connected();
        assert_eq!(
            l.on_event(&ExtModemEvent::Data(b"abc".to_vec()), 20),
            vec![LinkOutput::Data(b"abc".to_vec())]
        );
        l.send(b"hello", 20);
        assert_eq!(l.stats().rx_bytes, 3);
        assert_eq!(l.stats().tx_bytes, 5);
        // Ohne Verbindung keine Daten.
        let mut l = outgoing();
        assert!(l
            .on_event(&ExtModemEvent::Data(b"a".to_vec()), 0)
            .is_empty());
        assert_eq!(l.stats().rx_bytes, 0);
    }

    #[test]
    fn buffer_zero_delivers_all_sends_in_order() {
        let mut l = connected();
        let ids: Vec<SendId> = [b"a", b"b", b"c"]
            .iter()
            .map(|d| {
                let (id, out) = l.send(*d, 20);
                assert!(out.is_empty());
                id
            })
            .collect();
        // Noch nicht abgeholt: ein Auftrag.
        assert_eq!(l.take_cmds(), vec![data_cmd(7, b"abc")]);
        assert!(l.has_pending_data());
        assert!(l.on_event(&ExtModemEvent::Buffer(5), 30).is_empty());
        assert_eq!(l.tx_buffer(), 5);
        assert!(l.has_pending_data());
        let want: Vec<LinkOutput> = ids.into_iter().map(LinkOutput::Delivered).collect();
        assert_eq!(l.on_event(&ExtModemEvent::Buffer(0), 40), want);
        assert_eq!(l.tx_buffer(), 0);
        assert!(!l.has_pending_data());
        assert!(l.on_event(&ExtModemEvent::Buffer(0), 50).is_empty());
    }

    #[test]
    fn buffer_progress_delivers_finished_sends_only() {
        let mut l = connected();
        let (a, _) = l.send(b"12345", 20);
        let (b, _) = l.send(b"678", 21);
        l.take_cmds();
        assert!(l.on_event(&ExtModemEvent::Buffer(8), 22).is_empty());
        // 4 Byte noch im Modem: der erste Block (5) ist durch, der zweite nicht.
        assert!(l.on_event(&ExtModemEvent::Buffer(6), 23).is_empty());
        assert_eq!(
            l.on_event(&ExtModemEvent::Buffer(3), 24),
            vec![LinkOutput::Delivered(a)]
        );
        assert!(l.has_pending_data());
        assert_eq!(
            l.on_event(&ExtModemEvent::Buffer(0), 25),
            vec![LinkOutput::Delivered(b)]
        );
        assert!(!l.has_pending_data());
    }

    #[test]
    fn sends_are_merged_only_while_queued() {
        let mut l = connected();
        l.send(b"ab", 20);
        l.send(b"cd", 20);
        assert_eq!(l.take_cmds(), vec![data_cmd(7, b"abcd")]);
        l.send(b"ef", 21);
        assert_eq!(l.take_cmds(), vec![data_cmd(7, b"ef")]);
        // Nach einem anderen Auftrag nicht mehr.
        l.send(b"g", 22);
        l.disconnect(23);
        l.send(b"h", 24);
        assert_eq!(
            l.take_cmds(),
            vec![data_cmd(7, b"g"), ExtModemCmd::Disconnect]
        );
    }

    #[test]
    fn new_state_disc_ends_a_connect_attempt() {
        let mut l = outgoing();
        l.connect(0);
        l.take_cmds();
        // Verspätete Meldung der vorigen Verbindung: der Ruf läuft weiter.
        assert!(l
            .on_event(&ExtModemEvent::NewState("DISC".into()), 20)
            .is_empty());
        assert_eq!(l.state(), Connecting);
        assert!(l
            .on_event(&ExtModemEvent::NewState("ISS".into()), 20)
            .is_empty());
        assert_eq!(
            l.on_event(&ExtModemEvent::NewState(" Disc ".into()), 20),
            closed(Refused)
        );
        assert_eq!(l.take_cmds(), vec![ExtModemCmd::Abort]);
        // Andere Zustände bzw. bestehende Verbindung: nichts.
        let mut l = outgoing();
        l.connect(0);
        l.take_cmds();
        assert!(l
            .on_event(&ExtModemEvent::NewState("DISCONNECTING".into()), 20)
            .is_empty());
        let mut l = connected();
        assert!(l
            .on_event(&ExtModemEvent::NewState("DISC".into()), 20)
            .is_empty());
        assert!(l.take_cmds().is_empty());
    }

    #[test]
    fn empty_send_is_delivered_at_once() {
        let mut l = connected();
        let (id, out) = l.send(b"", 20);
        assert_eq!(out, vec![LinkOutput::Delivered(id)]);
        assert!(l.take_cmds().is_empty());
        assert!(!l.has_pending_data());
    }

    #[test]
    fn send_without_connection_queues_nothing() {
        let mut l = outgoing();
        let (a, out) = l.send(b"x", 0);
        assert!(quiet(out).is_empty());
        l.connect(0);
        l.take_cmds();
        let (b, out) = l.send(b"y", 0);
        assert!(quiet(out).is_empty());
        assert_ne!(a, b);
        assert!(l.take_cmds().is_empty());
        assert!(!l.has_pending_data());
        assert_eq!(l.stats().tx_bytes, 0);
    }

    #[test]
    fn closing_drops_pending_sends() {
        let mut l = connected();
        l.send(b"x", 20);
        l.on_event(&ExtModemEvent::Buffer(1), 21);
        assert_eq!(
            quiet(l.on_event(&ExtModemEvent::Disconnected, 30)),
            closed(Remote)
        );
        assert!(!l.has_pending_data());
        assert_eq!(l.tx_buffer(), 0);
    }

    #[test]
    fn connect_times_out_after_180_s() {
        let mut l = outgoing();
        l.connect(0);
        l.take_cmds();
        assert_eq!(l.next_deadline(), Some(180_000));
        assert!(l.tick(179_999).is_empty());
        assert_eq!(l.tick(180_000), closed(Timeout));
        assert_eq!(l.take_cmds(), vec![ExtModemCmd::Abort]);
        assert_eq!(l.state(), Disconnected);
        assert_eq!(l.next_deadline(), None);
        assert!(l.tick(400_000).is_empty());
    }

    #[test]
    fn disconnect_waits_30_s_then_aborts() {
        let mut l = connected();
        assert_eq!(l.disconnect(0), vec![LinkOutput::State(Disconnecting)]);
        assert_eq!(l.take_cmds(), vec![ExtModemCmd::Disconnect]);
        assert!(l.disconnect(5).is_empty());
        assert_eq!(l.next_deadline(), Some(30_000));
        assert!(l.tick(29_999).is_empty());
        assert_eq!(l.tick(30_000), closed(Local));
        assert_eq!(l.take_cmds(), vec![ExtModemCmd::Abort]);
        assert_eq!(l.next_deadline(), None);
    }

    #[test]
    fn disconnect_now_aborts_at_once() {
        let mut l = connected();
        assert_eq!(l.disconnect_now(), closed(Local));
        assert_eq!(l.take_cmds(), vec![ExtModemCmd::Abort]);
        assert!(l.disconnect_now().is_empty());
        assert!(l.disconnect(0).is_empty());
        assert!(l.take_cmds().is_empty());
        // Auch beim Warten auf DISCONNECTED.
        let mut l = connected();
        l.disconnect(0);
        assert_eq!(l.disconnect_now(), closed(Local));
        assert_eq!(l.next_deadline(), None);
    }

    #[test]
    fn port_level_events_are_ignored() {
        let mut l = connected();
        for ev in [
            ExtModemEvent::Ptt(true),
            ExtModemEvent::Busy(true),
            ExtModemEvent::Target("N0CALL".into()),
            ExtModemEvent::Pending,
            ExtModemEvent::CancelPending,
            ExtModemEvent::NewState("ISS".into()),
            ExtModemEvent::Fault("x".into()),
            ExtModemEvent::Id(Vec::new()),
            ExtModemEvent::Info("x".into()),
        ] {
            assert!(l.on_event(&ev, 20).is_empty(), "{ev:?}");
        }
        assert_eq!(l.state(), Connected);
    }

    #[test]
    fn connected_from_another_station_does_not_bind() {
        let ev = |remote: &str, session| ExtModemEvent::Connected {
            remote: remote.into(),
            bandwidth: None,
            session,
        };
        let mut l = ModemLink::new_outgoing(call("N0CALL"), call("N0BOX"), LinkParams::default());
        l.connect(0);
        l.take_cmds();
        for other in ["N0OTHR", "N0BOX-1", "kein Rufzeichen", ""] {
            assert!(l.on_event(&ev(other, 4), 10).is_empty(), "{other}");
            assert_eq!(l.state(), Connecting);
        }
        assert_eq!(l.next_deadline(), Some(180_000));
        assert_eq!(
            l.on_event(&ev("n0box-0", 5), 20),
            vec![LinkOutput::State(Connected)]
        );
        l.send(b"x", 20);
        assert_eq!(l.take_cmds(), vec![data_cmd(5, b"x")]);
    }

    #[test]
    fn disconnected_while_connecting_also_aborts() {
        let mut l = outgoing();
        l.connect(0);
        l.take_cmds();
        assert_eq!(
            l.on_event(&ExtModemEvent::Disconnected, 20),
            closed(Refused)
        );
        assert_eq!(l.take_cmds(), vec![ExtModemCmd::Abort]);
        // Bei bestehender Verbindung ohne ABORT.
        let mut l = connected();
        l.on_event(&ExtModemEvent::Disconnected, 20);
        assert!(l.take_cmds().is_empty());
    }

    #[test]
    fn disconnect_while_connecting_aborts_at_once() {
        let mut l = outgoing();
        l.connect(0);
        l.take_cmds();
        assert_eq!(l.disconnect(10), closed(Local));
        assert_eq!(l.take_cmds(), vec![ExtModemCmd::Abort]);
        assert_eq!(l.state(), Disconnected);
        assert_eq!(l.next_deadline(), None);
        assert!(l.on_event(&connected_ev(3), 20).is_empty());
    }

    #[test]
    fn while_disconnecting_data_flows_but_nothing_new_is_sent() {
        let mut l = connected();
        let (id, _) = l.send(b"a", 20);
        l.disconnect(30);
        l.take_cmds();
        let (_, out) = l.send(b"b", 40);
        assert!(quiet(out).is_empty());
        assert!(l.take_cmds().is_empty());
        assert_eq!(
            l.on_event(&ExtModemEvent::Data(b"in".to_vec()), 50),
            vec![LinkOutput::Data(b"in".to_vec())]
        );
        assert!(l.on_event(&ExtModemEvent::Buffer(1), 60).is_empty());
        assert_eq!(
            l.on_event(&ExtModemEvent::Buffer(0), 70),
            vec![LinkOutput::Delivered(id)]
        );
        assert_eq!(l.state(), Disconnecting);
        assert_eq!(l.stats().tx_bytes, 1);
    }
}
