//! Winlink über ein Packet-Gateway (RMS Packet, z. B. OE2XZR-11): Leitung
//! über die Engine ([`EngineLink::connect_raw`]) als [`ByteLink`] für
//! dieselbe B2F-Sitzung wie über Telnet.
//!
//! Ablauf am echten Gateway (Mitschnitt 13.12.2026): `SABM`/`UA`, dann
//! sendet das Gateway Leerzeile, SID, `;PQ:` und `CMS>` – wie der CMS nach
//! der Telnet-Anmeldung. hamterm sendet vorher nichts (reine Sitzung); die
//! Leerzeile überliest der B2F-Kern.

use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use hamterm_transport::{ExtModemType, PortId};

use super::link::{ByteLink, LinkError};
use crate::mail::radio::engine_link::EngineLink;
use crate::mail::radio::link::{BoxLink, RadioError};
use crate::mail::radio::route::RadioRoute;
use crate::own_calls::ProfileId;
use crate::{EngineHandle, SessionId};

/// Mindestdauer je Warten auf das Gateway.
const MIN_WAIT: Duration = Duration::from_secs(300);
/// Funk-Datenrate, wenn keine eingestellt ist.
const DEFAULT_BAUD: u32 = 1200;
/// Ein „voller Block“ auf der Funkstrecke: ein AX.25-Fenster aus 7 Frames
/// mit PACLEN 256 samt Kopf (16 Byte) und FCS (2 Byte) – so viel kann eine
/// Station am Stück senden, bevor die andere Seite wieder Daten sieht.
const BURST_BYTES: u64 = 7 * (256 + 16 + 2);
/// Puffer je Warten (Kanal belegt, Wiederholungen): fest 30 s.
const BUFFER: Duration = Duration::from_secs(30);
/// Wie oft `abort` mindestens geprüft wird.
const ABORT_SLICE: Duration = Duration::from_millis(500);

/// Höchstdauer je Warten auf das Gateway: `max(300 s, Zeit für einen
/// vollen Block bei `port_baud` × (hops + 1) + Puffer)`; `hops` = Digis
/// und Knoten auf dem Weg ([`route_hops`]), `port_baud` 0 = 1200 Bd.
pub fn gateway_wait(port_baud: u32, hops: usize) -> Duration {
    let baud = u64::from(if port_baud == 0 {
        DEFAULT_BAUD
    } else {
        port_baud
    });
    let block_ms = BURST_BYTES * 8 * 1000 / baud;
    let legs = hops as u64 + 1;
    let wait = Duration::from_millis(block_ms.saturating_mul(legs)) + BUFFER;
    wait.max(MIN_WAIT)
}

/// Höchstdauer je Warten auf die Gegenstelle über ein externes Modem.
/// ARDOP ist langsam (Rückfall auf die robustesten Betriebsarten).
pub fn modem_wait(kind: ExtModemType) -> Duration {
    Duration::from_secs(match kind {
        ExtModemType::Ardop => 600,
        ExtModemType::VaraHf | ExtModemType::VaraFm => 300,
    })
}

/// Digis und Knoten auf dem Weg (ohne das Gateway selbst).
pub fn route_hops(route: &RadioRoute) -> usize {
    let digis: usize = route.hops.iter().map(|h| h.digis.len()).sum();
    digis + route.hops.len() - 1
}

/// [`ByteLink`] über eine reine Engine-Sitzung zum Gateway: Senden und
/// Empfangen roh, ohne Zeichensatz- oder Zeilenwandlung. Prüft beim
/// Warten `abort` (dann [`LinkError::Io`] „Abgebrochen“).
///
/// `send` stellt die Daten nur in die Warteschlange der Engine; auf der
/// Funkstrecke dauert die Aussendung (1200 Bd: rund 100 Byte/s) oft länger
/// als eine Antwortfrist. Deshalb beginnt die Frist von `recv` erst, wenn
/// alles Gesendete von der Gegenstelle bestätigt ist (`Event::Delivered`);
/// bis dahin hält die AX.25-Verbindung selbst Wache (sie trennt nach
/// erfolglosen Wiederholungen).
pub struct PacketByteLink<'a> {
    link: EngineLink,
    id: SessionId,
    abort: &'a AtomicBool,
}

