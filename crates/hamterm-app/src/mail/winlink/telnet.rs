//! Telnet-Zugang zum Winlink-Server (CMS): TCP-Leitung und Anmeldung.
//!
//! Ablauf nach wl2k-go `transport/telnet/dial.go` (`DialContext`,
//! github.com/la5nta/wl2k-go, Copyright (c) Martin Hebnes Pedersen LA5NTA,
//! MIT-Lizenz) und dem Gegenstück `transport/telnet/listen.go`: Der CMS
//! fragt mit „Callsign :“ nach dem Rufzeichen und mit „Password :“ nach
//! der Telnet-Passwortzeile; Zeilenende ist CR. Die Passwortzeile ist der
//! feste, öffentliche Wert `CMSTelnet` (wl2k-go `CMSPassword`), nicht das
//! Konto-Passwort – das wird erst in B2F mit `;PQ:`/`;PR:` geprüft und
//! verlässt den Rechner nie.

use std::io::{ErrorKind, Read, Write};
use std::net::{Shutdown, TcpStream, ToSocketAddrs};
use std::time::Duration;

use super::b2f::{B2fError, WAIT};
use super::link::{ByteLink, LinkError};

/// Vorgabe für den Telnet-Host des CMS. Quelle: Pat (github.com/la5nta/pat,
/// MIT-Lizenz), `cfg/config.go` `DefaultConfig`:
/// `"telnet": "telnet://{mycall}:CMSTelnet@cms.winlink.org:8772/wl2k"`.
/// (wl2k-go `CMSAddress` nennt noch das ältere `server.winlink.org:8772`.)
pub const CMS_HOST: &str = "cms.winlink.org";
/// Vorgabe für den Telnet-Port des CMS (Quelle wie [`CMS_HOST`]).
pub const CMS_PORT: u16 = 8772;
/// Telnet-Passwortzeile des CMS (wl2k-go `CMSPassword`); öffentlich, kein
/// Geheimnis.
pub const CMS_TELNET_PASSWORD: &str = "CMSTelnet";

/// Höchstzahl Zeilenenden bis zur Passwortabfrage. Leere Zeilen zählen mit
/// (sonst liefe endloses CR/LF ohne Ende); CR LF zählt doppelt, daher
/// reicht das für rund 50 Textzeilen.
const MAX_LOGIN_LINES: usize = 100;
/// Längste angenommene Zeile während der Anmeldung.
const MAX_LOGIN_LINE: usize = 512;

/// Telnet-Anmeldung am CMS: beantwortet „Callsign :“ mit `call` und
/// „Password :“ mit [`CMS_TELNET_PASSWORD`] (wl2k-go `DialContext`: Zeile
/// getrimmt, klein geschrieben, Anfang „callsign“ bzw. „password“). Danach
/// folgt auf derselben Leitung die B2F-Sitzung.
pub fn telnet_login(link: &mut dyn ByteLink, call: &str) -> Result<(), B2fError> {
    let call = call.trim().to_uppercase();
    let mut line: Vec<u8> = Vec::new();
    let mut lines = 0;
    loop {
        let data = link.recv(WAIT)?.ok_or(B2fError::Timeout)?;
        for b in data {
            if b != b'\r' && b != b'\n' {
                if line.len() >= MAX_LOGIN_LINE {
                    return Err(B2fError::Protocol(
                        "Zeile des Servers bei der Anmeldung zu lang".into(),
                    ));
                }
                line.push(b);
                continue;
            }
            let text = String::from_utf8_lossy(&line).trim().to_lowercase();
            line.clear();
            lines += 1;
            if lines > MAX_LOGIN_LINES {
                return Err(B2fError::Protocol(
                    "Keine Passwortabfrage bei der Telnet-Anmeldung".into(),
                ));
            }
            if text.is_empty() {
                continue;
            }
            if text.starts_with("callsign") {
                link.send(format!("{call}\r").as_bytes())?;
            } else if text.starts_with("password") {
                link.send(format!("{CMS_TELNET_PASSWORD}\r").as_bytes())?;
                return Ok(());
            }
        }
        // Eingabeaufforderung ohne Zeilenende (z. B. „Callsign :“ und dann
        // warten): wie eine fertige Zeile behandeln.
        let text = String::from_utf8_lossy(&line).trim().to_lowercase();
        if text.starts_with("callsign :") || text.starts_with("callsign:") {
            line.clear();
            link.send(format!("{call}\r").as_bytes())?;
        } else if text.starts_with("password :") || text.starts_with("password:") {
            link.send(format!("{CMS_TELNET_PASSWORD}\r").as_bytes())?;
            return Ok(());
        }
    }
}

/// Verbindet per TCP mit dem CMS und meldet `call` per Telnet an.
pub fn connect_cms(
    host: &str,
    port: u16,
    call: &str,
    timeout: Duration,
) -> Result<TcpByteLink, B2fError> {
    let mut link = TcpByteLink::connect(host, port, timeout)?;
    if let Err(e) = telnet_login(&mut link, call) {
        link.close();
        return Err(e);
    }
    Ok(link)
}

/// [`ByteLink`] über eine TCP-Verbindung.
pub struct TcpByteLink {
    stream: TcpStream,
    buf: Vec<u8>,
}

