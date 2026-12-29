//! AXUDP: AX.25-Frame plus FCS (CRC-16/X.25, little-endian) in einem UDP-Datagramm.
//!
//! Format bestätigt gegen einen Mitschnitt von OE5DXL udphub 44.143.40.90:10094
//! am 2026-11-21 (FCS vorhanden, little-endian); siehe `tests/hub_capture.rs`.

use std::io::ErrorKind;
use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;
use tokio::net::UdpSocket;
use tokio::sync::{mpsc, watch};

use crate::kiss::TncParams;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct PortId(pub u32);

#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct AxudpConfig {
    pub id: PortId,
    pub name: String,
    pub remote_host: String,
    pub remote_port: u16,
    pub local_port: u16,
    /// Nach [`KEEPALIVE_INTERVAL`] ohne gesendetes Datagramm ein leeres senden,
    /// damit NAT und Firewalls den Rückweg offen halten. Fehlt in älteren
    /// Einstellungen: an.
    #[cfg_attr(feature = "serde", serde(default = "keepalive_default"))]
    pub keepalive: bool,
}

#[cfg(feature = "serde")]
fn keepalive_default() -> bool {
    true
}

/// Sendepause, nach der ein leeres Datagramm als Keep-Alive hinausgeht.
pub const KEEPALIVE_INTERVAL: Duration = Duration::from_secs(25);

#[derive(Debug, PartialEq, Eq)]
pub enum AxudpError {
    TooShort,
    BadFcs,
}

#[derive(Debug, PartialEq)]
pub enum PortError {
    LocalPortInUse(u16),
    /// Port unter 1024 ohne Administratorrechte (Unix).
    Privileged(u16),
    Resolve(String),
    Io(String),
    /// Serielles Gerät lässt sich nicht öffnen (nicht gefunden, belegt, keine
    /// Berechtigung); fertiger Text für die Anzeige. Nicht fatal: Der Port
    /// versucht selbsttätig erneut zu öffnen.
    Device(String),
    /// Soundkarte: Das Modem passt nicht zum Tongerät (z. B. Abtastrate zu
    /// niedrig für FSK); fertiger Text. Das Modem bleibt taub, bis der Kanal
    /// mit passenden Einstellungen neu startet: Status Fehler statt bereit.
    /// Externes Modem: dauerhafter Fehler (Einstellungen), der Port endet.
    Modem(String),
}

/// Obergrenze der in `PortEvent::Dropped` mitgelieferten Rohdaten.
pub const RAW_CAP: usize = 64;

#[derive(Debug, PartialEq)]
pub enum PortEvent {
    Up,
    Frame(Vec<u8>),
    /// `raw` enthält höchstens die ersten [`RAW_CAP`] Bytes des Datagramms.
    Dropped {
        reason: String,
        raw: Vec<u8>,
    },
    Error(PortError),
    /// Verbindung zum TNC getrennt; der Port versucht selbsttätig neu zu
    /// verbinden (nicht dauerhaft gescheitert). Nach erfolgreichem Aufbau folgt
    /// wieder `Up`.
    Down {
        reason: String,
    },
    /// Was das Gerät während der Einschaltfolge über sich gemeldet hat
    /// (bisher nur Profil TH-D74/D75). Kommt vor `Up` bzw. vor der Fehlermeldung,
    /// wenn der TNC sich nicht einschalten ließ.
    Device(crate::kiss_serial::DeviceReport),
    /// Soundkarte: Empfangspegel (Spitze seit letzter Meldung, dBFS, ≤ 0) und DCD; alle 200 ms.
    Audio {
        level_dbfs: f32,
        dcd: bool,
    },
    /// Soundkarte: PTT an/aus.
    Transmit(bool),
    /// Soundkarte: Rahmen wie `Frame`, dazu die Messwerte des Modems.
    FrameMeasured {
        raw: Vec<u8>,
        /// Signalqualität 0–100.
        quality: u8,
        /// Eingangspegel des Rahmens (Spitze, dBFS, ≤ 0).
        level_dbfs: f32,
        /// Gemessene TXDelay des Senders; nur beim ersten Rahmen eines Durchgangs.
        txdelay_ms: Option<u16>,
    },
    /// Soundkarte: so viele weitere Rahmen mit falscher Prüfsumme gehört.
    BadFrames(u32),
    /// Soundkarte: so viele weitere mit FX.25 gesendete Rahmen gehört, davon
    /// `rescued` nur dank der Fehlerkorrektur lesbar.
    Fx25 {
        frames: u32,
        rescued: u32,
    },
    /// Soundkarte: Dieser Frame (ohne FCS) geht jetzt hinaus – nach dem
    /// Zusammenfassen der Warteschlange, kurz vor PTT an. Der Monitor zeigt
    /// gesendete Frames dieses Ports erst damit.
    Sent(Vec<u8>),
    /// Externes Modem: Meldung des Modems.
    ExtModem(crate::extmodem::ExtModemEvent),
}

