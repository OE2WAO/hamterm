//! NNTP-Client (OpenBCM: Lesen ohne Anmeldung, kein `MODE READER`).

use super::conn::{Conn, Timeouts};
use super::parse::{decode_encoded_words, decode_text, parse_date};
use super::{Endpoint, MailError};
use crate::settings::MailCharset;

pub struct Nntp {
    conn: Conn,
}

/// Eine XOVER-Zeile. `msgid` ohne spitze Klammern (`BID@box`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Overview {
    pub num: i64,
    pub subject: String,
    pub from: String,
    pub date_ms: Option<i64>,
    pub msgid: String,
    pub bytes: i64,
    pub lines: i64,
}

impl Nntp {
    pub fn connect(ep: &Endpoint) -> Result<Nntp, MailError> {
        Nntp::connect_with(ep, Timeouts::default())
    }

    pub fn connect_with(ep: &Endpoint, t: Timeouts) -> Result<Nntp, MailError> {
        let mut conn = Conn::connect(ep, t)?;
        let g = conn.read_text_line()?;
        if !(g.starts_with("200") || g.starts_with("201")) {
            return Err(MailError::Protocol(g));
        }
        Ok(Nntp { conn })
    }

    /// Befehl senden; liefert Code und Zeile.
    fn command(&mut self, line: &str) -> Result<(u16, String), MailError> {
        self.conn.send_line(line)?;
        let r = self.conn.read_text_line()?;
        let code = r
            .get(..3)
            .and_then(|c| c.parse::<u16>().ok())
            .ok_or_else(|| MailError::Protocol(r.clone()))?;
        Ok((code, r))
    }

    fn expect(&mut self, line: &str, ok: u16) -> Result<String, MailError> {
        let (code, r) = self.command(line)?;
        if code == ok {
            Ok(r)
        } else {
            Err(MailError::Protocol(r))
        }
    }

    pub fn list(&mut self) -> Result<Vec<(String, i64)>, MailError> {
        self.expect("LIST", 215)?;
        let block = self.conn.read_dot_block()?;
        let mut out = Vec::new();
        for line in String::from_utf8_lossy(&block).lines() {
            let mut it = line.split_whitespace();
            let Some(name) = it.next() else { continue };
            let count = it.next().and_then(|c| c.parse().ok()).unwrap_or(0);
            out.push((name.to_string(), count));
        }
        Ok(out)
    }

    /// `(count, low, high)`.
    pub fn group(&mut self, name: &str) -> Result<(i64, i64, i64), MailError> {
        let r = self.expect(&format!("GROUP {name}"), 211)?;
        let nums: Vec<i64> = r
            .split_whitespace()
            .skip(1)
            .take(3)
            .map_while(|x| x.parse().ok())
            .collect();
        match nums.as_slice() {
            [c, l, h] => Ok((*c, *l, *h)),
            _ => Err(MailError::Protocol(r)),
        }
    }

    pub fn xover(
        &mut self,
        from: i64,
        to: i64,
        charset: MailCharset,
    ) -> Result<Vec<Overview>, MailError> {
        let (code, r) = self.command(&format!("XOVER {from}-{to}"))?;
        match code {
            224 => {}
            420 | 423 => return Ok(Vec::new()),
            _ => return Err(MailError::Protocol(r)),
        }
        let block = self.conn.read_dot_block()?;
        let mut out = Vec::new();
        for raw in block.split(|&b| b == b'\n') {
            if raw.is_empty() {
                continue;
            }
            let line = decode_text(raw, charset);
            let f: Vec<&str> = line.split('\t').collect();
            if f.len() < 5 {
                continue;
            }
            let Ok(num) = f[0].trim().parse::<i64>() else {
                continue;
            };
            let num_at = |i: usize| f.get(i).and_then(|x| x.trim().parse().ok()).unwrap_or(0);
            out.push(Overview {
                num,
                // wie beim POP3-Betreff: RFC 2047 auflösen
                subject: decode_encoded_words(f[1]),
                from: f[2].to_string(),
                date_ms: parse_date(f[3]),
                msgid: f[4]
                    .trim()
                    .trim_matches(|c| c == '<' || c == '>')
                    .to_string(),
                bytes: num_at(6),
                lines: num_at(7),
            });
        }
        Ok(out)
    }

    /// Artikel `n` der gewählten Rubrik (Köpfe, Leerzeile, Text); die
    /// abschließende Leerzeile der Box wird entfernt.
    pub fn article(&mut self, n: i64) -> Result<Vec<u8>, MailError> {
        self.expect(&format!("ARTICLE {n}"), 220)?;
        let mut data = self.conn.read_dot_block()?;
        if data.ends_with(b"\n\n") {
            data.pop();
        }
        Ok(data)
    }

    pub fn quit(mut self) -> Result<(), MailError> {
        self.conn.send_line("QUIT")?;
        let _ = self.conn.read_line();
        Ok(())
    }
}