impl TcpByteLink {
    /// Verbindet mit `host:port` (alle aufgelösten Adressen der Reihe nach,
    /// je höchstens `timeout`).
    pub fn connect(host: &str, port: u16, timeout: Duration) -> Result<Self, LinkError> {
        let addrs = (host, port)
            .to_socket_addrs()
            .map_err(|e| LinkError::Io(format!("{host}:{port} nicht auflösbar: {e}")))?;
        let mut last = LinkError::Io(format!("{host}:{port} nicht auflösbar"));
        for a in addrs {
            match TcpStream::connect_timeout(&a, timeout) {
                Ok(stream) => {
                    let _ = stream.set_nodelay(true);
                    return Ok(TcpByteLink {
                        stream,
                        buf: vec![0; 16 * 1024],
                    });
                }
                Err(e) => last = LinkError::Io(format!("Verbindung zu {host}:{port}: {e}")),
            }
        }
        Err(last)
    }
}

fn map_io(e: std::io::Error) -> LinkError {
    match e.kind() {
        ErrorKind::ConnectionReset
        | ErrorKind::ConnectionAborted
        | ErrorKind::BrokenPipe
        | ErrorKind::UnexpectedEof
        | ErrorKind::NotConnected => LinkError::Closed,
        _ => LinkError::Io(e.to_string()),
    }
}

impl ByteLink for TcpByteLink {
    fn send(&mut self, data: &[u8]) -> Result<(), LinkError> {
        self.stream.write_all(data).map_err(map_io)?;
        self.stream.flush().map_err(map_io)
    }

    fn recv(&mut self, wait: Duration) -> Result<Option<Vec<u8>>, LinkError> {
        // Null hieße „ohne Zeitgrenze“.
        let wait = wait.max(Duration::from_millis(1));
        self.stream
            .set_read_timeout(Some(wait))
            .map_err(|e| LinkError::Io(e.to_string()))?;
        loop {
            match self.stream.read(&mut self.buf) {
                Ok(0) => return Err(LinkError::Closed),
                Ok(n) => return Ok(Some(self.buf[..n].to_vec())),
                Err(e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => {
                    return Ok(None)
                }
                Err(e) if e.kind() == ErrorKind::Interrupted => continue,
                Err(e) => return Err(map_io(e)),
            }
        }
    }

    fn close(&mut self) {
        let _ = self.stream.shutdown(Shutdown::Both);
    }
}

#[cfg(test)]
mod tests {
    use std::collections::VecDeque;
    use std::net::TcpListener;

    use super::*;

    struct ScriptLink {
        incoming: VecDeque<Vec<u8>>,
        sent: Vec<u8>,
    }

    impl ByteLink for ScriptLink {
        fn send(&mut self, data: &[u8]) -> Result<(), LinkError> {
            self.sent.extend_from_slice(data);
            Ok(())
        }
        fn recv(&mut self, _wait: Duration) -> Result<Option<Vec<u8>>, LinkError> {
            self.incoming.pop_front().map(Some).ok_or(LinkError::Closed)
        }
        fn close(&mut self) {}
    }

    #[test]
    fn telnet_login_answers_callsign_and_password() {
        // Aufforderungen wie wl2k-go `listen.go`: „Callsign :\r“, „Password :\r“.
        let mut link = ScriptLink {
            incoming: vec![
                b"Welcome\r\nCallsign :\r".to_vec(),
                b"Pass".to_vec(),
                b"word :\r".to_vec(),
            ]
            .into(),
            sent: Vec::new(),
        };
        telnet_login(&mut link, "n0call").unwrap();
        assert_eq!(link.sent, b"N0CALL\rCMSTelnet\r");
    }

    #[test]
    fn telnet_login_prompt_without_line_end() {
        let mut link = ScriptLink {
            incoming: vec![b"Callsign :".to_vec(), b"Password :".to_vec()].into(),
            sent: Vec::new(),
        };
        telnet_login(&mut link, "N0CALL").unwrap();
        assert_eq!(link.sent, b"N0CALL\rCMSTelnet\r");
    }

    #[test]
    fn telnet_login_endless_empty_lines_end() {
        // Endloses CR/LF ohne Aufforderung: Abbruch über die Zeilengrenze,
        // nicht erst, wenn die Leitung zugeht.
        let mut link = ScriptLink {
            incoming: std::iter::repeat_n(b"\r\n".to_vec(), 10_000).collect(),
            sent: Vec::new(),
        };
        assert!(matches!(
            telnet_login(&mut link, "N0CALL"),
            Err(B2fError::Protocol(_))
        ));
        assert!(link.sent.is_empty());
        assert!(!link.incoming.is_empty(), "nicht alles gelesen");
    }

    #[test]
    fn telnet_login_closed_is_link_error() {
        let mut link = ScriptLink {
            incoming: vec![b"Callsign :\r".to_vec()].into(),
            sent: Vec::new(),
        };
        assert_eq!(
            telnet_login(&mut link, "N0CALL"),
            Err(B2fError::Link(LinkError::Closed))
        );
    }

    #[test]
    fn tcp_link_timeout_and_close() {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = l.local_addr().unwrap().port();
        let mut link = TcpByteLink::connect("127.0.0.1", port, Duration::from_secs(5)).unwrap();
        let (mut srv, _) = l.accept().unwrap();
        assert_eq!(link.recv(Duration::from_millis(50)).unwrap(), None);
        link.send(b"abc").unwrap();
        let mut b = [0u8; 3];
        srv.read_exact(&mut b).unwrap();
        assert_eq!(&b, b"abc");
        srv.write_all(b"xyz").unwrap();
        assert_eq!(
            link.recv(Duration::from_secs(5)).unwrap().as_deref(),
            Some(&b"xyz"[..])
        );
        drop(srv);
        assert_eq!(link.recv(Duration::from_secs(5)), Err(LinkError::Closed));
    }
}
