//! Eigene Bulletins: aus Art, Kennung und Text die Zeilen zusammenstellen, wie
//! sie hinausgehen (Adresse `BLN…`, Umschrift, höchstens 67 Zeichen).

use serde::{Deserialize, Serialize};

use crate::encode::{ascii, MAX_MESSAGE_LEN};

/// Kennzeichen einer Übung; steht vor jeder Zeile, weil jede einzeln ankommt.
const EXERCISE: &str = "UEBUNG: ";
/// Längster Gruppenname (`BLN` + Ziffer + Gruppe = 9 Zeichen).
const GROUP_MAX: usize = 5;

/// Art eines Bulletins.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BulletinKind {
    /// `BLN0`–`BLN9`
    General,
    /// `BLNA`–`BLNZ`
    Announce,
    /// `BLN0GRUPP`–`BLN9GRUPP`
    Group,
}

/// Inhalt eines eigenen Bulletins, wie der Nutzer ihn eingibt.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BulletinText {
    pub kind: BulletinKind,
    /// Name der Gruppe; nur bei `Group`.
    #[serde(default)]
    pub group: String,
    /// Kennung der ersten Zeile; weitere zählen hoch.
    pub first: char,
    pub text: String,
    #[serde(default)]
    pub exercise: bool,
}

/// Eine Zeile, wie sie gesendet wird.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BulletinLine {
    pub addr: String,
    pub text: String,
}

/// Warum sich der Inhalt so nicht senden lässt.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BulletinProblem {
    Empty,
    Group,
    Id,
    /// Mehr Zeilen, als ab der ersten Kennung frei sind.
    TooLong,
}

/// Text in Zeilen zu höchstens `max` Zeichen teilen, möglichst an Wortgrenzen.
fn split(line: &str, max: usize) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    for word in line.split_whitespace() {
        let mut word = word;
        if !cur.is_empty() && cur.len() + 1 + word.len() > max {
            out.push(std::mem::take(&mut cur));
        }
        // Reines ASCII: Bytes und Zeichen sind gleich.
        while word.len() > max {
            let (a, b) = word.split_at(max);
            out.push(a.to_string());
            word = b;
        }
        if !cur.is_empty() {
            cur.push(' ');
        }
        cur.push_str(word);
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

/// Zeilen zusammenstellen. Ein Zeilenumbruch beginnt ein neues Bulletin.
pub fn compose(b: &BulletinText) -> Result<Vec<BulletinLine>, BulletinProblem> {
    let group = b.group.trim().to_ascii_uppercase();
    let group_ok = (1..=GROUP_MAX).contains(&group.len())
        && group
            .bytes()
            .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == b'-');
    let (last, suffix) = match b.kind {
        BulletinKind::General => ('9', ""),
        BulletinKind::Announce => ('Z', ""),
        BulletinKind::Group if group_ok => ('9', group.as_str()),
        BulletinKind::Group => return Err(BulletinProblem::Group),
    };
    let id_ok = match b.kind {
        BulletinKind::Announce => b.first.is_ascii_uppercase(),
        _ => b.first.is_ascii_digit(),
    };
    if !id_ok {
        return Err(BulletinProblem::Id);
    }
    let prefix = if b.exercise { EXERCISE } else { "" };
    let texts: Vec<String> = b
        .text
        .lines()
        .flat_map(|l| {
            let clean = ascii(&l.replace('\t', " ")).replace(['|', '~', '{'], " ");
            split(&clean, MAX_MESSAGE_LEN - prefix.len())
        })
        .collect();
    if texts.is_empty() {
        return Err(BulletinProblem::Empty);
    }
    let mut ids = b.first..=last;
    texts
        .into_iter()
        .map(|t| {
            let id = ids.next().ok_or(BulletinProblem::TooLong)?;
            Ok(BulletinLine {
                addr: format!("BLN{id}{suffix}"),
                text: format!("{prefix}{t}"),
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::message::{parse_message, MessageKind};

    fn b(kind: BulletinKind, first: char, text: &str) -> BulletinText {
        BulletinText {
            kind,
            group: "fra".into(),
            first,
            text: text.into(),
            exercise: false,
        }
    }

    fn short(b: &BulletinText) -> Vec<(String, String)> {
        let v = compose(b).unwrap();
        v.into_iter().map(|l| (l.addr, l.text)).collect()
    }

    #[test]
    fn addresses_by_kind() {
        let addr = |k, c| compose(&b(k, c, "x")).unwrap()[0].addr.clone();
        assert_eq!(addr(BulletinKind::General, '3'), "BLN3");
        assert_eq!(addr(BulletinKind::Announce, 'C'), "BLNC");
        assert_eq!(addr(BulletinKind::Group, '0'), "BLN0FRA");
    }

    #[test]
    fn line_breaks_and_long_lines_count_up() {
        let long = "Notfunkübung heute ab 19 Uhr auf 145,500 MHz, Anmeldung über das Relais OE0XBB";
        let got = short(&b(
            BulletinKind::General,
            '4',
            &format!("{long}\r\n\r\n Ende|\t~ "),
        ));
        assert_eq!(
            got,
            [
                (
                    "BLN4".into(),
                    "Notfunkuebung heute ab 19 Uhr auf 145,500 MHz, Anmeldung ueber das".into()
                ),
                ("BLN5".into(), "Relais OE0XBB".into()),
                ("BLN6".into(), "Ende".into()),
            ]
        );
    }

    #[test]
    fn exercise_marks_every_line_within_the_limit() {
        let mut x = b(BulletinKind::Group, '0', &"wort ".repeat(30));
        x.exercise = true;
        let got = short(&x);
        assert!(got.len() > 1);
        for (addr, text) in &got {
            assert!(text.starts_with("UEBUNG: ") && text.len() <= 67, "{text}");
            let raw = crate::encode::message(addr, text, None, None);
            match parse_message(raw.as_bytes()).unwrap().kind {
                MessageKind::Bulletin { text: t, .. } => assert_eq!(&t, text),
                other => panic!("unerwartet: {other:?}"),
            }
        }
    }

    #[test]
    fn a_word_longer_than_a_line_is_cut() {
        let got = short(&b(
            BulletinKind::General,
            '0',
            &format!("ab {}", "x".repeat(70)),
        ));
        let len: Vec<usize> = got.iter().map(|l| l.1.len()).collect();
        assert_eq!(len, [2, 67, 3]);
    }

    #[test]
    fn problems() {
        let p = |x: &BulletinText| compose(x).unwrap_err();
        assert_eq!(
            p(&b(BulletinKind::General, '0', " \n ")),
            BulletinProblem::Empty
        );
        assert_eq!(p(&b(BulletinKind::General, 'A', "x")), BulletinProblem::Id);
        assert_eq!(p(&b(BulletinKind::Announce, '1', "x")), BulletinProblem::Id);
        assert_eq!(
            p(&b(BulletinKind::General, '9', "x\ny")),
            BulletinProblem::TooLong
        );
        for g in ["", "ZULANG", "A B", "Ä"] {
            let mut x = b(BulletinKind::Group, '0', "x");
            x.group = g.into();
            assert_eq!(p(&x), BulletinProblem::Group, "{g}");
        }
    }
}