impl PacketByteLink<'_> {
    /// Sitzung der Engine (Tab der Oberfläche).
    pub fn session(&self) -> SessionId {
        self.id
    }

    /// (gesendete, empfangene) Bytes.
    pub fn bytes(&self) -> (u64, u64) {
        self.link.bytes()
    }
}

fn link_error(e: RadioError) -> LinkError {
    match e {
        RadioError::Disconnected(_) => LinkError::Closed,
        RadioError::Aborted => LinkError::Io("Abgebrochen".into()),
        e => LinkError::Io(e.to_string()),
    }
}

impl ByteLink for PacketByteLink<'_> {
    fn send(&mut self, data: &[u8]) -> Result<(), LinkError> {
        if self.abort.load(Ordering::Relaxed) {
            return Err(link_error(RadioError::Aborted));
        }
        self.link.send_raw(data).map_err(link_error)
    }

    fn recv(&mut self, wait: Duration) -> Result<Option<Vec<u8>>, LinkError> {
        let mut end = std::time::Instant::now() + wait;
        loop {
            if self.abort.load(Ordering::Relaxed) {
                return Err(link_error(RadioError::Aborted));
            }
            if self.link.tx_outstanding() {
                // Noch unterwegs: die Frist läuft erst ab der Bestätigung.
                end = std::time::Instant::now() + wait;
            }
            let left = end.saturating_duration_since(std::time::Instant::now());
            match self
                .link
                .recv_raw(left.min(ABORT_SLICE))
                .map_err(link_error)?
            {
                Some(d) => return Ok(Some(d)),
                None if left <= ABORT_SLICE => return Ok(None),
                None => {}
            }
        }
    }

    fn close(&mut self) {
        if self.abort.load(Ordering::Relaxed) {
            self.link.close_now();
        } else {
            BoxLink::close(&mut self.link);
        }
    }
}

/// Baut den Weg `route` zum Gateway auf (AX.25-Quelle: eigenes Rufzeichen
/// aus `profile`): direkt bis zum UA, über Knoten bis zu dessen
/// Erfolgsmeldung `*** connected to <Gateway>`. Danach wird nicht auf eine
/// Eingabeaufforderung gewartet; Banner und SID des Gateways liest die
/// B2F-Sitzung. Bis dahin sendet hamterm nichts in die Verbindung.
/// `on_session` erfährt die Sitzung, sobald die Engine sie angelegt hat.
/// Fehler beim Aufbau: [`RadioError::Gateway`] (bzw. `Aborted`/`Io`).
/// `local` gibt das eigene Rufzeichen fest vor (`None`: aus dem Pool).
pub fn connect_gateway<'a>(
    engine: &EngineHandle,
    port: PortId,
    profile: ProfileId,
    route: &RadioRoute,
    abort: &'a AtomicBool,
    on_session: &dyn Fn(SessionId),
    local: Option<&str>,
) -> Result<PacketByteLink<'a>, RadioError> {
    let (link, id) =
        EngineLink::connect_raw(engine, port, profile, route, abort, on_session, local)?;
    Ok(PacketByteLink { link, id, abort })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mail::radio::route::parse_route;

    #[test]
    fn wait_grows_with_slow_long_paths() {
        // 1200 Bd: Block ≈ 12,8 s; erst ab ~21 Schritten über 300 s.
        assert_eq!(gateway_wait(1200, 8), MIN_WAIT);
        let w = gateway_wait(1200, 30);
        assert!(w > MIN_WAIT, "{w:?}");
        assert_eq!(gateway_wait(0, 30), w);
        assert!(gateway_wait(9600, 30) < w);
    }

    #[test]
    fn modem_wait_per_type() {
        assert_eq!(modem_wait(ExtModemType::Ardop), Duration::from_secs(600));
        assert_eq!(modem_wait(ExtModemType::VaraHf), Duration::from_secs(300));
        assert_eq!(modem_wait(ExtModemType::VaraFm), Duration::from_secs(300));
    }

    #[test]
    fn hops_count_digis_and_nodes() {
        let r = parse_route("V DB0A V DB0B, OE0NOD, V OE0DIG", "OE2XZR-11").unwrap();
        assert_eq!(route_hops(&r), 4);
    }
}
