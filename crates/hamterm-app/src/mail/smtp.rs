//! SMTP-Client für OpenBCM (POP-before-SMTP, keine Anmeldung).

use super::conn::{Conn, Timeouts};
use super::parse::encode_text;
use super::{Endpoint, MailError};
use crate::settings::MailCharset;

/// Liest eine (ggf. mehrzeilige) Antwort, liefert Code und letzte Zeile.
fn reply(conn: &mut Conn) -> Result<(u16, String), MailError> {
    loop {
        let line = conn.read_text_line()?;
        let code = line
            .get(..3)
            .and_then(|c| c.parse::<u16>().ok())
            .ok_or_else(|| MailError::Protocol(line.clone()))?;
        if line.as_bytes().get(3) == Some(&b'-') {
            continue;
        }
        return Ok((code, line));
    }
}

fn expect(conn: &mut Conn, ok: u16) -> Result<(), MailError> {
    let (code, line) = reply(conn)?;
    if code == ok {
        Ok(())
    } else {
        Err(MailError::Protocol(line))
    }
}

fn clean(s: &str) -> String {
    s.chars().filter(|c| !matches!(c, '\r' | '\n')).collect()
}

/// `body` hat der Aufrufer bereits mit `charset` kodiert (wie den Betreff hier).
pub fn send_mail(
    ep: &Endpoint,
    helo: &str,
    from: &str,
    to: &str,
    subject: &str,
    body: &[u8],
    charset: MailCharset,
) -> Result<(), MailError> {
    send_mail_with(
        ep,
        Timeouts::default(),
        helo,
        from,
        to,
        subject,
        body,
        charset,
        "",
    )
}

/// `extra_headers`: weitere Kopfzeilen (z. B. MIME bei Anhängen), Zeilen mit
/// `\n` getrennt; leer = keine.
#[allow(clippy::too_many_arguments)]
pub fn send_mail_with(
    ep: &Endpoint,
    t: Timeouts,
    helo: &str,
    from: &str,
    to: &str,
    subject: &str,
    body: &[u8],
    charset: MailCharset,
    extra_headers: &str,
) -> Result<(), MailError> {
    let (from, to) = (clean(from), clean(to));
    let mut conn = Conn::connect(ep, t)?;
    expect(&mut conn, 220)?;
    conn.send_line(&format!("EHLO {}", clean(helo)))?;
    let (code, _) = reply(&mut conn)?;
    if code != 250 {
        conn.send_line(&format!("HELO {}", clean(helo)))?;
        expect(&mut conn, 250)?;
    }
    conn.send_line(&format!("MAIL FROM:<{from}>"))?;
    expect(&mut conn, 250)?;
    conn.send_line(&format!("RCPT TO:<{to}>"))?;
    expect(&mut conn, 250)?;
    conn.send_line("DATA")?;
    expect(&mut conn, 354)?;

    let mut data: Vec<u8> = Vec::new();
    data.extend_from_slice(b"Subject: ");
    data.extend_from_slice(&encode_text(&clean(subject), charset));
    data.extend_from_slice(b"\r\n");
    data.extend_from_slice(format!("From: <{from}>\r\nTo: <{to}>\r\n").as_bytes());
    data.extend_from_slice(
        format!(
            "Date: {}\r\n",
            chrono::Utc::now().format("%a, %d %b %Y %H:%M:%S +0000")
        )
        .as_bytes(),
    );
    for l in extra_headers.lines() {
        let l = l.trim_end_matches('\r');
        if !l.trim().is_empty() {
            data.extend_from_slice(l.as_bytes());
            data.extend_from_slice(b"\r\n");
        }
    }
    data.extend_from_slice(b"\r\n");
    let mut lines: Vec<&[u8]> = body.split(|&b| b == b'\n').collect();
    if lines.last().is_some_and(|l| l.is_empty()) {
        lines.pop();
    }
    for l in lines {
        let l = l.strip_suffix(b"\r").unwrap_or(l);
        if l.first() == Some(&b'.') {
            data.push(b'.');
        }
        data.extend_from_slice(l);
        data.extend_from_slice(b"\r\n");
    }
    data.extend_from_slice(b".\r\n");
    conn.write_all(&data)?;
    // Ab hier kann die Box die Mail schon angenommen haben: fehlt die
    // Bestätigung, ist die Zustellung unklar (kein automatisches Wiederholen).
    // Nur eine ausdrückliche Ablehnung (anderer Antwortcode) bleibt ein
    // normaler Fehler; auch eine unlesbare Antwort gilt als unklar.
    match reply(&mut conn) {
        Ok((250, _)) => {}
        Ok((_, line)) => return Err(MailError::Protocol(line)),
        Err(e) => return Err(MailError::Unconfirmed(e.to_string())),
    }
    let _ = conn.send_line("QUIT");
    Ok(())
}
