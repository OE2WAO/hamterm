//! POP3-Client (OpenBCM: kein CAPA, UIDL mit `$`, DELE wirkt sofort).

use super::conn::{Conn, Timeouts};
use super::{Endpoint, MailError};

pub struct Pop3 {
    conn: Conn,
}

fn is_locked(line: &str) -> bool {
    line.to_ascii_lowercase().contains("locked")
}

impl Pop3 {
    pub fn connect(ep: &Endpoint) -> Result<Pop3, MailError> {
        Pop3::connect_with(ep, Timeouts::default())
    }

    pub fn connect_with(ep: &Endpoint, t: Timeouts) -> Result<Pop3, MailError> {
        let mut conn = Conn::connect(ep, t)?;
        let greeting = conn.read_text_line()?;
        if !greeting.starts_with("+OK") {
            if is_locked(&greeting) {
                return Err(MailError::Locked);
            }
            return Err(MailError::Protocol(greeting));
        }
        Ok(Pop3 { conn })
    }

    /// Befehl senden, Statuszeile lesen; `-ERR` wird zu `Protocol`.
    fn command(&mut self, line: &str) -> Result<String, MailError> {
        self.conn.send_line(line)?;
        let r = self.conn.read_text_line()?;
        if r.starts_with("+OK") {
            Ok(r)
        } else if is_locked(&r) {
            Err(MailError::Locked)
        } else {
            Err(MailError::Protocol(r))
        }
    }

    pub fn login(&mut self, user: &str, pass: &str) -> Result<(), MailError> {
        match self.command(&format!("USER {user}")) {
            Ok(_) => {}
            Err(MailError::Protocol(l)) => return Err(MailError::Auth(l)),
            Err(e) => return Err(e),
        }
        match self.command(&format!("PASS {pass}")) {
            Ok(_) => Ok(()),
            Err(MailError::Protocol(l)) => Err(MailError::Auth(l)),
            Err(e) => Err(e),
        }
    }

    pub fn uidl(&mut self) -> Result<Vec<(u32, String)>, MailError> {
        self.command("UIDL")?;
        let block = self.conn.read_dot_block()?;
        let mut out = Vec::new();
        for line in String::from_utf8_lossy(&block).lines() {
            let mut it = line.split_whitespace();
            let (Some(n), Some(id)) = (it.next(), it.next()) else {
                continue;
            };
            let Ok(n) = n.parse::<u32>() else { continue };
            out.push((n, id.strip_prefix('$').unwrap_or(id).to_string()));
        }
        Ok(out)
    }

    pub fn retr(&mut self, n: u32) -> Result<Vec<u8>, MailError> {
        self.command(&format!("RETR {n}"))?;
        self.conn.read_dot_block()
    }

    pub fn dele(&mut self, n: u32) -> Result<(), MailError> {
        self.command(&format!("DELE {n}")).map(|_| ())
    }

    pub fn quit(mut self) -> Result<(), MailError> {
        self.conn.send_line("QUIT")?;
        let _ = self.conn.read_line();
        Ok(())
    }
}
