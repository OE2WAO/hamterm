//! Bake: UI-Frames mit eigenem Text an ein Ziel (BEACON, CQ …), einmal oder
//! im Abstand wiederholt. Das Wiederholen gilt nur bis zum Programmende und
//! wird nicht gespeichert: hamterm sendet nach einem Start nie von selbst.

use hamterm_ax25::callsign::MAX_DIGIS;
use hamterm_ax25::{Address, Callsign, Control, Digi, Frame};
use hamterm_transport::PortId;
use serde::{Deserialize, Serialize};

use super::state::{parse_call, Engine, MSG_RESTORING};
use super::{CommandReply, Event};
use crate::incoming::station_values;
use crate::own_calls::ProfileId;
use crate::settings::{BEACON_INTERVAL_MAX, BEACON_INTERVAL_MIN};
use crate::{template, text};

/// Längster Text einer Bake (Bytes im Zeichensatz des Ports, N1).
pub const BEACON_MAX_BYTES: usize = 256;

/// Was gesendet wird. `text` mit Platzhaltern, je Aussendung neu ersetzt.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BeaconSpec {
    pub port: PortId,
    pub profile: ProfileId,
    pub ssid: u8,
    pub dest: String,
    pub via: Vec<String>,
    pub text: String,
}

/// Laufende Wiederholung, für die Anzeige.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BeaconStatus {
    pub port: PortId,
    pub from: String,
    pub dest: String,
    pub every_min: u32,
    /// Nächste Aussendung (Unix-ms).
    pub next_ms: i64,
}

/// Laufende Wiederholung in der Engine.
pub(super) struct BeaconRun {
    spec: BeaconSpec,
    from: String,
    every_min: u32,
    /// Nächste Aussendung in Engine-Zeit (ms).
    due: u64,
}

impl Engine {
    /// `Command::Beacon`: sendet sofort; mit `every_min` danach im Abstand.
    /// Eine laufende Wiederholung wird dabei ersetzt, „Einmal senden“ lässt
    /// sie bestehen.
    pub fn beacon(
        &mut self,
        spec: BeaconSpec,
        every_min: Option<u32>,
    ) -> Result<CommandReply, String> {
        if every_min.is_some_and(|m| !(BEACON_INTERVAL_MIN..=BEACON_INTERVAL_MAX).contains(&m)) {
            return Err(format!(
                "Abstand der Bake ungültig ({BEACON_INTERVAL_MIN} bis {BEACON_INTERVAL_MAX} Minuten)"
            ));
        }
        let from = self.beacon_send(&spec)?;
        if let Some(every_min) = every_min {
            self.beacon = Some(BeaconRun {
                spec,
                from,
                every_min,
                due: self.now_ms() + u64::from(every_min) * 60_000,
            });
            self.beacon_emit(None);
        }
        Ok(CommandReply::None)
    }

    /// `Command::BeaconStop`: beendet die Wiederholung.
    pub fn beacon_stop(&mut self) {
        if self.beacon.take().is_some() {
            self.beacon_emit(None);
        }
    }

    pub(super) fn beacon_deadline(&self) -> Option<u64> {
        self.beacon.as_ref().map(|b| b.due)
    }

    /// Fällige Wiederholung. Geht sie nicht hinaus (Port nicht bereit), wird
    /// nichts nachgeholt: Die nächste folgt im Abstand.
    pub(super) fn beacon_tick(&mut self, now: u64) {
        let Some(b) = self.beacon.as_mut().filter(|b| b.due <= now) else {
            return;
        };
        b.due = now + u64::from(b.every_min) * 60_000;
        let spec = b.spec.clone();
        let error = self.beacon_send(&spec).err();
        self.beacon_emit(error);
    }

    fn beacon_emit(&self, error: Option<String>) {
        let now = self.now_ms();
        let status = self.beacon.as_ref().map(|b| BeaconStatus {
            port: b.spec.port,
            from: b.from.clone(),
            dest: b.spec.dest.trim().to_ascii_uppercase(),
            every_min: b.every_min,
            next_ms: chrono::Utc::now().timestamp_millis()
                + i64::try_from(b.due.saturating_sub(now)).unwrap_or(0),
        });
        self.emit(Event::Beacon { status, error });
    }

