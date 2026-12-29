//! Verbindung einer Sitzung: AX.25-Link oder externes Modem. Die Methoden
//! heißen wie bei [`Link`]; was es nur bei AX.25 gibt (Frames empfangen,
//! Sendemeldung, Kanal belegt), ist beim Modem wirkungslos.

use hamterm_ax25::{
    Callsign, Control, Frame, Link, LinkOutput, LinkParams, LinkState, LinkStats, SendId,
};
use hamterm_transport::ExtModemCmd;

use super::modem_link::ModemLink;

// AX.25 ist der Regelfall und liegt ohnehin in der Sitzung: nicht boxen.
#[allow(clippy::large_enum_variant)]
pub(super) enum SessionLink {
    Ax25(Link),
    Modem(ModemLink),
}

impl SessionLink {
    pub(super) fn state(&self) -> LinkState {
        match self {
            SessionLink::Ax25(l) => l.state(),
            SessionLink::Modem(m) => m.state(),
        }
    }

    pub(super) fn paclen(&self) -> usize {
        match self {
            SessionLink::Ax25(l) => l.paclen(),
            SessionLink::Modem(m) => m.paclen(),
        }
    }

    pub(super) fn params(&self) -> &LinkParams {
        match self {
            SessionLink::Ax25(l) => l.params(),
            SessionLink::Modem(m) => m.params(),
        }
    }

    /// Neue Parameter bei laufender Verbindung ([`Link::set_params`]).
    pub(super) fn set_params(&mut self, params: LinkParams, now_ms: u64) -> Vec<LinkOutput> {
        match self {
            SessionLink::Ax25(l) => l.set_params(params, now_ms),
            SessionLink::Modem(m) => {
                m.set_params(params);
                Vec::new()
            }
        }
    }

    pub(super) fn stats(&self) -> LinkStats {
        match self {
            SessionLink::Ax25(l) => l.stats(),
            SessionLink::Modem(m) => m.stats(),
        }
    }

    pub(super) fn local(&self) -> &Callsign {
        match self {
            SessionLink::Ax25(l) => l.local(),
            SessionLink::Modem(m) => m.local(),
        }
    }

    pub(super) fn remote(&self) -> &Callsign {
        match self {
            SessionLink::Ax25(l) => l.remote(),
            SessionLink::Modem(m) => m.remote(),
        }
    }

    /// Digipeater (beim Modem keine).
    pub(super) fn via(&self) -> &[Callsign] {
        match self {
            SessionLink::Ax25(l) => l.via(),
            SessionLink::Modem(_) => &[],
        }
    }

    pub(super) fn connect(&mut self, now_ms: u64) -> Vec<LinkOutput> {
        match self {
            SessionLink::Ax25(l) => l.connect(now_ms),
            SessionLink::Modem(m) => m.connect(now_ms),
        }
    }

    pub(super) fn disconnect(&mut self, now_ms: u64) -> Vec<LinkOutput> {
        match self {
            SessionLink::Ax25(l) => l.disconnect(now_ms),
            SessionLink::Modem(m) => m.disconnect(now_ms),
        }
    }

    pub(super) fn disconnect_now(&mut self) -> Vec<LinkOutput> {
        match self {
            SessionLink::Ax25(l) => l.disconnect_now(),
            SessionLink::Modem(m) => m.disconnect_now(),
        }
    }

    pub(super) fn send(&mut self, data: &[u8], now_ms: u64) -> (SendId, Vec<LinkOutput>) {
        match self {
            SessionLink::Ax25(l) => l.send(data, now_ms),
            SessionLink::Modem(m) => m.send(data, now_ms),
        }
    }

    /// Wie `send`, aber ungeteilt in einem I-Frame. Das Modem überträgt einen
    /// Bytestrom ohne Framegrenzen, dort ist es ein gewöhnliches `send`.
    pub(super) fn send_whole(&mut self, data: &[u8], now_ms: u64) -> (SendId, Vec<LinkOutput>) {
        match self {
            SessionLink::Ax25(l) => l.send_whole(data, now_ms),
            SessionLink::Modem(m) => m.send(data, now_ms),
        }
    }

    pub(super) fn tick(&mut self, now_ms: u64) -> Vec<LinkOutput> {
        match self {
            SessionLink::Ax25(l) => l.tick(now_ms),
            SessionLink::Modem(m) => m.tick(now_ms),
        }
    }

    pub(super) fn has_pending_data(&self) -> bool {
        match self {
            SessionLink::Ax25(l) => l.has_pending_data(),
            SessionLink::Modem(m) => m.has_pending_data(),
        }
    }

    pub(super) fn next_deadline(&self) -> Option<u64> {
        match self {
            SessionLink::Ax25(l) => l.next_deadline(),
            SessionLink::Modem(m) => m.next_deadline(),
        }
    }

    /// Frame der Gegenstelle (nur AX.25; beim Modem keine Ausgaben).
    pub(super) fn receive(&mut self, frame: &Frame, now_ms: u64) -> Vec<LinkOutput> {
        match self {
            SessionLink::Ax25(l) => l.receive(frame, now_ms),
            SessionLink::Modem(_) => Vec::new(),
        }
    }

    /// Port hat einen Frame gesendet (nur AX.25).
    pub(super) fn frame_sent(&mut self, control: Control, command: bool, now_ms: u64) {
        if let SessionLink::Ax25(l) = self {
            l.frame_sent(control, command, now_ms);
        }
    }

    /// Kanal belegt (DCD, nur AX.25).
    pub(super) fn channel_busy(&mut self, busy: bool, now_ms: u64) {
        if let SessionLink::Ax25(l) = self {
            l.channel_busy(busy, now_ms);
        }
    }

    /// Der AX.25-Link, falls die Sitzung über AX.25 läuft.
    #[allow(dead_code)]
    pub(super) fn as_ax25_mut(&mut self) -> Option<&mut Link> {
        match self {
            SessionLink::Ax25(l) => Some(l),
            SessionLink::Modem(_) => None,
        }
    }

    /// Die Modemverbindung, falls die Sitzung über ein externes Modem läuft.
    pub(super) fn as_modem_mut(&mut self) -> Option<&mut ModemLink> {
        match self {
            SessionLink::Ax25(_) => None,
            SessionLink::Modem(m) => Some(m),
        }
    }

    /// Aufträge ans Modem abholen (bei AX.25 immer leer).
    pub(super) fn take_modem_cmds(&mut self) -> Vec<ExtModemCmd> {
        match self {
            SessionLink::Ax25(_) => Vec::new(),
            SessionLink::Modem(m) => m.take_cmds(),
        }
    }
}
