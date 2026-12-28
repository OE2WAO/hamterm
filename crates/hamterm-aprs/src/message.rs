//! APRS-Nachrichten (`:ADRESSAT :Text{Nr`): Text, Ack, Rej und Bulletins.
//!
//! Nachbau des Verfahrens aus aprsmap/aprsdecode (dxlAPRS, Christian Rabler OE5DXL),
//! GPL-2.0-or-later.

use serde::{Deserialize, Serialize};

/// Eine APRS-Nachricht an einen Adressaten.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Message {
    pub addressee: String,
    pub kind: MessageKind,
}

/// Art der Nachricht.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind")]
pub enum MessageKind {
    Text {
        text: String,
        number: Option<String>,
        reply_ack: Option<String>,
    },
    /// `ackMM` bzw. im Reply-Ack-Format `ackMM}` / `ackMM}AA`
    Ack {
        number: String,
        reply_ack: Option<String>,
    },
    Rej {
        number: String,
    },
    /// Adressat `BLN…` (`id` = Rest dahinter: Ziffer, Buchstabe oder Ziffer
    /// mit Gruppe) oder US-Wetterwarnung `NWS-…` (`id` = ganzer Adressat)
    Bulletin {
        id: String,
        text: String,
    },
}

/// Nachricht aus dem Infofeld (inklusive führendem `:`) zerlegen.
pub fn parse_message(info: &[u8]) -> Option<Message> {
    if info.first() != Some(&b':') || info.get(10) != Some(&b':') {
        return None;
    }
    let addressee = String::from_utf8_lossy(info.get(1..10)?)
        .trim_end_matches(' ')
        .to_string();
    let body = String::from_utf8_lossy(info.get(11..)?).into_owned();
    let kind = if let Some((number, reply_ack)) = body.strip_prefix("ack").and_then(ack_parts) {
        MessageKind::Ack { number, reply_ack }
    } else if let Some((number, _)) = body.strip_prefix("rej").and_then(ack_parts) {
        MessageKind::Rej { number }
    } else if let Some(id) = bulletin_id(&addressee) {
        MessageKind::Bulletin {
            id: id.to_string(),
            // Eine Nummer am Ende ist nur ein Verweis, bestätigt wird nie.
            text: split_number(&body).0,
        }
    } else {
        let (text, number, reply_ack) = split_number(&body);
        MessageKind::Text {
            text,
            number,
            reply_ack,
        }
    };
    Some(Message { addressee, kind })
}

/// Kennung eines Bulletins aus dem Adressaten, sonst `None`.
fn bulletin_id(addressee: &str) -> Option<&str> {
    addressee
        .strip_prefix("BLN")
        .or_else(|| addressee.starts_with("NWS-").then_some(addressee))
}

/// Gültige Nachrichtennummer für Ack/Rej: 1 bis 5 alphanumerische ASCII-Zeichen.
fn is_msg_number(s: &str) -> bool {
    (1..=5).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_alphanumeric())
}

/// Rest nach `ack`/`rej`: `MM`, `MM}` oder `MM}AA` (Reply-Ack, APRS 1.1).
/// Leerzeichen und Zeilenende am Schluss werden ignoriert.
fn ack_parts(rest: &str) -> Option<(String, Option<String>)> {
    let rest = rest.trim_end_matches([' ', '\r', '\n']);
    let (nr, reply) = match rest.split_once('}') {
        Some((n, r)) => (n, Some(r).filter(|r| is_msg_number(r))),
        None => (rest, None),
    };
    is_msg_number(nr).then(|| (nr.to_string(), reply.map(str::to_string)))
}

/// Nummer nach dem letzten `{` abtrennen; `{MM}AA` liefert zusätzlich ein Reply-Ack.
fn split_number(body: &str) -> (String, Option<String>, Option<String>) {
    if let Some(p) = body.rfind('{') {
        let tail = &body[p + 1..];
        let (nr, reply) = match tail.split_once('}') {
            Some((n, r)) => (n, Some(r).filter(|r| !r.is_empty())),
            None => (tail, None),
        };
        if !nr.is_empty() && nr.chars().count() <= 5 {
            return (
                body[..p].to_string(),
                Some(nr.to_string()),
                reply.map(str::to_string),
            );
        }
    }
    (body.to_string(), None, None)
}