pub struct PortHandle {
    pub id: PortId,
    pub tx: mpsc::Sender<Vec<u8>>,
    pub rx: mpsc::Receiver<PortEvent>,
    /// Werte, die der Port im Betrieb übernimmt; `None`: hat keine (AXUDP).
    pub live: Option<watch::Sender<LiveParams>>,
}

/// Was ein Port ohne Neustart übernimmt, ab der nächsten Aussendung (bzw.
/// nach dem nächsten Öffnen, wenn er gerade nicht läuft).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct LiveParams {
    /// KISS: an den TNC zu sendende Parameter, `None`: die des Geräts gelten
    /// (Gesendetes nimmt das nicht zurück, dafür muss der Port neu starten).
    /// Soundkarte: am Grundport alle Werte, an einem weiteren Modem nur
    /// TXDelay und TXTail.
    pub tnc: Option<TncParams>,
    /// Sendepegel 0–100 (nur Soundkarte).
    pub tx_level: u8,
}

/// Frame + FCS als Datagramm-Nutzlast.
pub fn encode(frame: &[u8]) -> Vec<u8> {
    let mut v = frame.to_vec();
    hamterm_ax25::fcs::append(&mut v);
    v
}

/// Prüft die FCS und liefert das Frame ohne FCS (mindestens 1 Byte Nutzdaten).
pub fn decode(datagram: &[u8]) -> Result<Vec<u8>, AxudpError> {
    if datagram.len() < 3 {
        return Err(AxudpError::TooShort);
    }
    hamterm_ax25::fcs::strip_checked(datagram)
        .map(<[u8]>::to_vec)
        .ok_or(AxudpError::BadFcs)
}

/// Startet den Port-Task. Fehler kommen als `PortEvent::Error`, nie als Panik.
///
/// Der Socket wird auf `0.0.0.0:local_port` gebunden und per `connect` auf die
/// aufgelöste Gegenstelle festgelegt; das Betriebssystem verwirft Datagramme
/// anderer Absender. Das ist ein Filter, keine Authentifizierung: AXUDP/AX.25
/// kennt keine Authentifizierung, höhere Schichten dürfen dem Absender eines
/// Frames nicht vertrauen (Quelladressen sind fälschbar).
pub async fn spawn_axudp(cfg: AxudpConfig) -> PortHandle {
    spawn_with(cfg, KEEPALIVE_INTERVAL)
}

/// Wie [`spawn_axudp`], mit eigener Keep-Alive-Pause (Tests).
fn spawn_with(cfg: AxudpConfig, keepalive_every: Duration) -> PortHandle {
    let (tx, tx_rx) = mpsc::channel::<Vec<u8>>(64);
    let (ev_tx, rx) = mpsc::channel::<PortEvent>(64);
    let id = cfg.id;
    tokio::spawn(run(cfg, keepalive_every, tx_rx, ev_tx));
    PortHandle {
        id,
        tx,
        rx,
        live: None,
    }
}

