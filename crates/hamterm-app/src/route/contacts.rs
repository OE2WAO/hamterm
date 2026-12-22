//! Knoten eines Pfads als Kontakte Typ Digi anlegen: Die Anmelde-Automatik
//! antwortet hinter Knoten nur, wenn jeder davor ein Digi ist.

use serde::{Deserialize, Serialize};

use super::Route;
use crate::store::stations::{Station, StationKind};
use crate::store::Store;

/// Knoten, der schon als Kontakt anderen Typs eingetragen ist (bleibt so).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct NodeKindNote {
    pub call: String,
    pub kind: StationKind,
}

impl NodeKindNote {
    /// Deutscher Hinweistext (Mail-Einstellungen).
    pub fn text(&self) -> String {
        let kind = match self.kind {
            StationKind::Mailbox => "Mailbox",
            StationKind::User => "Benutzer",
            StationKind::Digi => "Digi",
        };
        format!(
            "{} ist als Kontakt vom Typ {kind} eingetragen – für die automatische Anmeldung hinter diesem Knoten muss er Typ Digi sein",
            self.call
        )
    }
}

/// Legt jeden Knoten des Pfads (ohne V-Digis, ohne Ziel) als Kontakt Typ
/// Digi an, wenn es ihn noch nicht gibt. Ein vorhandener Kontakt anderen
/// Typs bleibt unverändert; dafür kommt ein Hinweis zurück.
pub fn ensure_node_contacts(store: &Store, route: &Route) -> Result<Vec<NodeKindNote>, String> {
    let mut notes = Vec::new();
    for node in route.nodes() {
        match store.station(node)? {
            Some(s) if s.kind == StationKind::Digi => {}
            Some(s) => notes.push(NodeKindNote {
                call: s.call,
                kind: s.kind,
            }),
            None => {
                store.save_station(
                    &Station {
                        call: node.to_string(),
                        kind: StationKind::Digi,
                        ..Default::default()
                    },
                    None,
                )?;
            }
        }
    }
    Ok(notes)
}
