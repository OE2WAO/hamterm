//! Verbindung über ein externes Modem (ARDOP), für die Engine wie ein
//! AX.25-Link. Bisher nur ein Platzhalter ohne Wirkung: Zustand immer
//! `Disconnected`, keine Ausgaben, keine Aufträge ans Modem.

// Noch nirgends angelegt (die Engine bindet externe Modems später an).
#![allow(dead_code)]

use hamterm_ax25::{Callsign, LinkOutput, LinkParams, LinkState, LinkStats, SendId};
use hamterm_transport::ExtModemCmd;

/// Sitzung über ein externes Modem.
pub(super) struct ModemLink {
    local: Callsign,
    remote: Callsign,
    params: LinkParams,
    /// Nächste zu vergebende `SendId`.
    next_id: u64,
    /// Noch nicht abgeholte Aufträge ans Modem.
    cmds: Vec<ExtModemCmd>,
}

impl ModemLink {
    pub(super) fn new(local: Callsign, remote: Callsign, params: LinkParams) -> ModemLink {
        ModemLink {
            local,
            remote,
            params,
            next_id: 0,
            cmds: Vec::new(),
        }
    }

    pub(super) fn state(&self) -> LinkState {
        LinkState::Disconnected
    }

    pub(super) fn paclen(&self) -> usize {
        self.params.paclen
    }

    pub(super) fn params(&self) -> &LinkParams {
        &self.params
    }

    pub(super) fn stats(&self) -> LinkStats {
        LinkStats::default()
    }

    pub(super) fn local(&self) -> &Callsign {
        &self.local
    }

    pub(super) fn remote(&self) -> &Callsign {
        &self.remote
    }

    pub(super) fn connect(&mut self, _now_ms: u64) -> Vec<LinkOutput> {
        Vec::new()
    }

    pub(super) fn disconnect(&mut self, _now_ms: u64) -> Vec<LinkOutput> {
        Vec::new()
    }

    pub(super) fn disconnect_now(&mut self) -> Vec<LinkOutput> {
        Vec::new()
    }

    pub(super) fn send(&mut self, _data: &[u8], _now_ms: u64) -> (SendId, Vec<LinkOutput>) {
        let id = SendId(self.next_id);
        self.next_id += 1;
        (id, Vec::new())
    }

    pub(super) fn tick(&mut self, _now_ms: u64) -> Vec<LinkOutput> {
        Vec::new()
    }

    pub(super) fn has_pending_data(&self) -> bool {
        false
    }

    pub(super) fn next_deadline(&self) -> Option<u64> {
        None
    }

    /// Holt die gesammelten Aufträge ans Modem ab.
    pub(super) fn take_cmds(&mut self) -> Vec<ExtModemCmd> {
        std::mem::take(&mut self.cmds)
    }
}
