//! Zeilenorientierte TCP-Verbindung mit Zeitlimits (blockierend).

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::time::Duration;

use super::{Endpoint, MailError};

/// Zeitlimit für den Verbindungsaufbau.
pub const CONNECT_TIMEOUT: Duration = Duration::from_secs(15);
/// Zeitlimit für jedes Lesen.
pub const READ_TIMEOUT: Duration = Duration::from_secs(60);
/// Obergrenze für eine einzelne Zeile (Schutz vor endlosen Antworten).
const MAX_LINE: u64 = 4 * 1024 * 1024;
/// Obergrenze für einen Punkt-Block (eine Mail, Liste oder XOVER-Antwort).
const MAX_BLOCK: usize = 16 * 1024 * 1024;

#[derive(Clone, Copy, Debug)]
pub struct Timeouts {
    pub connect: Duration,
    pub read: Duration,
}

impl Default for Timeouts {
    fn default() -> Self {
        Timeouts {
            connect: CONNECT_TIMEOUT,
            read: READ_TIMEOUT,
        }
    }
}

pub struct Conn {
    reader: BufReader<TcpStream>,
    max_line: u64,
    max_block: usize,
}

impl Conn {
    pub fn connect(ep: &Endpoint, t: Timeouts) -> Result<Conn, MailError> {
        let addrs = (ep.host.as_str(), ep.port)
            .to_socket_addrs()
            .map_err(|e| MailError::Connect(format!("{}: {e}", ep.host)))?;
        let mut last: Option<std::io::Error> = None;
        for addr in addrs {
            match TcpStream::connect_timeout(&addr, t.connect) {
                Ok(s) => {
                    s.set_read_timeout(Some(t.read))?;
                    s.set_write_timeout(Some(t.read))?;
                    let _ = s.set_nodelay(true);
                    return Ok(Conn {
                        reader: BufReader::new(s),
                        max_line: MAX_LINE,
                        max_block: MAX_BLOCK,
                    });
                }
                Err(e) => last = Some(e),
            }
        }
        Err(MailError::Connect(match last {
            Some(e) => format!("{}:{}: {e}", ep.host, ep.port),
            None => format!("{}: keine Adresse", ep.host),
        }))
    }

    /// Liest eine Zeile ohne Zeilenende (`\n` oder `\r\n`).
    pub fn read_line(&mut self) -> Result<Vec<u8>, MailError> {
        let mut buf = Vec::new();
        let n = (&mut self.reader)
            .take(self.max_line)
            .read_until(b'\n', &mut buf)?;
        if n == 0 {
            return Err(MailError::Io("Verbindung von der Box beendet".into()));
        }
        if buf.last() != Some(&b'\n') && n as u64 >= self.max_line {
            return Err(MailError::Protocol("Zeile zu lang".into()));
        }
        while matches!(buf.last(), Some(b'\n') | Some(b'\r')) {
            buf.pop();
        }
        Ok(buf)
    }

    /// Wie `read_line`, aber als Text (verlustbehaftet).
    pub fn read_text_line(&mut self) -> Result<String, MailError> {
        Ok(String::from_utf8_lossy(&self.read_line()?).into_owned())
    }

    /// Sendet Rohbytes.
    pub fn write_all(&mut self, data: &[u8]) -> Result<(), MailError> {
        let s = self.reader.get_mut();
        s.write_all(data)?;
        s.flush()?;
        Ok(())
    }

    /// Sendet eine Zeile mit CRLF.
    pub fn send_line(&mut self, line: &str) -> Result<(), MailError> {
        // Schutz vor eingeschleusten Befehlen; der Text enthält das Argument nicht.
        if line.contains(['\r', '\n']) {
            return Err(MailError::Protocol("Ungültiges Zeichen im Befehl".into()));
        }
        let mut v = Vec::with_capacity(line.len() + 2);
        v.extend_from_slice(line.as_bytes());
        v.extend_from_slice(b"\r\n");
        self.write_all(&v)
    }

    /// Liest bis zur Zeile `.`; Punkt-Verdopplung wird entfernt. Jede Zeile
    /// endet im Ergebnis mit `\n`.
    pub fn read_dot_block(&mut self) -> Result<Vec<u8>, MailError> {
        let mut out = Vec::new();
        loop {
            let line = self.read_line()?;
            if line == b"." {
                return Ok(out);
            }
            let l = if line.starts_with(b"..") {
                &line[1..]
            } else {
                &line[..]
            };
            out.extend_from_slice(l);
            out.push(b'\n');
            if out.len() > self.max_block {
                return Err(MailError::Protocol("Antwort der Box zu groß".into()));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use std::net::TcpListener;

    fn pair(data: &'static [u8]) -> Conn {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let ep = Endpoint::new("127.0.0.1", l.local_addr().unwrap().port());
        std::thread::spawn(move || {
            let (mut s, _) = l.accept().unwrap();
            let _ = s.write_all(data);
            std::thread::sleep(Duration::from_millis(500));
        });
        Conn::connect(&ep, Timeouts::default()).unwrap()
    }

    #[test]
    fn zu_lange_zeile_ist_fehler() {
        let mut c = pair(
            b"0123456789ABCDEF
ok
",
        );
        c.max_line = 8;
        assert_eq!(
            c.read_line(),
            Err(MailError::Protocol("Zeile zu lang".into()))
        );
        // genau am Limit mit Zeilenende ist erlaubt
        let mut c = pair(
            b"1234567
",
        );
        c.max_line = 8;
        assert_eq!(c.read_line().unwrap(), b"1234567");
    }

    #[test]
    fn zu_grosser_block_ist_fehler() {
        let mut c = pair(
            b"aaaa
bbbb
cccc
.
",
        );
        c.max_block = 8;
        assert_eq!(
            c.read_dot_block(),
            Err(MailError::Protocol("Antwort der Box zu groß".into()))
        );
        let mut c = pair(
            b"aaaa
bbbb
.
",
        );
        c.max_block = 10;
        assert_eq!(
            c.read_dot_block().unwrap(),
            b"aaaa
bbbb
"
        );
    }
}
