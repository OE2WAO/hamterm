//! Testhilfen: Engine ohne Netz mit einer verbundenen Sitzung.

use hamterm_ax25::{Address, Callsign, Control, Frame, Link, LinkParams};
use hamterm_transport::PortId;
use tokio::sync::broadcast;

use super::{TransferInfo, TransferState};
use crate::engine::state::Engine;
use crate::engine::{Event, SessionId};
use crate::monitor::Dir;
use crate::settings::Settings;

pub(super) struct T {
    pub e: Engine,
    pub id: SessionId,
    pub rx: broadcast::Receiver<Event>,
    pub dir: tempfile::TempDir,
}

fn cs(s: &str) -> Callsign {
    Callsign::parse(s).unwrap()
}

/// Engine mit einer verbundenen (eingehenden) Sitzung; Download-Ordner
/// im Temp-Ordner. Gesendete Frames erscheinen nur im Monitor.
pub(super) fn engine(receive: bool) -> T {
    let dir = tempfile::tempdir().unwrap();
    let (tx, rx) = broadcast::channel(4096);
    let mut st = Settings::default();
    st.transfer.download_dir = dir.path().to_string_lossy().into_owned();
    st.transfer.autobin_receive = receive;
    let mut e = Engine::new(st, tx, None, None);
    let sabm = Frame {
        addr: Address {
            dest: cs("OE2WAO"),
            src: cs("OE5DXL"),
            digis: vec![],
            command: true,
        },
        control: Control::SABM { p: true },
        pid: None,
        info: vec![],
    };
    let (link, out) = Link::accept(&sabm, cs("OE2WAO"), LinkParams::default(), 0);
    let link = super::super::session_link::SessionLink::Ax25(link);
    let id = e.add_session(PortId(1), link, vec![], true, false, out);
    T { e, id, rx, dir }
}

impl T {
    pub(super) fn events(&mut self) -> Vec<Event> {
        let mut v = Vec::new();
        while let Ok(e) = self.rx.try_recv() {
            v.push(e);
        }
        v
    }
}

pub(super) fn text_of(ev: &[Event]) -> String {
    ev.iter()
        .filter_map(|e| match e {
            Event::SessionData { text, .. } => Some(text.as_str()),
            _ => None,
        })
        .collect()
}

pub(super) fn transfers(ev: &[Event]) -> Vec<TransferInfo> {
    ev.iter()
        .filter_map(|e| match e {
            Event::Transfer { transfer, .. } => Some(transfer.clone()),
            _ => None,
        })
        .collect()
}

pub(super) fn states(ev: &[Event]) -> Vec<TransferState> {
    transfers(ev).iter().map(|t| t.state).collect()
}

/// Gesendete I-Frame-Texte (Monitor).
pub(super) fn sent(ev: &[Event]) -> Vec<String> {
    ev.iter()
        .filter_map(|e| match e {
            Event::Monitor(m)
                if m.dir == Dir::Tx && m.summary.as_ref().is_some_and(|s| s.kind == "I") =>
            {
                Some(m.text.clone())
            }
            _ => None,
        })
        .collect()
}