/// Ordnet einen Fehler beim Binden des lokalen Ports zu.
///
/// `PermissionDenied` (Windows WSAEACCES 10013) heißt in der Praxis ebenfalls
/// „belegt oder gesperrt“: Ein anderes Programm hält den Port exklusiv
/// (`SO_EXCLUSIVEADDRUSE`), oder er liegt in einem vom System reservierten
/// Portbereich (`netsh int ipv4 show excludedportrange protocol=udp`).
///
/// Unter Unix heißt `PermissionDenied` bei Ports unter 1024: Dafür sind
/// Administratorrechte nötig (`PortError::Privileged`).
fn bind_error(port: u16, e: &std::io::Error) -> PortError {
    classify_bind(port, e.kind(), cfg!(unix)).unwrap_or_else(|| PortError::Io(e.to_string()))
}

/// Plattformunabhängige Zuordnung; `None` heißt „sonstiger Netzwerkfehler“.
fn classify_bind(port: u16, kind: ErrorKind, unix: bool) -> Option<PortError> {
    match kind {
        ErrorKind::PermissionDenied if unix && port < 1024 => Some(PortError::Privileged(port)),
        ErrorKind::AddrInUse | ErrorKind::PermissionDenied => Some(PortError::LocalPortInUse(port)),
        _ => None,
    }
}

/// ICMP-abgeleitete Fehler (Gegenstelle/Netz nicht erreichbar) sind nicht fatal.
fn is_icmp_transient(kind: ErrorKind) -> bool {
    matches!(
        kind,
        ErrorKind::ConnectionReset
            | ErrorKind::ConnectionRefused
            | ErrorKind::HostUnreachable
            | ErrorKind::NetworkUnreachable
    )
}

/// Ratenbegrenzte Meldung wiederholter ICMP-Fehler: der 1. und jeder 50.
/// aufeinanderfolgende Fehler (`consecutive` zählt ab 1) wird gemeldet.
pub(crate) fn should_report(consecutive: u32) -> bool {
    consecutive >= 1 && (consecutive - 1).is_multiple_of(50)
}

