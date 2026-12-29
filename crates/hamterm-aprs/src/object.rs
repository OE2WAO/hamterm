//! Eigene Objekte und Items: Eingabe prüfen und den Bericht zusammenstellen,
//! wie er hinausgeht (Name höchstens 9, Text höchstens 43 Zeichen, ASCII).

use serde::{Deserialize, Serialize};

use crate::encode::{ascii, position};
use crate::types::{Position, Symbol};

/// Kennzeichen einer Übung vor dem Text.
const EXERCISE: &str = "UEBUNG: ";
const NAME_MAX: usize = 9;
/// Kürzere Namen erkennen Empfänger bei Items nicht.
const ITEM_NAME_MIN: usize = 3;
const TEXT_MAX: usize = 43;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ObjectKind {
    /// Mit Uhrzeit, für Vorübergehendes.
    Object,
    /// Ohne Uhrzeit, für Dauerhaftes.
    Item,
}

/// Inhalt, wie der Nutzer ihn eingibt.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ObjectText {
    pub kind: ObjectKind,
    pub name: String,
    /// Tabelle (bzw. Überlagerung) und Zeichen, z. B. `/o`.
    pub symbol: String,
    pub pos: Option<Position>,
    #[serde(default)]
    pub text: String,
    #[serde(default)]
    pub exercise: bool,
}

/// Warum sich das Objekt so nicht senden lässt.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ObjectProblem {
    Name,
    /// Name eines Items mit weniger als 3 Zeichen.
    NameShort,
    Symbol,
    Position,
}

/// Geprüftes Objekt.
#[derive(Clone, Debug, PartialEq)]
pub struct ObjectOut {
    pub kind: ObjectKind,
    pub name: String,
    pub symbol: Symbol,
    pub pos: Position,
    pub text: String,
    /// Text war zu lang und ist gekürzt.
    pub cut: bool,
}

/// Name, wie er gesendet wird. `!`, `_` und `*` trennen im Paket Name und
/// Zustand und entfallen.
fn clean_name(name: &str) -> String {
    ascii(name)
        .to_ascii_uppercase()
        .replace(['!', '_', '*'], "")
        .trim()
        .to_string()
}

fn symbol_of(s: &str) -> Option<Symbol> {
    let mut c = s.chars();
    let (table, code) = (c.next()?, c.next()?);
    let table_ok = matches!(table, '/' | '\\' | '0'..='9' | 'A'..='Z');
    (c.next().is_none() && table_ok && ('!'..='~').contains(&code))
        .then_some(Symbol { table, code })
}

pub fn compose(o: &ObjectText) -> Result<ObjectOut, ObjectProblem> {
    let name = clean_name(&o.name);
    if name.is_empty() || name.len() > NAME_MAX {
        return Err(ObjectProblem::Name);
    }
    if o.kind == ObjectKind::Item && name.len() < ITEM_NAME_MIN {
        return Err(ObjectProblem::NameShort);
    }
    let symbol = symbol_of(&o.symbol).ok_or(ObjectProblem::Symbol)?;
    // 0/0 gilt überall als „keine Position“; NaN fällt durch die Vergleiche.
    let pos = o
        .pos
        .filter(|p| p.lat.abs() <= 90.0 && p.lon.abs() <= 180.0 && (p.lat != 0.0 || p.lon != 0.0))
        .ok_or(ObjectProblem::Position)?;
    let words: Vec<&str> = o.text.split_whitespace().collect();
    let prefix = if o.exercise { EXERCISE } else { "" };
    let full = ascii(&format!("{prefix}{}", words.join(" "))).replace(['|', '~'], "");
    let text: String = full.chars().take(TEXT_MAX).collect();
    Ok(ObjectOut {
        kind: o.kind,
        name,
        symbol,
        pos,
        cut: text.len() < full.len(),
        text: text.trim_end().to_string(),
    })
}

/// Infofeld; `alive = false` löscht das Objekt bei den Empfängern. `time`:
/// Tag, Stunde und Minute in UTC (`TTSSMM`), Items haben keine.
pub fn info(o: &ObjectOut, alive: bool, time: &str) -> String {
    let report = position(o.pos, o.symbol, &o.text);
    // Ohne das Kennzeichen `=` eines Positionsberichts.
    let report = &report[1..];
    match o.kind {
        ObjectKind::Object => {
            let state = if alive { '*' } else { '_' };
            format!(";{:<9}{state}{time}z{report}", o.name)
        }
        ObjectKind::Item => {
            let state = if alive { '!' } else { '_' };
            format!("){}{state}{report}", o.name)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parse::{parse, Body};

    fn text(kind: ObjectKind, name: &str) -> ObjectText {
        ObjectText {
            kind,
            name: name.into(),
            symbol: "\\?".into(),
            pos: Some(Position {
                lat: 47.8017,
                lon: 13.04483,
            }),
            text: "Treffpunkt für alle".into(),
            exercise: false,
        }
    }

    #[test]
    fn objects_and_items_survive_the_parser() {
        let o = compose(&text(ObjectKind::Object, "sammelpl")).unwrap();
        let s = info(&o, true, "291842");
        assert_eq!(
            s,
            ";SAMMELPL *291842z4748.10N\\01302.69E?Treffpunkt fuer alle"
        );
        match parse("OE0AAA", "APHMTM", &[], s.as_bytes()).body {
            Body::Object {
                name,
                alive,
                report,
                ..
            } => {
                assert!(alive);
                assert_eq!(name, "SAMMELPL");
                assert_eq!((report.symbol, report.comment), (o.symbol, o.text.clone()));
            }
            b => panic!("unerwartet: {b:?}"),
        }
        let i = compose(&text(ObjectKind::Item, "RELAIS")).unwrap();
        assert!(info(&i, true, "291842").starts_with(")RELAIS!4748.10N"));
        match parse("OE0AAA", "APHMTM", &[], info(&i, false, "").as_bytes()).body {
            Body::Item { name, alive, .. } => assert!(name == "RELAIS" && !alive),
            b => panic!("unerwartet: {b:?}"),
        }
    }

    #[test]
    fn rejects_what_receivers_could_not_read() {
        let bad = |f: fn(&mut ObjectText)| {
            let mut t = text(ObjectKind::Item, "ABC");
            f(&mut t);
            compose(&t).unwrap_err()
        };
        assert_eq!(bad(|t| t.name = " *_! ".into()), ObjectProblem::Name);
        assert_eq!(bad(|t| t.name = "ZEHNZEICHE".into()), ObjectProblem::Name);
        assert_eq!(bad(|t| t.name = "AB".into()), ObjectProblem::NameShort);
        assert_eq!(bad(|t| t.symbol = "x".into()), ObjectProblem::Symbol);
        assert_eq!(bad(|t| t.pos = None), ObjectProblem::Position);
        assert_eq!(
            bad(|t| t.pos = Some(Position { lat: 0.0, lon: 0.0 })),
            ObjectProblem::Position
        );
        assert_eq!(
            bad(|t| t.pos.as_mut().unwrap().lat = f64::NAN),
            ObjectProblem::Position
        );
    }

    #[test]
    fn text_is_marked_and_cut_to_43() {
        let mut t = text(ObjectKind::Object, "A");
        t.exercise = true;
        t.text = "x|y~\n z".into();
        assert_eq!(compose(&t).unwrap().text, "UEBUNG: xy z");
        t.text = "a".repeat(35);
        assert!(!compose(&t).unwrap().cut);
        t.text.push('b');
        let o = compose(&t).unwrap();
        assert!(o.cut && o.text.len() == 43);
    }
}