    /// Prüft und sendet eine Bake; liefert das Absender-Rufzeichen.
    fn beacon_send(&mut self, spec: &BeaconSpec) -> Result<String, String> {
        if self.restoring {
            return Err(MSG_RESTORING.into());
        }
        let cfg = self.port_ready(spec.port)?;
        if self.is_modem_port(spec.port) {
            return Err(format!(
                "Port {} ist ein Modemport: keine Bake möglich",
                cfg.name
            ));
        }
        let (entry, prof) = self
            .settings
            .profile(spec.profile)
            .ok_or_else(|| format!("Unterkonfiguration {} nicht vorhanden", spec.profile))?;
        let call = Callsign {
            ssid: spec.ssid,
            ..parse_call(entry.call.trim())?
        };
        let from = call.to_string();
        if !prof.has_port(spec.port) || !prof.ssids.contains(&spec.ssid) {
            return Err(format!("Port {} ist {from} nicht zugeordnet", cfg.name));
        }
        if spec.dest.trim().is_empty() {
            return Err("Ziel der Bake fehlt".into());
        }
        let dest = parse_call(&spec.dest)?;
        if spec.via.len() > MAX_DIGIS {
            return Err(format!("Höchstens {MAX_DIGIS} Digipeater möglich"));
        }
        let digis = spec
            .via
            .iter()
            .map(|v| {
                parse_call(v).map(|call| Digi {
                    call,
                    repeated: false,
                })
            })
            .collect::<Result<Vec<_>, _>>()?;
        let now = chrono::Local::now().naive_local();
        let values = station_values(&self.settings, Some(entry), &from, now);
        let rendered = template::render(&spec.text, &values).text;
        let info = text::encode_tx(rendered.trim_end_matches(['\r', '\n']), cfg.tx_charset);
        if info.iter().all(u8::is_ascii_whitespace) {
            return Err("Text der Bake fehlt".into());
        }
        if info.len() > BEACON_MAX_BYTES {
            return Err(format!(
                "Text der Bake zu lang ({} Byte, höchstens {BEACON_MAX_BYTES})",
                info.len()
            ));
        }
        let frame = Frame {
            addr: Address {
                dest,
                src: call,
                digis,
                command: true,
            },
            control: Control::UI { pf: false },
            pid: Some(0xF0),
            info,
        };
        self.transmit(spec.port, &frame);
        Ok(from)
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use hamterm_ax25::LinkParams;
    use tokio::sync::{broadcast, mpsc};

    use super::super::state::Port;
    use super::*;
    use crate::settings::{PortKind, PortSettings, Settings};

    const P1: PortId = PortId(1);

    /// Engine für OE2WAO-1 mit einem Port ohne Socket; Frames landen in `wire`.
    fn engine() -> (Engine, broadcast::Receiver<Event>, mpsc::Receiver<Vec<u8>>) {
        let mut s = Settings::default();
        s.set_single_call_on("OE2WAO", 1, P1);
        s.calls[0].qth = "Salzburg".into();
        let (tx, events) = broadcast::channel(1024);
        let mut e = Engine::new(s, tx, None, None);
        let (wtx, wire) = mpsc::channel(1024);
        e.ports.insert(
            P1,
            Port {
                cfg: PortSettings {
                    id: P1,
                    name: "Funk".into(),
                    enabled: true,
                    kind: PortKind::Axudp {
                        remote_host: "127.0.0.1".into(),
                        remote_port: 1,
                        local_port: 1,
                        keepalive: true,
                    },
                    link: LinkParams::default(),
                    tx_charset: Default::default(),
                },
                tx: crate::engine::state::PortTx::Frames(wtx),
                live: None,
                generation: 1,
                forwarder: tokio::spawn(async {}),
                up: true,
                failed: false,
                last_error: None,
                reconnecting: None,
            },
        );
        (e, events, wire)
    }

    fn spec(e: &Engine, text: &str) -> BeaconSpec {
        BeaconSpec {
            port: P1,
            profile: e.settings.calls[0].profiles[0].id,
            ssid: 1,
            dest: "beacon".into(),
            via: vec!["OE2XZR".into()],
            text: text.into(),
        }
    }

    fn frames(wire: &mut mpsc::Receiver<Vec<u8>>) -> Vec<Frame> {
        std::iter::from_fn(|| wire.try_recv().ok())
            .map(|r| Frame::decode(&r).unwrap())
            .collect()
    }

    fn beacons(rx: &mut broadcast::Receiver<Event>) -> Vec<(Option<BeaconStatus>, Option<String>)> {
        std::iter::from_fn(|| rx.try_recv().ok())
            .filter_map(|e| match e {
                Event::Beacon { status, error } => Some((status, error)),
                _ => None,
            })
            .collect()
    }

    #[tokio::test(start_paused = true)]
    async fn sends_one_ui_frame_with_placeholders() {
        let (mut e, mut rx, mut wire) = engine();
        let s = spec(&e, "hamterm %mycall% %myqth%\n");
        assert_eq!(e.beacon(s, None), Ok(CommandReply::None));
        let f = frames(&mut wire);
        assert_eq!(f.len(), 1);
        assert_eq!(f[0].control, Control::UI { pf: false });
        assert_eq!(f[0].pid, Some(0xF0));
        assert!(f[0].addr.command);
        assert_eq!(f[0].addr.src.to_string(), "OE2WAO-1");
        assert_eq!(f[0].addr.dest.to_string(), "BEACON");
        assert_eq!(f[0].addr.digis[0].call.to_string(), "OE2XZR");
        assert!(!f[0].addr.digis[0].repeated);
        assert_eq!(f[0].info, b"hamterm OE2WAO-1 Salzburg");
        // Einmal: keine Wiederholung, keine Anzeige.
        assert_eq!(e.next_deadline(), None);
        assert!(beacons(&mut rx).is_empty());
    }

    #[tokio::test(start_paused = true)]
    async fn repeats_until_stopped() {
        let (mut e, mut rx, mut wire) = engine();
        let s = spec(&e, "Test");
        e.beacon(s.clone(), Some(10)).unwrap();
        assert_eq!(frames(&mut wire).len(), 1, "sofort");
        let st = beacons(&mut rx).pop().unwrap().0.unwrap();
        assert_eq!((st.from.as_str(), st.dest.as_str()), ("OE2WAO-1", "BEACON"));
        assert_eq!(st.every_min, 10);

        tokio::time::advance(Duration::from_secs(599)).await;
        e.tick();
        assert!(frames(&mut wire).is_empty(), "noch nicht fällig");
        tokio::time::advance(Duration::from_secs(1)).await;
        e.tick();
        assert_eq!(frames(&mut wire).len(), 1);

        // „Einmal senden“ zwischendurch lässt die Wiederholung bestehen.
        e.beacon(s, None).unwrap();
        assert_eq!(frames(&mut wire).len(), 1);
        assert!(e.next_deadline().is_some());

        beacons(&mut rx);
        e.beacon_stop();
        assert_eq!(beacons(&mut rx), vec![(None, None)]);
        assert_eq!(e.next_deadline(), None);
        tokio::time::advance(Duration::from_secs(3600)).await;
        e.tick();
        assert!(frames(&mut wire).is_empty());
    }

    #[tokio::test(start_paused = true)]
    async fn failed_port_skips_and_continues() {
        let (mut e, mut rx, mut wire) = engine();
        let s = spec(&e, "Test");
        e.beacon(s, Some(10)).unwrap();
        frames(&mut wire);
        beacons(&mut rx);
        e.ports.get_mut(&P1).unwrap().up = false;
        tokio::time::advance(Duration::from_secs(600)).await;
        e.tick();
        assert!(frames(&mut wire).is_empty());
        let (st, err) = beacons(&mut rx).pop().unwrap();
        assert!(st.is_some() && err.unwrap().contains("nicht bereit"));
        e.ports.get_mut(&P1).unwrap().up = true;
        tokio::time::advance(Duration::from_secs(600)).await;
        e.tick();
        assert_eq!(frames(&mut wire).len(), 1, "nichts nachgeholt");
    }

    #[tokio::test(start_paused = true)]
    async fn rejects_invalid_input() {
        let (mut e, _rx, mut wire) = engine();
        e.settings.calls[0].profiles[0].ssids = vec![1];
        let ok = spec(&e, "Test");
        let with = |f: &dyn Fn(&mut BeaconSpec)| {
            let mut s = ok.clone();
            f(&mut s);
            s
        };
        for (s, every, want) in [
            (
                with(&|s| s.text = " \n".into()),
                None,
                "Text der Bake fehlt",
            ),
            (
                with(&|s| s.text = "x".repeat(257)),
                None,
                "zu lang (257 Byte",
            ),
            (with(&|s| s.dest = " ".into()), None, "Ziel der Bake fehlt"),
            (with(&|s| s.dest = "ZU-LANG-1".into()), None, "ungültig"),
            (
                with(&|s| s.via = vec!["OE2XZR".into(); 9]),
                None,
                "Digipeater",
            ),
            (with(&|s| s.ssid = 5), None, "nicht zugeordnet"),
            (with(&|s| s.port = PortId(9)), None, "nicht vorhanden"),
            (ok.clone(), Some(9), "Abstand der Bake ungültig"),
        ] {
            let err = e.beacon(s, every).unwrap_err();
            assert!(err.contains(want), "{err} / {want}");
        }
        assert!(frames(&mut wire).is_empty());
        assert_eq!(e.next_deadline(), None);
        let s = with(&|s| s.text = "x".repeat(256));
        assert!(e.beacon(s, None).is_ok());
    }
}