async fn run(
    cfg: AxudpConfig,
    keepalive_every: Duration,
    mut out: mpsc::Receiver<Vec<u8>>,
    ev: mpsc::Sender<PortEvent>,
) {
    // Erst auflösen, dann binden und sofort verbinden (nichts dazwischen),
    // damit der Socket nie unverbunden sichtbar ist.
    let remote = match tokio::net::lookup_host((cfg.remote_host.as_str(), cfg.remote_port)).await {
        Ok(addrs) => {
            let addrs: Vec<SocketAddr> = addrs.collect();
            // Der Socket ist IPv4; IPv4-Adresse bevorzugen.
            match addrs.iter().copied().find(SocketAddr::is_ipv4) {
                Some(a) => a,
                None => {
                    let _ = ev
                        .send(PortEvent::Error(PortError::Resolve(format!(
                            "keine IPv4-Adresse für {}",
                            cfg.remote_host
                        ))))
                        .await;
                    return;
                }
            }
        }
        Err(e) => {
            let _ = ev
                .send(PortEvent::Error(PortError::Resolve(format!(
                    "{}: {e}",
                    cfg.remote_host
                ))))
                .await;
            return;
        }
    };
    let socket = match UdpSocket::bind(("0.0.0.0", cfg.local_port)).await {
        Ok(s) => s,
        Err(e) => {
            let _ = ev
                .send(PortEvent::Error(bind_error(cfg.local_port, &e)))
                .await;
            return;
        }
    };
    if let Err(e) = socket.connect(remote).await {
        let _ = ev
            .send(PortEvent::Error(PortError::Io(e.to_string())))
            .await;
        return;
    }
    if ev.send(PortEvent::Up).await.is_err() {
        return;
    }
    // Senden und Empfangen laufen in getrennten Tasks: ein ungelesener
    // Ereignis-Puffer darf das Senden nie blockieren.
    let socket = Arc::new(socket);
    let mut sender = {
        let socket = Arc::clone(&socket);
        let ev = ev.clone();
        let keepalive = cfg.keepalive;
        tokio::spawn(async move {
            let mut failures: u32 = 0;
            let mut last_send = tokio::time::Instant::now();
            loop {
                // Keep-Alive: leeres Datagramm nach der Sendepause (nur wenn eingeschaltet).
                let idle = async {
                    if keepalive {
                        tokio::time::sleep_until(last_send + keepalive_every).await;
                    } else {
                        std::future::pending::<()>().await;
                    }
                };
                let payload = tokio::select! {
                    f = out.recv() => match f {
                        Some(frame) => encode(&frame),
                        None => break,
                    },
                    () = idle => Vec::new(),
                };
                last_send = tokio::time::Instant::now();
                match socket.send(&payload).await {
                    Ok(_) => failures = 0,
                    // ICMP-Port-unreachable: still ignorieren.
                    Err(e) if e.kind() == ErrorKind::ConnectionReset => {}
                    Err(e) => {
                        // Nicht fatal, aber Dauerverlust soll sichtbar sein.
                        failures = failures.saturating_add(1);
                        let report = !is_icmp_transient(e.kind()) || should_report(failures);
                        if report {
                            // verlustbehaftet: nie auf die UI warten
                            let _ = ev.try_send(PortEvent::Error(PortError::Io(e.to_string())));
                        }
                    }
                }
            }
        })
    };
    let mut buf = vec![0u8; 65535];
    let mut backoff = Duration::ZERO;
    let mut recv_failures: u32 = 0;
    loop {
        let event = tokio::select! {
            // tx wurde gedroppt: Port beenden.
            _ = &mut sender => return,
            r = socket.recv(&mut buf) => match r {
                // Leeres Datagramm: Keep-Alive der Gegenstelle, kein Frame.
                Ok(0) => continue,
                Ok(n) => {
                    recv_failures = 0;
                    match decode(&buf[..n]) {
                        Ok(frame) => {
                            backoff = Duration::ZERO;
                            PortEvent::Frame(frame)
                        }
                        Err(e) => PortEvent::Dropped {
                            reason: match e {
                                AxudpError::TooShort => "zu kurz".into(),
                                AxudpError::BadFcs => "Prüfsumme falsch".into(),
                            },
                            raw: buf[..n.min(RAW_CAP)].to_vec(),
                        },
                    }
                }
                // Windows meldet ICMP-Port-unreachable als Fehler beim Empfang;
                // nicht fatal, pro ICMP genau ein Fehler.
                Err(e) if e.kind() == ErrorKind::ConnectionReset => continue,
                Err(e) if is_icmp_transient(e.kind()) => {
                    recv_failures = recv_failures.saturating_add(1);
                    if should_report(recv_failures) {
                        let _ = ev.try_send(PortEvent::Error(PortError::Io(e.to_string())));
                    }
                    continue;
                }
                // Sonstige Fehler: melden und mit Backoff weitermachen, damit
                // ein von außen auslösbarer Fehler nicht in eine Busy-Loop führt.
                Err(e) => {
                    if let Err(mpsc::error::TrySendError::Closed(_)) =
                        ev.try_send(PortEvent::Error(PortError::Io(e.to_string())))
                    {
                        sender.abort();
                        return;
                    }
                    backoff = if backoff.is_zero() {
                        Duration::from_millis(100)
                    } else {
                        (backoff * 2).min(Duration::from_secs(2))
                    };
                    // Auch während des Backoffs bleibt das Beenden möglich.
                    tokio::select! {
                        _ = &mut sender => return,
                        _ = tokio::time::sleep(backoff) => {}
                    }
                    continue;
                }
            },
        };
        match event {
            // Nutzdaten dürfen nicht verloren gehen: hier wird gewartet
            // (blockiert nur den Empfang, nie das Senden).
            PortEvent::Frame(_) => {
                if ev.send(event).await.is_err() {
                    sender.abort();
                    return;
                }
            }
            // Diagnose-Ereignisse: bei vollem Puffer verwerfen.
            other => {
                if let Err(mpsc::error::TrySendError::Closed(_)) = ev.try_send(other) {
                    sender.abort();
                    return;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::time::timeout;

    fn cfg(local: u16, remote: u16) -> AxudpConfig {
        AxudpConfig {
            id: PortId(1),
            name: "test".into(),
            remote_host: "127.0.0.1".into(),
            remote_port: remote,
            local_port: local,
            keepalive: false,
        }
    }

    /// Gegenstelle als nackter Socket: sieht jedes Datagramm, auch leere.
    async fn peer(local: u16) -> UdpSocket {
        UdpSocket::bind(("127.0.0.1", local)).await.unwrap()
    }

    async fn recv_dg(s: &UdpSocket, within: Duration) -> Option<Vec<u8>> {
        let mut b = [0u8; 2048];
        match timeout(within, s.recv(&mut b)).await {
            Ok(Ok(n)) => Some(b[..n].to_vec()),
            _ => None,
        }
    }

    #[tokio::test]
    async fn keepalive_sends_empty_datagram_after_idle() {
        let p = peer(27021).await;
        let mut a = spawn_with(
            AxudpConfig {
                keepalive: true,
                ..cfg(27020, 27021)
            },
            Duration::from_millis(300),
        );
        assert_eq!(next(&mut a).await, PortEvent::Up);
        assert_eq!(recv_dg(&p, Duration::from_secs(2)).await, Some(vec![]));
        // Ein gesendeter Frame verschiebt das nächste Keep-Alive um die ganze Pause.
        a.tx.send(b"frame".to_vec()).await.unwrap();
        assert_eq!(
            recv_dg(&p, Duration::from_secs(2)).await,
            Some(encode(b"frame"))
        );
        let t = tokio::time::Instant::now();
        assert_eq!(recv_dg(&p, Duration::from_secs(2)).await, Some(vec![]));
        assert!(
            t.elapsed() >= Duration::from_millis(250),
            "{:?}",
            t.elapsed()
        );
    }

    #[tokio::test]
    async fn keepalive_off_sends_nothing() {
        let p = peer(27023).await;
        let mut a = spawn_with(cfg(27022, 27023), Duration::from_millis(100));
        assert_eq!(next(&mut a).await, PortEvent::Up);
        assert_eq!(recv_dg(&p, Duration::from_millis(600)).await, None);
    }

    #[tokio::test]
    async fn empty_datagram_is_ignored() {
        let mut a = spawn_axudp(cfg(27024, 27025)).await;
        assert_eq!(next(&mut a).await, PortEvent::Up);
        let p = peer(27025).await;
        p.connect(("127.0.0.1", 27024)).await.unwrap();
        p.send(&[]).await.unwrap();
        p.send(&encode(b"danach")).await.unwrap();
        // Kein `Dropped` für das leere Datagramm: als Nächstes kommt der Frame.
        assert_eq!(next(&mut a).await, PortEvent::Frame(b"danach".to_vec()));
    }

    async fn next(h: &mut PortHandle) -> PortEvent {
        timeout(Duration::from_secs(3), h.rx.recv())
            .await
            .expect("Timeout")
            .expect("Kanal geschlossen")
    }

    #[test]
    fn icmp_error_classification() {
        for k in [
            ErrorKind::ConnectionReset,
            ErrorKind::ConnectionRefused,
            ErrorKind::HostUnreachable,
            ErrorKind::NetworkUnreachable,
        ] {
            assert!(is_icmp_transient(k), "{k:?}");
        }
        for k in [
            ErrorKind::AddrInUse,
            ErrorKind::PermissionDenied,
            ErrorKind::Other,
        ] {
            assert!(!is_icmp_transient(k), "{k:?}");
        }
    }

    #[test]
    fn should_report_first_and_every_50th() {
        let reported: Vec<u32> = (0..=151).filter(|&n| should_report(n)).collect();
        assert_eq!(reported, vec![1, 51, 101, 151]);
    }

    #[test]
    fn encode_appends_fcs() {
        assert_eq!(encode(b"abc").len(), 5);
        assert_eq!(decode(&encode(b"abc")).unwrap(), b"abc");
    }

    #[test]
    fn decode_rejects() {
        assert_eq!(decode(&[1, 2]), Err(AxudpError::TooShort));
        let mut d = encode(b"abcdefghijklmnop");
        d[3] ^= 0xFF;
        assert_eq!(decode(&d), Err(AxudpError::BadFcs));
    }

    #[test]
    fn decode_real_hub_capture() {
        let hex = "9e8a64b0b4a4ea9e8a64ae829e69c2f02f710d500c";
        let dg: Vec<u8> = (0..hex.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap())
            .collect();
        let frame = decode(&dg).unwrap();
        assert_eq!(frame.len(), 19);
        assert_eq!(frame, dg[..19]);
    }

    #[tokio::test]
    async fn loopback_two_ports() {
        let mut a = spawn_axudp(cfg(27001, 27002)).await;
        let mut b = spawn_axudp(cfg(27002, 27001)).await;
        assert_eq!(next(&mut a).await, PortEvent::Up);
        assert_eq!(next(&mut b).await, PortEvent::Up);
        a.tx.send(b"hallo frame".to_vec()).await.unwrap();
        assert_eq!(
            next(&mut b).await,
            PortEvent::Frame(b"hallo frame".to_vec())
        );
    }

    #[tokio::test]
    async fn local_port_in_use_is_reported() {
        let _hold = std::net::UdpSocket::bind("0.0.0.0:27010").unwrap();
        let mut h = spawn_axudp(cfg(27010, 27011)).await;
        assert!(matches!(
            h.rx.recv().await,
            Some(PortEvent::Error(PortError::LocalPortInUse(27010)))
        ));
    }

    #[test]
    fn bind_errors_busy_or_blocked() {
        use std::io::Error;
        assert_eq!(
            bind_error(47101, &Error::from(ErrorKind::AddrInUse)),
            PortError::LocalPortInUse(47101)
        );
        assert_eq!(
            bind_error(47101, &Error::from(ErrorKind::PermissionDenied)),
            PortError::LocalPortInUse(47101)
        );
        assert!(matches!(
            bind_error(47101, &Error::from(ErrorKind::InvalidInput)),
            PortError::Io(_)
        ));
    }

    #[test]
    fn privileged_port_classified_on_unix_only() {
        assert_eq!(
            classify_bind(93, ErrorKind::PermissionDenied, true),
            Some(PortError::Privileged(93))
        );
        assert_eq!(
            classify_bind(1023, ErrorKind::PermissionDenied, true),
            Some(PortError::Privileged(1023))
        );
        assert_eq!(
            classify_bind(1024, ErrorKind::PermissionDenied, true),
            Some(PortError::LocalPortInUse(1024))
        );
        assert_eq!(
            classify_bind(10094, ErrorKind::PermissionDenied, true),
            Some(PortError::LocalPortInUse(10094))
        );
        // Unter Windows bleibt es bei „belegt oder gesperrt“.
        assert_eq!(
            classify_bind(93, ErrorKind::PermissionDenied, false),
            Some(PortError::LocalPortInUse(93))
        );
        assert_eq!(classify_bind(93, ErrorKind::InvalidInput, true), None);
    }

    /// WSAEACCES (10013), wie Windows es bei `SO_EXCLUSIVEADDRUSE` oder
    /// einem reservierten Portbereich meldet.
    #[cfg(windows)]
    #[test]
    fn wsaeacces_counts_as_busy() {
        let e = std::io::Error::from_raw_os_error(10013);
        assert_eq!(e.kind(), ErrorKind::PermissionDenied);
        assert_eq!(bind_error(47101, &e), PortError::LocalPortInUse(47101));
    }

    #[tokio::test]
    async fn resolve_failure_is_reported() {
        let mut c = cfg(47030, 47031);
        c.remote_host = "gibt-es-nicht.invalid".into();
        let mut h = spawn_axudp(c).await;
        assert!(matches!(
            h.rx.recv().await,
            Some(PortEvent::Error(PortError::Resolve(_)))
        ));
    }

    #[tokio::test]
    async fn garbage_datagram_is_dropped_not_fatal() {
        let mut h = spawn_axudp(cfg(47020, 47021)).await;
        assert_eq!(next(&mut h).await, PortEvent::Up);
        let peer = tokio::net::UdpSocket::bind("127.0.0.1:47021")
            .await
            .unwrap();
        peer.send_to(&[1, 2, 3], "127.0.0.1:47020").await.unwrap();
        match next(&mut h).await {
            PortEvent::Dropped { reason, raw } => {
                assert_eq!(reason, "Prüfsumme falsch");
                assert_eq!(raw, vec![1, 2, 3]);
            }
            e => panic!("unerwartet: {e:?}"),
        }
        peer.send_to(&[1], "127.0.0.1:47020").await.unwrap();
        assert!(
            matches!(next(&mut h).await, PortEvent::Dropped { reason, .. } if reason == "zu kurz")
        );
        peer.send_to(&encode(b"gut"), "127.0.0.1:47020")
            .await
            .unwrap();
        assert_eq!(next(&mut h).await, PortEvent::Frame(b"gut".to_vec()));
    }

    #[tokio::test]
    async fn foreign_sender_is_filtered() {
        let mut h = spawn_axudp(cfg(47040, 47041)).await;
        assert_eq!(next(&mut h).await, PortEvent::Up);
        let other = tokio::net::UdpSocket::bind("127.0.0.1:47042")
            .await
            .unwrap();
        other
            .send_to(&encode(b"x"), "127.0.0.1:47040")
            .await
            .unwrap();
        let peer = tokio::net::UdpSocket::bind("127.0.0.1:47041")
            .await
            .unwrap();
        peer.send_to(&encode(b"echt"), "127.0.0.1:47040")
            .await
            .unwrap();
        // Das fremde Datagramm erzeugt kein Ereignis; erstes Ereignis ist das echte Frame.
        assert_eq!(next(&mut h).await, PortEvent::Frame(b"echt".to_vec()));
    }

    #[tokio::test]
    async fn dropped_raw_is_capped() {
        let mut h = spawn_axudp(cfg(47060, 47061)).await;
        assert_eq!(next(&mut h).await, PortEvent::Up);
        let peer = tokio::net::UdpSocket::bind("127.0.0.1:47061")
            .await
            .unwrap();
        peer.send_to(&[7u8; 500], "127.0.0.1:47060").await.unwrap();
        match next(&mut h).await {
            PortEvent::Dropped { raw, .. } => assert_eq!(raw.len(), RAW_CAP),
            e => panic!("unerwartet: {e:?}"),
        }
    }

    #[tokio::test]
    async fn garbage_flood_does_not_block_sending() {
        let mut h = spawn_axudp(cfg(47050, 47051)).await;
        assert_eq!(next(&mut h).await, PortEvent::Up);
        let peer = tokio::net::UdpSocket::bind("127.0.0.1:47051")
            .await
            .unwrap();
        for _ in 0..200 {
            peer.send_to(&[1, 2, 3], "127.0.0.1:47050").await.unwrap();
        }
        tokio::time::sleep(Duration::from_millis(300)).await;
        for i in 0..5u8 {
            timeout(Duration::from_secs(2), h.tx.send(vec![i; 4]))
                .await
                .expect("tx blockiert")
                .unwrap();
        }
        let mut got = 0;
        let mut buf = [0u8; 100];
        while got < 5 {
            let (n, _) = timeout(Duration::from_secs(2), peer.recv_from(&mut buf))
                .await
                .expect("Peer empfängt nichts")
                .unwrap();
            assert_eq!(decode(&buf[..n]).unwrap(), vec![got; 4]);
            got += 1;
        }
        // Ereignisse sind verworfen/begrenzt, danach funktioniert Empfang weiter.
        while h.rx.try_recv().is_ok() {}
        peer.send_to(&encode(b"ok"), "127.0.0.1:47050")
            .await
            .unwrap();
        loop {
            if next(&mut h).await == PortEvent::Frame(b"ok".to_vec()) {
                break;
            }
        }
    }
}
