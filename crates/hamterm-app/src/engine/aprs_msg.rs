//! APRS-Nachrichten in der Engine: Warteschlange der eigenen Nachrichten
//! (`hamterm_aprs::message_queue`), Empfang, Quittungen.
//!
//! Gesendet wird nur bei vollständiger Einrichtung (`Engine::aprs_setup`),
//! sonst ruht die Warteschlange. Der Weg (Funkport oder NET) wird bei jedem
//! Versuch neu bestimmt (`aprs_msg_way`, Umschalter je Gespräch); ist keiner
//! bereit, wartet die Nachricht, ohne einen Versuch zu verbrauchen. Jede
//! Zustandsänderung einer eigenen Nachricht wird sofort gespeichert und als
//! `Event::AprsMessage` gemeldet (`port` = Weg des letzten Versuchs); nach
//! einem Programmstart laufen offene Nachrichten mit dem Zeitplan ab dem
//! gespeicherten letzten Versuch weiter. Nachrichten an genau unser
//! APRS-Rufzeichen werden einmal gespeichert und jede empfangene Kopie (der
//! Dupe-Filter hat Digi-Kopien schon verworfen) auf dem Empfangsweg mit `ack`
//! bestätigt: über NET, wenn NET bereit ist, über Funk, wenn der
//! Empfangsport „APRS senden“ hat. Nachrichten an andere SSIDs desselben
//! Grundrufzeichens werden unter diesem Rufzeichen gespeichert (`own_call`
//! zeigt den Unterschied), nie bestätigt; Bulletins (auch Ankündigungen
//! `BLNa`) nur gespeichert, mit Absender (`peer = "BLN1/OE5XYZ"`).

use std::collections::HashMap;

use hamterm_aprs::message_queue::{MessageQueue, OutMsg};
use hamterm_aprs::stations::NET_PORT;
use hamterm_aprs::{encode, Body, MessageKind, OutState, Packet};
use hamterm_ax25::Callsign;
use hamterm_transport::PortId;
use serde::{Deserialize, Serialize};

use super::aprs::wall_now;
use super::state::{Engine, MSG_RESTORING};
use super::{CommandReply, Event};
use crate::store::aprs::{AprsMsgRow, AprsRoute};

/// Nutzeraktion an einer eigenen Nachricht.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AprsMsgAction {
    Kick,
    Pause,
    Resume,
    Discard,
}

/// Kein Weg bereit: so lange bis zur nächsten Prüfung warten (ms).
const BLOCKED_RETRY_MS: u64 = 5_000;
/// Schutz gegen eine Frist, die nichts bewirkt (ms).
const IDLE_RETRY_MS: u64 = 1_000;
/// Längster Adressat.
const ADDRESSEE_MAX: usize = 9;
/// Eingehende Nachricht gilt so lange als Wiederholung (ms); danach ist
/// dieselbe Nummer eine neue Nachricht (Nummern wiederholen sich).
const SEEN_WINDOW_MS: i64 = 24 * 3_600_000;
/// Bulletin mit gleichem Text: so lange nach dem letzten Hören dieselbe Zeile
/// (ms). Viele Stationen wiederholen nur einmal am Tag.
const BULLETIN_WINDOW_MS: i64 = 3 * 24 * 3_600_000;

/// Laufzeitzustand der Nachrichten.
#[derive(Default)]
pub(super) struct AprsMsgState {
    /// Warteschlange des Rufzeichens `call`; `None`, solange APRS aus ist.
    queue: Option<MessageQueue>,
    call: Option<String>,
    /// Gespeicherte Zeilen der Nachrichten in der Warteschlange.
    rows: HashMap<i64, AprsMsgRow>,
    /// Letzte empfangene Nachrichtennummer je Gegenstation (Reply-Ack).
    last_rx: HashMap<String, String>,
    /// Nächste Prüfung, wenn eine fällige Nachricht nicht hinausging.
    retry_at: Option<u64>,
    /// Umschalter der Gespräche (Gegenstation in Großbuchstaben); fehlt sie,
    /// gilt Automatik.
    routes: HashMap<String, AprsRoute>,
}

/// Startwert der Nachrichtennummern aus der Tageszeit (wie aprsmap), damit
/// nach einem Neustart nicht dieselben Nummern wiederkehren.
fn first_number() -> u32 {
    use chrono::Timelike;
    let secs = chrono::Local::now().num_seconds_from_midnight();
    secs / 30 % 3843 + 1
}

fn is_open(s: Option<OutState>) -> bool {
    matches!(
        s,
        Some(OutState::Queued | OutState::Waiting | OutState::Paused)
    )
}

fn is_done(s: OutState) -> bool {
    matches!(
        s,
        OutState::Acked | OutState::Rejected | OutState::GaveUp | OutState::Sent
    )
}

/// Zeile → Eintrag der Warteschlange (nur eigene).
fn out_msg(r: &AprsMsgRow) -> Option<OutMsg> {
    Some(OutMsg {
        id: r.id,
        to: r.peer.clone(),
        text: r.text.clone(),
        number: r.number.clone(),
        tries: r.tries,
        last_tx_ms: r.last_tx_ms,
        state: r.state?,
        heard: false,
    })
}

/// Grundrufzeichen (ohne SSID), Großbuchstaben.
fn base(call: &str) -> String {
    call.split('-').next().unwrap_or("").to_ascii_uppercase()
}

/// Adressat: 1–9 Zeichen aus `A-Z`, `0-9`, `-`.
fn addressee_ok(to: &str) -> bool {
    (1..=ADDRESSEE_MAX).contains(&to.len())
        && to
            .bytes()
            .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || b == b'-')
}

impl Engine {
    /// Warteschlange an Schalter und Rufzeichen anpassen: aus → ruht (wird
    /// verworfen, die Ablage behält alles), neues Rufzeichen → dessen offene
    /// Nachrichten laden.
    pub(super) fn aprs_msgs_reload(&mut self) {
        self.aprs_msgs_load(false);
    }

    /// Wie `aprs_msgs_reload`; `force` lädt auch bei gleichem Rufzeichen neu
    /// (die Ablage wurde ersetzt, z. B. durch Einspielen).
    pub(super) fn aprs_msgs_load(&mut self, force: bool) {
        let call = if self.settings.aprs.enabled {
            self.aprs_own_call()
        } else {
            None
        };
        if !force && call == self.aprs.msgs.call {
            return;
        }
        self.aprs.msgs = AprsMsgState {
            call: call.clone(),
            ..AprsMsgState::default()
        };
        let Some(call) = call else {
            return;
        };
        let rows = match &self.aprs.store {
            Some(st) => st.msgs(&call),
            None => Ok(Vec::new()),
        };
        let rows = self.aprs_store_result(rows);
        let routes = match &self.aprs.store {
            Some(st) => st.routes(&call),
            None => Ok(Vec::new()),
        };
        let routes = self.aprs_store_result(routes).unwrap_or_default();
        let mut queue = MessageQueue::new(first_number());
        let m = &mut self.aprs.msgs;
        m.routes = routes
            .into_iter()
            .map(|(p, r)| (p.to_ascii_uppercase(), r))
            .collect();
        for r in rows.unwrap_or_default() {
            if r.bulletin {
                continue;
            }
            if !r.outgoing {
                match &r.number {
                    Some(n) => m.last_rx.insert(r.peer.to_ascii_uppercase(), n.clone()),
                    None => m.last_rx.remove(&r.peer.to_ascii_uppercase()),
                };
                continue;
            }
            if !is_open(r.state) {
                continue;
            }
            if let Some(o) = out_msg(&r) {
                if queue.push(o) {
                    m.rows.insert(r.id, r);
                }
            }
        }
        m.queue = Some(queue);
    }

    /// Darf die Warteschlange senden (an, vollständig eingerichtet)?
    fn aprs_msgs_active(&self) -> bool {
        self.settings.aprs.enabled && self.aprs.msgs.queue.is_some() && self.aprs_setup().is_ok()
    }

    pub(super) fn aprs_msgs_deadline(&self) -> Option<u64> {
        if !self.aprs_msgs_active() {
            return None;
        }
        if let Some(t) = self.aprs.msgs.retry_at {
            return Some(t);
        }
        let wall = self.aprs.msgs.queue.as_ref()?.next_deadline()?;
        Some(self.aprs_mono(wall))
    }

    /// Fällige Nachricht senden (höchstens eine je Durchgang).
    pub(super) fn aprs_msgs_tick(&mut self, now: u64) {
        if !self.aprs_msgs_deadline().is_some_and(|d| d <= now) {
            return;
        }
        self.aprs.msgs.retry_at = None;
        let Ok(tx) = self.aprs_setup() else {
            return;
        };
        if self.restoring {
            // Kein Versuch verbrauchen, solange nichts hinausgehen kann.
            self.aprs.msgs.retry_at = Some(now + BLOCKED_RETRY_MS);
            return;
        }
        // Weg je Gegenstation der Warteschlange, vor dem Versuch bestimmt.
        let mut ways: HashMap<String, Option<u32>> = HashMap::new();
        for r in self.aprs.msgs.rows.values() {
            ways.entry(r.peer.to_ascii_uppercase())
                .or_insert_with_key(|peer| self.aprs_msg_way(peer));
        }
        let clock = self.aprs_clock();
        let mut blocked = false;
        let order = self.aprs.msgs.queue.as_mut().and_then(|q| {
            q.due_if(clock, |to| {
                let ok = ways
                    .get(&to.to_ascii_uppercase())
                    .is_some_and(Option::is_some);
                blocked |= !ok;
                ok
            })
        });
        let Some(order) = order else {
            self.aprs_msgs_sync();
            if self.aprs_msgs_deadline().is_some_and(|d| d <= now) {
                // Fällig, aber kein Weg bereit: wie ohne bereiten Port warten.
                let wait = if blocked {
                    BLOCKED_RETRY_MS
                } else {
                    IDLE_RETRY_MS
                };
                self.aprs.msgs.retry_at = Some(now + wait);
            }
            return;
        };
        let Some(&Some(way)) = ways.get(&order.to.to_ascii_uppercase()) else {
            return;
        };
        if let Some(r) = self.aprs.msgs.rows.get_mut(&order.id) {
            r.port = way;
        }
        self.aprs_msgs_sync();
        let reply = self
            .aprs
            .msgs
            .last_rx
            .get(&order.to.to_ascii_uppercase())
            .cloned();
        let info = encode::message(
            &order.to,
            &order.text,
            order.number.as_deref(),
            reply.as_deref(),
        );
        if way == NET_PORT {
            self.aprs_transmit_net(&tx, &info);
        } else {
            // Funk wie in Schritt A auf allen bereiten Sendeports; `way` ist
            // der erste davon.
            self.aprs_transmit(&tx, &tx.ports, &info);
        }
    }

    /// Weg des nächsten Versuchs an `peer`: Funkport (erster bereiter Port
    /// mit „APRS senden“; gesendet wird auf allen bereiten) oder `NET_PORT`. Automatik: über Funk kürzlich
    /// gehört → Funk, sonst NET; ist der gewählte nicht bereit, der andere.
    /// Fest Funk bzw. NET: nur dieser. `None`: kein Weg bereit (warten).
    pub(super) fn aprs_msg_way(&self, peer: &str) -> Option<u32> {
        let tx = self.aprs_setup().ok()?;
        let rf = tx
            .ports
            .iter()
            .find(|p| self.port_ready(**p).is_ok())
            .map(|p| p.0);
        let net = self.aprs_net_ready().then_some(NET_PORT);
        let peer = peer.to_ascii_uppercase();
        match self
            .aprs
            .msgs
            .routes
            .get(&peer)
            .copied()
            .unwrap_or_default()
        {
            AprsRoute::Rf => rf,
            AprsRoute::Net => net,
            AprsRoute::Auto if self.aprs.table.rf_recent(&peer, wall_now()) => rf.or(net),
            AprsRoute::Auto => net.or(rf),
        }
    }

    /// `Command::AprsRoutes`: Umschalter der Gespräche des eigenen
    /// APRS-Rufzeichens (nur die, die nicht auf Automatik stehen).
    pub(super) fn aprs_routes(&self) -> Result<CommandReply, String> {
        let Some(call) = self.aprs_own_call() else {
            return Ok(CommandReply::AprsRoutes(Vec::new()));
        };
        let Some(store) = &self.aprs.store else {
            return Err("APRS-Ablage nicht verfügbar".into());
        };
        store.routes(&call).map(CommandReply::AprsRoutes)
    }

    /// `Command::AprsSetRoute`: Umschalter eines Gesprächs des eigenen
    /// APRS-Rufzeichens setzen (gespeichert); gilt ab dem nächsten Versuch.
    pub(super) fn aprs_set_route(
        &mut self,
        peer: &str,
        route: AprsRoute,
    ) -> Result<CommandReply, String> {
        let peer = peer.trim().to_ascii_uppercase();
        if !addressee_ok(&peer) {
            return Err(format!("Empfänger „{peer}“ ungültig"));
        }
        let Some(call) = self.aprs_own_call() else {
            return Err("APRS-Rufzeichen fehlt".into());
        };
        let Some(store) = &self.aprs.store else {
            return Err("APRS-Ablage nicht verfügbar".into());
        };
        store.set_route(&call, &peer, route)?;
        let m = &mut self.aprs.msgs;
        if m.call.as_deref() == Some(call.as_str()) {
            if route == AprsRoute::Auto {
                m.routes.remove(&peer);
            } else {
                m.routes.insert(peer, route);
            }
            // Eine wartende Nachricht sofort mit dem neuen Weg prüfen.
            m.retry_at = None;
        }
        Ok(CommandReply::None)
    }

    /// Zustände der Warteschlange in die Zeilen übernehmen, geänderte
    /// speichern und melden. Erledigte (bestätigt, abgelehnt) verlassen die
    /// Warteschlange; aufgegebene bleiben für „Jetzt erneut“.
    fn aprs_msgs_sync(&mut self) {
        let clock = self.aprs_clock();
        let Some(q) = self.aprs.msgs.queue.as_mut() else {
            return;
        };
        let mut changed = Vec::new();
        for (id, row) in self.aprs.msgs.rows.iter_mut() {
            let Some(m) = q.get(*id) else {
                continue;
            };
            if row.state == Some(m.state) && row.tries == m.tries && row.last_tx_ms == m.last_tx_ms
            {
                continue;
            }
            row.state = Some(m.state);
            row.tries = m.tries;
            row.last_tx_ms = m.last_tx_ms;
            row.done_ms = is_done(m.state).then_some(row.done_ms.unwrap_or(clock));
            changed.push(row.clone());
        }
        changed.sort_by_key(|r| r.id);
        for r in &changed {
            if matches!(
                r.state,
                Some(OutState::Acked | OutState::Rejected | OutState::Sent)
            ) {
                q.discard(r.id);
                self.aprs.msgs.rows.remove(&r.id);
            }
        }
        for r in changed {
            self.aprs_msg_save(&r);
            self.emit(Event::AprsMessage { msg: r });
        }
    }

    fn aprs_msg_save(&mut self, r: &AprsMsgRow) {
        let res = match &self.aprs.store {
            Some(st) => st.msg_update(r),
            None => Ok(()),
        };
        self.aprs_store_result(res);
    }

    /// `Command::AprsSend`: Nachricht anlegen und einreihen.
    pub(super) fn aprs_send(&mut self, to: &str, text: &str) -> Result<CommandReply, String> {
        self.aprs_ready()?;
        let to = to.trim().to_ascii_uppercase();
        if !addressee_ok(&to) {
            return Err(format!("Empfänger „{to}“ ungültig"));
        }
        // Die Antwort käme nie an.
        if self.aprs_ignores(&to) {
            return Err(format!(
                "{to} wird ignoriert – zuerst in OPTIONEN › APRS › Filter entfernen"
            ));
        }
        // Anfragen (`?APRSP`, `?VER` …) gehen einmal und ohne Nummer hinaus.
        let query = hamterm_aprs::query::outgoing(text);
        let text = query.as_deref().unwrap_or(text);
        // Text so, wie er gesendet wird (ASCII, ohne | ~ {, höchstens 67).
        let wire = encode::message(&to, text, None, None);
        let text = wire.get(11..).unwrap_or("").trim_end().to_string();
        if text.trim().is_empty() {
            return Err("Text der Nachricht fehlt".into());
        }
        self.aprs_msgs_reload();
        let created_ms = self.aprs_clock();
        let Some(call) = self.aprs.msgs.call.clone() else {
            return Err("APRS-Rufzeichen fehlt".into());
        };
        let Some(store) = &self.aprs.store else {
            return Err("APRS-Ablage nicht verfügbar".into());
        };
        let Some(q) = self.aprs.msgs.queue.as_mut() else {
            return Err("APRS ist ausgeschaltet".into());
        };
        let mut row = AprsMsgRow {
            id: 0,
            own_call: call,
            peer: to,
            outgoing: true,
            text,
            number: query.is_none().then(|| q.next_number()),
            state: Some(OutState::Queued),
            tries: 0,
            created_ms,
            last_tx_ms: None,
            done_ms: None,
            port: 0,
            read: true,
            bulletin: false,
        };
        row.id = store.msg_insert(&row)?;
        let Some(o) = out_msg(&row) else {
            return Err("Nachricht ohne Zustand".into());
        };
        if let Some(q) = self.aprs.msgs.queue.as_mut() {
            q.push(o);
        }
        self.aprs.msgs.rows.insert(row.id, row.clone());
        self.emit(Event::AprsMessage { msg: row.clone() });
        Ok(CommandReply::AprsMsg(row))
    }

    /// `Command::AprsMsgAction`: „Jetzt erneut“, „Anhalten“, „Fortsetzen“,
    /// „Verwerfen“ an einer eigenen Nachricht.
    pub(super) fn aprs_msg_action(
        &mut self,
        id: i64,
        action: AprsMsgAction,
    ) -> Result<CommandReply, String> {
        if self.aprs.msgs.queue.is_none() {
            return Err("APRS ist ausgeschaltet".into());
        }
        if !self.aprs.msgs.rows.contains_key(&id) {
            self.aprs_msg_fetch(id)?;
        }
        let Some(q) = self.aprs.msgs.queue.as_mut() else {
            return Err("APRS ist ausgeschaltet".into());
        };
        match action {
            AprsMsgAction::Kick => q.kick(id),
            AprsMsgAction::Pause => q.pause(id),
            AprsMsgAction::Resume => q.resume(id),
            AprsMsgAction::Discard => {
                q.discard(id);
                let clock = self.aprs_clock();
                if let Some(mut r) = self.aprs.msgs.rows.remove(&id) {
                    if !r.state.is_some_and(is_done) {
                        r.state = Some(OutState::GaveUp);
                        r.done_ms = Some(clock);
                        self.aprs_msg_save(&r);
                        self.emit(Event::AprsMessage { msg: r });
                    }
                }
                return Ok(CommandReply::None);
            }
        }
        self.aprs.msgs.retry_at = None;
        self.aprs_msgs_sync();
        Ok(CommandReply::None)
    }

    /// Offene, nicht angehaltene Nachrichten an `peer` sofort wieder fällig
    /// (Anfrage `?APRSM`), ohne die Versuchsgrenze anzutasten. Liefert wie
    /// `MessageQueue::pending`, was offen ist und was liegen bleibt.
    pub(super) fn aprs_msgs_due_peer(&mut self, peer: &str) -> (usize, usize) {
        self.aprs.msgs.retry_at = None;
        self.aprs.msgs.queue.as_mut().map_or((0, 0), |q| {
            q.make_due(peer);
            q.pending(peer)
        })
    }

    /// `Command::AprsDeletePeer`: offene Nachrichten an `peer` aus der
    /// Warteschlange nehmen (sie gehen nicht mehr hinaus und werden nicht
    /// mehr gespeichert), dann den Verlauf in der Ablage löschen.
    pub(super) fn aprs_delete_peer(
        &mut self,
        own_call: &str,
        peer: &str,
    ) -> Result<CommandReply, String> {
        let m = &mut self.aprs.msgs;
        let ids: Vec<i64> = m
            .rows
            .values()
            .filter(|r| r.own_call == own_call && r.peer == peer)
            .map(|r| r.id)
            .collect();
        for id in ids {
            if let Some(q) = m.queue.as_mut() {
                q.discard(id);
            }
            m.rows.remove(&id);
        }
        m.retry_at = None;
        if m.call.as_deref() == Some(own_call) {
            m.last_rx.remove(&peer.to_ascii_uppercase());
            m.routes.remove(&peer.to_ascii_uppercase());
        }
        let Some(store) = &self.aprs.store else {
            return Err("APRS-Ablage nicht verfügbar".into());
        };
        store.delete_peer(own_call, peer)?;
        self.emit(Event::AprsPeerDeleted {
            own_call: own_call.to_string(),
            peer: peer.to_string(),
        });
        Ok(CommandReply::None)
    }

    /// Eigene Nachricht aus der Ablage in die Warteschlange holen (z. B. eine
    /// aufgegebene für „Jetzt erneut“).
    fn aprs_msg_fetch(&mut self, id: i64) -> Result<(), String> {
        let not_found = || format!("Nachricht {id} nicht gefunden");
        let (Some(call), Some(store)) = (&self.aprs.msgs.call, &self.aprs.store) else {
            return Err(not_found());
        };
        let row = store
            .msgs(call)?
            .into_iter()
            .find(|r| r.id == id && r.outgoing && !r.bulletin)
            .ok_or_else(not_found)?;
        if matches!(
            row.state,
            Some(OutState::Acked | OutState::Rejected | OutState::Sent)
        ) {
            return Err(format!("Nachricht {id} ist schon erledigt"));
        }
        let o = out_msg(&row).ok_or_else(not_found)?;
        if let Some(q) = self.aprs.msgs.queue.as_mut() {
            q.push(o);
        }
        self.aprs.msgs.rows.insert(id, row);
        Ok(())
    }

    /// Empfangenes Paket (nach Dupe-Filter, nicht unser Echo) über Funkport
    /// bzw. `NET_PORT` `from`: Gegenstation gehört, Nachrichten an uns,
    /// ack/rej (gelten unabhängig vom Weg), Bulletins.
    pub(super) fn aprs_msg_rx(&mut self, from: u32, pkt: &Packet) {
        if let Some(q) = self.aprs.msgs.queue.as_mut() {
            q.on_heard(&pkt.src);
        }
        if let Body::Message(m) = &pkt.body {
            if let Some(own) = self.aprs_own_call() {
                self.aprs_msg_in(from, pkt, &m.addressee, &m.kind, &own);
            }
        } else {
            self.aprs_query_general(from, pkt);
        }
        self.aprs_msgs_sync();
    }

    fn aprs_msg_in(
        &mut self,
        port: u32,
        pkt: &Packet,
        addressee: &str,
        kind: &MessageKind,
        own: &str,
    ) {
        let to = addressee.trim().to_ascii_uppercase();
        let src = pkt.src.to_ascii_uppercase();
        let for_us = to == own;
        match kind {
            MessageKind::Bulletin { text, .. } => {
                // Mit Absender: BLN1 verschiedener Stationen bleibt getrennt.
                let peer = format!("{}/{src}", addressee.trim());
                self.aprs_bulletin_in(own, &peer, text, port);
            }
            MessageKind::Ack { number, reply_ack } if for_us => {
                self.aprs_msg_acked(&src, number, false);
                if let Some(r) = reply_ack {
                    self.aprs_msg_acked(&src, r, false);
                }
            }
            MessageKind::Rej { number } if for_us => self.aprs_msg_acked(&src, number, true),
            MessageKind::Text {
                text,
                number,
                reply_ack,
            } if for_us => {
                // Beantwortbare Anfragen gehören nicht in den Verlauf.
                let query = self.aprs_query_of(port, text);
                if query.is_none()
                    && self.aprs_msg_store_in(own, &src, number.as_deref(), text, port, false)
                {
                    self.aprs_emergency_msg(port, pkt, text);
                }
                match number {
                    Some(n) => self.aprs.msgs.last_rx.insert(src.clone(), n.clone()),
                    None => self.aprs.msgs.last_rx.remove(&src),
                };
                if let Some(r) = reply_ack {
                    self.aprs_msg_acked(&src, r, false);
                }
                // Nur Nummern, die sich quittieren lassen (nicht leer nach
                // dem Bereinigen auf Buchstaben und Ziffern).
                if let Some(n) = number
                    .as_deref()
                    .filter(|n| n.bytes().any(|b| b.is_ascii_alphanumeric()))
                {
                    self.aprs_msg_send_ack(port, &src, n);
                }
                if let Some(q) = query {
                    self.aprs_query_answer(port, pkt, &q);
                }
            }
            MessageKind::Text { text, number, .. } if base(&to) == base(own) => {
                // Andere SSID unseres Rufzeichens: anzeigen, nie bestätigen.
                if Callsign::parse(&to).is_ok()
                    && self.aprs_msg_store_in(&to, &src, number.as_deref(), text, port, false)
                {
                    self.aprs_emergency_msg(port, pkt, text);
                }
            }
            _ => {}
        }
    }

    fn aprs_msg_acked(&mut self, from: &str, number: &str, rejected: bool) {
        if let Some(q) = self.aprs.msgs.queue.as_mut() {
            q.on_ack(from, number, rejected);
        }
    }

    /// Bulletin speichern; bei einer Wiederholung nur „zuletzt gehört“
    /// nachführen, damit die Anzeige Aktuelles von Altem trennen kann.
    fn aprs_bulletin_in(&mut self, own: &str, peer: &str, text: &str, port: u32) {
        let now = self.aprs_clock();
        let heard = match &self.aprs.store {
            Some(st) => st.bulletin_heard(own, peer, text, now - BULLETIN_WINDOW_MS, now, port),
            None => Ok(None),
        };
        match self.aprs_store_result(heard) {
            Some(Some(row)) => self.emit(Event::AprsMessage { msg: row }),
            Some(None) => {
                self.aprs_msg_store_in(own, peer, None, text, port, true);
            }
            None => {}
        }
    }

    /// Eingehende Nachricht speichern (einmal) und melden; `true` = neu.
    fn aprs_msg_store_in(
        &mut self,
        own_call: &str,
        peer: &str,
        number: Option<&str>,
        text: &str,
        port: u32,
        bulletin: bool,
    ) -> bool {
        let since = self.aprs_clock() - SEEN_WINDOW_MS;
        let seen = match &self.aprs.store {
            // Bulletins prüft `aprs_bulletin_in`.
            _ if bulletin => Ok(false),
            Some(st) => st.msg_seen_in(own_call, peer, number, text, since),
            None => Ok(false),
        };
        if self.aprs_store_result(seen) == Some(true) {
            return false;
        }
        let mut row = AprsMsgRow {
            id: 0,
            own_call: own_call.to_string(),
            peer: peer.to_string(),
            outgoing: false,
            text: text.to_string(),
            number: number.map(str::to_string),
            state: None,
            tries: 0,
            created_ms: self.aprs_clock(),
            last_tx_ms: None,
            done_ms: bulletin.then(|| self.aprs_clock()),
            port,
            read: false,
            bulletin,
        };
        if let Some(st) = &self.aprs.store {
            let id = st.msg_insert(&row);
            match self.aprs_store_result(id) {
                Some(id) => row.id = id,
                None => return false,
            }
        }
        self.emit(Event::AprsMessage { msg: row });
        true
    }

    /// `ack` für eine empfangene Nachricht auf dem Empfangsweg `from`, wenn
    /// alles eingerichtet ist: über NET (nur bereit), über Funk nur auf dem
    /// Empfangsport, wenn er „APRS senden“ hat.
    fn aprs_msg_send_ack(&mut self, from: u32, to: &str, number: &str) {
        if self.restoring {
            let port = if from == NET_PORT {
                super::state::NO_PORT
            } else {
                PortId(from)
            };
            self.debug(port, format!("APRS: ack an {to} entfällt: {MSG_RESTORING}"));
            return;
        }
        let Ok(tx) = self.aprs_setup() else {
            return;
        };
        let info = encode::ack(to, number);
        if from == NET_PORT {
            self.aprs_transmit_net(&tx, &info);
            return;
        }
        let port = PortId(from);
        if !tx.ports.contains(&port) {
            return;
        }
        self.aprs_transmit(&tx, &[port], &info);
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use tokio::sync::broadcast;

    use hamterm_aprs::stations::NET_PORT;

    use super::super::aprs::testkit::*;
    use super::*;
    use crate::aprs_is::NetEvent;

    fn msg_events(rx: &mut broadcast::Receiver<Event>) -> Vec<AprsMsgRow> {
        std::iter::from_fn(|| rx.try_recv().ok())
            .filter_map(|e| match e {
                Event::AprsMessage { msg } => Some(msg),
                _ => None,
            })
            .collect()
    }

    /// Nur Nachrichten-Frames (keine Bake).
    fn sent_msgs(wire: &mut tokio::sync::mpsc::Receiver<Vec<u8>>) -> Vec<String> {
        sent(wire)
            .into_iter()
            .filter(|s| s.contains("::"))
            .collect()
    }

    fn send(e: &mut Engine, to: &str, text: &str) -> AprsMsgRow {
        match e.aprs_send(to, text) {
            Ok(CommandReply::AprsMsg(r)) => r,
            other => panic!("unerwartet: {other:?}"),
        }
    }

    fn stored(fake: &Fake, id: i64) -> AprsMsgRow {
        fake.msgs
            .lock()
            .unwrap()
            .iter()
            .find(|r| r.id == id)
            .cloned()
            .expect("gespeichert")
    }

    fn incoming(fake: &Fake) -> Vec<AprsMsgRow> {
        fake.msgs
            .lock()
            .unwrap()
            .iter()
            .filter(|r| !r.outgoing)
            .cloned()
            .collect()
    }

    #[tokio::test(start_paused = true)]
    async fn send_message_with_number_and_retry() {
        let mut t = tx_engine();
        t.e.aprs_start();
        let row = send(&mut t.e, "oe2abc-7", "Hallo|Welt");
        assert_eq!(row.peer, "OE2ABC-7");
        assert_eq!(row.own_call, "OE2WAO");
        assert_eq!(row.text, "Hallo Welt");
        assert_eq!(row.state, Some(OutState::Queued));
        assert!(row.outgoing);
        let nr = row.number.clone().unwrap();
        assert_eq!(nr.len(), 2);
        assert_eq!(msg_events(&mut t.ev), std::slice::from_ref(&row));
        assert_eq!(stored(&t.fake, row.id), row);

        let start = t.e.now_ms();
        assert_eq!(t.e.aprs_msgs_deadline(), Some(start));
        run_to(&mut t.e, start).await;
        let want = format!("OE2WAO>APHMTM,WIDE2-1::OE2ABC-7 :Hallo Welt{{{nr}}}");
        assert_eq!(sent_msgs(&mut t.wire1), std::slice::from_ref(&want));
        let s = stored(&t.fake, row.id);
        assert_eq!((s.state, s.tries), (Some(OutState::Waiting), 1));
        assert_eq!(s.last_tx_ms, Some(t.e.aprs_clock()));
        assert_eq!(msg_events(&mut t.ev).last(), Some(&s));

        run_to(&mut t.e, start + 14_999).await;
        assert!(sent_msgs(&mut t.wire1).is_empty());
        run_to(&mut t.e, start + 15_000).await;
        assert_eq!(sent_msgs(&mut t.wire1), [want], "gleiche Nummer");
        assert_eq!(stored(&t.fake, row.id).tries, 2);

        // ack beendet die Wiederholung.
        let ack = aprs_frame("OE2ABC-7", &[], &format!(":OE2WAO   :ack{nr}"));
        rx(&mut t.e, P1, &ack);
        let s = stored(&t.fake, row.id);
        assert_eq!(s.state, Some(OutState::Acked));
        assert!(s.done_ms.is_some());
        assert_eq!(t.e.aprs_msgs_deadline(), None);
        run_to(&mut t.e, start + 3_600_000).await;
        assert!(sent_msgs(&mut t.wire1).is_empty());

        // rej: abgelehnt.
        let row = send(&mut t.e, "OE2XYZ", "Zweite");
        run_in(&mut t.e, 0).await;
        assert_eq!(sent_msgs(&mut t.wire1).len(), 1);
        let nr = row.number.unwrap();
        rx(
            &mut t.e,
            P1,
            &aprs_frame("OE2XYZ", &[], &format!(":OE2WAO   :rej{nr}")),
        );
        assert_eq!(stored(&t.fake, row.id).state, Some(OutState::Rejected));

        // Ungültig: leerer Text, falscher Empfänger.
        assert!(t.e.aprs_send("OE2ABC", "  ").is_err());
        assert!(t.e.aprs_send("OE2:ABC", "x").is_err());
        assert!(t.e.aprs_send("OE2ABCDEFGH", "x").is_err());
    }

    /// APRS 1.0.1, Kapitel 15: Anfragen gehen einmal hinaus, ohne Nummer und
    /// ohne Quittung.
    #[tokio::test(start_paused = true)]
    async fn query_sent_once_without_number() {
        let mut t = tx_engine();
        t.e.aprs_start();
        // Eine noch unbestätigte Nachricht an dieselbe Station hält die
        // Anfrage nicht auf; Reply-Ack hängt an der Anfrage keines.
        rx(
            &mut t.e,
            P1,
            &aprs_frame("OE2ABC", &[], ":OE2WAO   :Hallo{5"),
        );
        send(&mut t.e, "OE2ABC", "offen");
        run_in(&mut t.e, 0).await;
        sent_msgs(&mut t.wire1);
        let row = send(&mut t.e, "OE2ABC", "?ver");
        assert_eq!((row.text.as_str(), &row.number), ("?VER", &None));
        run_in(&mut t.e, 10_000).await;
        assert_eq!(
            sent_msgs(&mut t.wire1),
            ["OE2WAO>APHMTM,WIDE2-1::OE2ABC   :?VER"]
        );
        let s = stored(&t.fake, row.id);
        assert_eq!((s.state, s.tries), (Some(OutState::Sent), 1));
        assert!(s.done_ms.is_some());
        assert_eq!(s.port, P1.0);
        assert!(t.e.aprs_msg_action(row.id, AprsMsgAction::Kick).is_err());
        for _ in 0..60 {
            run_in(&mut t.e, 5_000).await;
        }
        let later = sent_msgs(&mut t.wire1);
        assert!(!later.is_empty() && later.iter().all(|m| m.contains(":offen{")));
    }

    #[tokio::test(start_paused = true)]
    async fn message_actions_pause_resume_kick_discard() {
        let mut t = tx_engine();
        t.e.aprs_start();
        let row = send(&mut t.e, "OE2ABC", "Hallo");
        t.e.aprs_msg_action(row.id, AprsMsgAction::Pause).unwrap();
        assert_eq!(stored(&t.fake, row.id).state, Some(OutState::Paused));
        run_in(&mut t.e, 60_000).await;
        assert!(sent_msgs(&mut t.wire1).is_empty());
        t.e.aprs_msg_action(row.id, AprsMsgAction::Resume).unwrap();
        run_in(&mut t.e, 0).await;
        assert_eq!(sent_msgs(&mut t.wire1).len(), 1);
        t.e.aprs_msg_action(row.id, AprsMsgAction::Kick).unwrap();
        run_in(&mut t.e, 10_000).await;
        assert_eq!(
            sent_msgs(&mut t.wire1).len(),
            1,
            "sofort, nach 10 s Abstand"
        );
        assert_eq!(stored(&t.fake, row.id).tries, 2);
        t.e.aprs_msg_action(row.id, AprsMsgAction::Discard).unwrap();
        assert_eq!(stored(&t.fake, row.id).state, Some(OutState::GaveUp));
        run_in(&mut t.e, 3_600_000).await;
        assert!(sent_msgs(&mut t.wire1).is_empty());
        // „Jetzt erneut“ holt die verworfene aus der Ablage.
        t.e.aprs_msg_action(row.id, AprsMsgAction::Kick).unwrap();
        run_in(&mut t.e, 0).await;
        assert_eq!(sent_msgs(&mut t.wire1).len(), 1);
        assert_eq!(stored(&t.fake, row.id).tries, 1, "neuer Zyklus");
        assert!(t.e.aprs_msg_action(999, AprsMsgAction::Kick).is_err());
    }

    #[tokio::test(start_paused = true)]
    async fn incoming_message_acked_each_copy_outside_dupe_window() {
        let mut t = tx_engine();
        t.e.aprs_start();
        let info = ":OE2WAO   :Servus{7";
        rx(&mut t.e, P1, &aprs_frame("OE2ABC", &["WIDE2-1"], info));
        assert_eq!(
            sent(&mut t.wire1),
            ["OE2WAO>APHMTM,WIDE2-1::OE2ABC   :ack7"]
        );
        let got = incoming(&t.fake);
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].peer, "OE2ABC");
        assert_eq!(got[0].own_call, "OE2WAO");
        assert_eq!(got[0].text, "Servus");
        assert_eq!(got[0].number.as_deref(), Some("7"));
        assert_eq!(got[0].port, 1);
        assert!(!got[0].read);
        assert_eq!(msg_events(&mut t.ev), got);

        // Digi-Kopie innerhalb von 30 s: kein zweites ack.
        tokio::time::advance(Duration::from_secs(5)).await;
        rx(&mut t.e, P1, &aprs_frame("OE2ABC", &["OE2XZR-10*"], info));
        assert!(sent(&mut t.wire1).is_empty());

        // Wiederholung der Gegenstation (unser ack ging verloren): wieder ack,
        // aber nicht noch einmal gespeichert.
        tokio::time::advance(Duration::from_secs(40)).await;
        rx(&mut t.e, P1, &aprs_frame("OE2ABC", &["WIDE2-1"], info));
        assert_eq!(
            sent(&mut t.wire1),
            ["OE2WAO>APHMTM,WIDE2-1::OE2ABC   :ack7"]
        );
        assert_eq!(incoming(&t.fake).len(), 1);
        assert!(msg_events(&mut t.ev).is_empty());

        // Ohne Nummer bzw. mit unbrauchbarer Nummer: gespeichert, kein ack.
        rx(&mut t.e, P1, &aprs_frame("OE2ABC", &[], ":OE2WAO   :ohne"));
        rx(
            &mut t.e,
            P1,
            &aprs_frame("OE2ABC", &[], ":OE2WAO   :komisch{-"),
        );
        assert!(sent(&mut t.wire1).is_empty());
        assert_eq!(incoming(&t.fake).len(), 3);
    }

    #[tokio::test(start_paused = true)]
    async fn ignored_sender_is_silent_but_its_ack_counts() {
        let mut t = tx_engine();
        t.e.aprs_start();
        let row = send(&mut t.e, "OE0AAA", "Hallo");
        ignore(&mut t.e, &["OE0AAA"]);
        sent(&mut t.wire1);
        msg_events(&mut t.ev);
        for info in [
            ":OE2WAO   :Servus{7",
            ":OE2WAO   :?APRSP",
            ":BLN1     :Treffen",
        ] {
            rx(&mut t.e, P1, &aprs_frame("OE0AAA", &[], info));
        }
        assert!(sent(&mut t.wire1).is_empty(), "weder ack noch Antwort");
        assert!(incoming(&t.fake).is_empty());
        assert!(msg_events(&mut t.ev).is_empty());
        // Sonst liefe unsere Nachricht weiter.
        let ack = format!(":OE2WAO   :ack{}", row.number.as_deref().unwrap());
        rx(&mut t.e, P1, &aprs_frame("OE0AAA", &[], &ack));
        assert_eq!(stored(&t.fake, row.id).state, Some(OutState::Acked));
        assert!(t.e.aprs_send("oe0aaa-7", "x").is_err());
        assert!(t.e.aprs_send("OE0BBB", "x").is_ok());
    }

    #[tokio::test(start_paused = true)]
    async fn delete_peer_stops_open_message() {
        let mut t = tx_engine();
        t.e.aprs_start();
        let row = send(&mut t.e, "OE2ABC", "Hallo");
        let other = send(&mut t.e, "OE2XYZ", "Bleibt");
        run_in(&mut t.e, 0).await;
        assert_eq!(sent_msgs(&mut t.wire1).len(), 1, "eine je Durchgang");
        msg_events(&mut t.ev);
        let reply = t.e.aprs_delete_peer("OE2WAO", "OE2ABC");
        assert_eq!(reply, Ok(CommandReply::None));
        assert!(t.fake.msgs.lock().unwrap().iter().all(|r| r.id != row.id));
        let ev: Vec<Event> = std::iter::from_fn(|| t.ev.try_recv().ok()).collect();
        assert!(
            ev.iter().any(|e| matches!(e,
                Event::AprsPeerDeleted { own_call, peer } if own_call == "OE2WAO" && peer == "OE2ABC")),
            "{ev:?}"
        );
        // Eine Stunde später: nur die andere Nachricht geht hinaus, die
        // gelöschte kommt weder auf Funk noch als Ereignis wieder.
        run_in(&mut t.e, 3_600_000).await;
        let out = sent_msgs(&mut t.wire1);
        assert!(!out.is_empty());
        assert!(out.iter().all(|s| s.contains("OE2XYZ")), "{out:?}");
        assert!(msg_events(&mut t.ev).iter().all(|r| r.id == other.id));
        assert!(t.fake.msgs.lock().unwrap().iter().any(|r| r.id == other.id));
    }

    #[tokio::test(start_paused = true)]
    async fn reload_after_restore_drops_stale_queue() {
        let mut t = tx_engine();
        t.e.aprs_start();
        let row = send(&mut t.e, "OE2ABC", "Vor dem Einspielen");
        run_in(&mut t.e, 0).await;
        assert_eq!(sent_msgs(&mut t.wire1).len(), 1);
        // Einspielen ersetzt die Ablage: die offene Nachricht fehlt, eine
        // andere (aus der Sicherung) ist offen.
        let restored = AprsMsgRow {
            id: row.id,
            own_call: "OE2WAO".into(),
            peer: "OE2RST".into(),
            outgoing: true,
            text: "Aus der Sicherung".into(),
            number: Some("R1".into()),
            state: Some(OutState::Queued),
            tries: 0,
            created_ms: t.e.aprs_clock(),
            last_tx_ms: None,
            done_ms: None,
            port: 0,
            read: true,
            bulletin: false,
        };
        *t.fake.msgs.lock().unwrap() = vec![restored.clone()];
        let reply = t.e.aprs_reload();
        assert_eq!(reply, Ok(CommandReply::None));
        run_in(&mut t.e, 3_600_000).await;
        let out = sent_msgs(&mut t.wire1);
        assert!(!out.is_empty());
        assert!(out.iter().all(|s| s.contains("OE2RST")), "{out:?}");
        // Die eingespielte Zeile wurde nicht mit der alten überschrieben.
        let s = stored(&t.fake, row.id);
        assert_eq!(s.peer, "OE2RST");
        assert_eq!(s.text, "Aus der Sicherung");
    }

    #[tokio::test(start_paused = true)]
    async fn queue_load_error_shown_once_in_debug() {
        let mut t = tx_engine();
        *t.fake.fail_msgs.lock().unwrap() = true;
        t.e.aprs_start();
        run_in(&mut t.e, 3_600_000).await;
        let notes: Vec<String> = std::iter::from_fn(|| t.ev.try_recv().ok())
            .filter_map(|e| match e {
                Event::Monitor(m) if m.text.contains("APRS-Ablage") => Some(m.text),
                _ => None,
            })
            .collect();
        assert_eq!(notes.len(), 1, "{notes:?}");
        assert!(notes[0].contains("Lesefehler"));
    }

    #[tokio::test(start_paused = true)]
    async fn same_incoming_after_a_day_is_new() {
        let mut t = tx_engine();
        t.e.aprs_start();
        let info = ":OE2WAO   :Servus{7";
        rx(&mut t.e, P1, &aprs_frame("OE2ABC", &[], info));
        tokio::time::advance(Duration::from_secs(23 * 3600)).await;
        rx(&mut t.e, P1, &aprs_frame("OE2ABC", &[], info));
        assert_eq!(incoming(&t.fake).len(), 1, "Wiederholung am selben Tag");
        // Nummern wiederholen sich: nach mehr als 24 h ist es eine neue.
        tokio::time::advance(Duration::from_secs(2 * 3600)).await;
        rx(&mut t.e, P1, &aprs_frame("OE2ABC", &[], info));
        assert_eq!(incoming(&t.fake).len(), 2);
    }

    #[tokio::test(start_paused = true)]
    async fn reply_ack_in_incoming_acks_our_message() {
        let mut t = tx_engine();
        t.e.aprs_start();
        let row = send(&mut t.e, "OE2ABC", "Frage");
        run_in(&mut t.e, 0).await;
        assert_eq!(sent_msgs(&mut t.wire1).len(), 1);
        let nr = row.number.unwrap();
        let info = format!(":OE2WAO   :Antwort{{AB}}{nr}");
        rx(&mut t.e, P1, &aprs_frame("OE2ABC", &[], &info));
        assert_eq!(stored(&t.fake, row.id).state, Some(OutState::Acked));
        assert_eq!(
            sent(&mut t.wire1),
            ["OE2WAO>APHMTM,WIDE2-1::OE2ABC   :ackAB"]
        );
        // Unsere nächste Nachricht trägt das Reply-Ack der Gegenstation.
        let row = send(&mut t.e, "OE2ABC", "Danke");
        run_in(&mut t.e, 10_000).await;
        let nr = row.number.unwrap();
        assert_eq!(
            sent_msgs(&mut t.wire1),
            [format!("OE2WAO>APHMTM,WIDE2-1::OE2ABC   :Danke{{{nr}}}AB")]
        );
    }

    #[tokio::test(start_paused = true)]
    async fn heard_peer_makes_second_try_due() {
        let mut t = tx_engine();
        t.e.aprs_start();
        send(&mut t.e, "OE2ABC", "Hallo");
        let start = t.e.now_ms();
        run_to(&mut t.e, start).await;
        assert_eq!(sent_msgs(&mut t.wire1).len(), 1);
        rx(&mut t.e, P1, &aprs_frame("OE2ABC", &[], &pos_info("48.10")));
        // Mindestabstand 10 s statt 15 s.
        assert_eq!(t.e.aprs_msgs_deadline(), Some(start + 10_000));
    }

    #[tokio::test(start_paused = true)]
    async fn no_ack_without_tx_port() {
        let mut t = tx_engine();
        t.e.aprs_start();
        // Port 2 empfängt APRS, sendet aber nicht.
        rx(
            &mut t.e,
            P2,
            &aprs_frame("OE2ABC", &[], ":OE2WAO   :Hallo{1"),
        );
        assert!(sent(&mut t.wire1).is_empty());
        assert!(sent(&mut t.wire2).is_empty());
        let got = incoming(&t.fake);
        assert_eq!(got.len(), 1, "angezeigt");
        assert_eq!(got[0].port, 2);
    }

    #[tokio::test(start_paused = true)]
    async fn no_ack_while_restoring() {
        let mut t = tx_engine();
        t.e.aprs_start();
        t.e.set_restoring(true).unwrap();
        rx(
            &mut t.e,
            P1,
            &aprs_frame("OE2ABC", &[], ":OE2WAO   :Hallo{1"),
        );
        assert!(sent(&mut t.wire1).is_empty());
        // Auch keine Nachricht und keine Bake.
        send(&mut t.e, "OE2ABC", "Hallo");
        run_in(&mut t.e, 120_000).await;
        assert!(sent(&mut t.wire1).is_empty());
        t.e.set_restoring(false).unwrap();
        run_in(&mut t.e, 5_000).await;
        assert_eq!(sent_msgs(&mut t.wire1).len(), 1);
    }

    #[tokio::test(start_paused = true)]
    async fn no_ack_for_other_ssid() {
        let mut t = tx_engine();
        t.e.aprs_start();
        rx(
            &mut t.e,
            P1,
            &aprs_frame("OE2ABC", &[], ":OE2WAO-5 :Hallo{1"),
        );
        assert!(sent(&mut t.wire1).is_empty());
        let got = incoming(&t.fake);
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].own_call, "OE2WAO-5");
        assert_eq!(got[0].peer, "OE2ABC");
        // An eine fremde Station: weder gespeichert noch bestätigt.
        rx(
            &mut t.e,
            P1,
            &aprs_frame("OE2ABC", &[], ":OE2XYZ   :Hallo{2"),
        );
        rx(
            &mut t.e,
            P1,
            &aprs_frame("OE2ABC", &[], ":OE2WAOX  :Hallo{3"),
        );
        assert!(sent(&mut t.wire1).is_empty());
        assert_eq!(incoming(&t.fake).len(), 1);
    }

    #[tokio::test(start_paused = true)]
    async fn bulletin_stored_not_acked() {
        let mut t = tx_engine();
        t.e.aprs_start();
        let info = ":BLN1     :Treffen heute 19 Uhr";
        rx(&mut t.e, P1, &aprs_frame("OE2XZR", &[], info));
        assert!(sent(&mut t.wire1).is_empty());
        let got = incoming(&t.fake);
        assert_eq!(got.len(), 1);
        assert!(got[0].bulletin);
        assert_eq!(got[0].peer, "BLN1/OE2XZR");
        assert_eq!(got[0].own_call, "OE2WAO");
        assert_eq!(got[0].text, "Treffen heute 19 Uhr");
        assert_eq!(got[0].done_ms, Some(got[0].created_ms), "zuletzt gehört");
        // Wiederholte Aussendung: nicht noch einmal gespeichert, nur „zuletzt
        // gehört“ rückt nach; Anlagezeit und „gelesen“ bleiben.
        t.fake.msgs.lock().unwrap()[0].read = true;
        tokio::time::advance(Duration::from_secs(600)).await;
        rx(&mut t.e, P1, &aprs_frame("OE2XZR", &[], info));
        let again = incoming(&t.fake);
        assert_eq!(again.len(), 1);
        assert_eq!(again[0].created_ms, got[0].created_ms);
        assert_eq!(again[0].done_ms, Some(got[0].created_ms + 600_000));
        assert!(again[0].read);
        // Einmal am Tag wiederholt (etwas über 24 h): immer noch dieselbe.
        tokio::time::advance(Duration::from_secs(24 * 3600 + 300)).await;
        rx(&mut t.e, P1, &aprs_frame("OE2XZR", &[], info));
        assert_eq!(incoming(&t.fake).len(), 1);
        // Gleiche Nummer, anderer Absender; Ankündigung BLNa ebenso.
        rx(&mut t.e, P1, &aprs_frame("OE5XYZ", &[], info));
        rx(
            &mut t.e,
            P1,
            &aprs_frame("OE5XYZ", &[], ":BLNa     :Fieldday"),
        );
        let peers: Vec<String> = incoming(&t.fake).into_iter().map(|r| r.peer).collect();
        assert_eq!(peers, ["BLN1/OE2XZR", "BLN1/OE5XYZ", "BLNa/OE5XYZ"]);
        // Wetterwarnung im US-Format: gespeichert unter ihrer Adresse.
        rx(
            &mut t.e,
            P1,
            &aprs_frame("OE5XYZ", &[], ":NWS-WARN :Sturm,{S9JbA"),
        );
        let last = incoming(&t.fake).pop().unwrap();
        assert_eq!(
            (last.peer.as_str(), last.text.as_str()),
            ("NWS-WARN/OE5XYZ", "Sturm,")
        );
        assert!(last.bulletin);
        assert!(sent(&mut t.wire1).is_empty());
    }

    /// `tx_engine` mit NET an (Ersatz-Client), gestartet; `verified`: vom
    /// Server bestätigt. Die Anmeldebake ist abgeholt.
    fn net_engine(verified: bool) -> (Tx, Spawned) {
        let mut t = tx_engine();
        t.e.settings.aprs.net_enabled = true;
        let spawned = fake_net(&mut t.e);
        t.e.aprs_start();
        net_up(&mut t.e, verified);
        net_lines(&spawned, 0);
        (t, spawned)
    }

    /// Nur Nachrichtenzeilen über NET (keine Bake).
    fn net_msgs(spawned: &Spawned) -> Vec<String> {
        net_lines(spawned, 0)
            .into_iter()
            .filter(|s| s.contains("::"))
            .collect()
    }

    /// Station `call` vor `ago_ms` über Funk (Port 1) gehört.
    fn heard_rf(e: &mut Engine, call: &str, ago_ms: i64) {
        let pkt = hamterm_aprs::parse(call, "APRS", &[], pos_info("48.10").as_bytes());
        let now = chrono::Utc::now().timestamp_millis();
        e.aprs.table.apply(&pkt, P1.0, now - ago_ms);
    }

    fn net_line(s: &str) -> NetEvent {
        NetEvent::Line(s.as_bytes().to_vec())
    }

    #[tokio::test(start_paused = true)]
    async fn auto_uses_rf_when_heard_on_rf() {
        let (mut t, spawned) = net_engine(true);
        heard_rf(&mut t.e, "OE5XYZ-9", 10 * 60_000);
        let row = send(&mut t.e, "OE5XYZ-9", "text");
        msg_events(&mut t.ev);
        run_in(&mut t.e, 0).await;
        let nr = row.number.unwrap();
        assert_eq!(
            sent_msgs(&mut t.wire1),
            [format!("OE2WAO>APHMTM,WIDE2-1::OE5XYZ-9 :text{{{nr}}}")]
        );
        assert!(net_msgs(&spawned).is_empty());
        let s = stored(&t.fake, row.id);
        assert_eq!((s.port, s.tries), (1, 1));
        assert_eq!(msg_events(&mut t.ev).last(), Some(&s));
    }

    #[tokio::test(start_paused = true)]
    async fn auto_uses_net_for_net_only_or_unknown() {
        let (mut t, spawned) = net_engine(true);
        // Nur über NET bekannt, über Funk zu lange her, unbekannt.
        let net = hamterm_aprs::parse("OE5XYZ-9", "APRS", &[], pos_info("48.10").as_bytes());
        let now = chrono::Utc::now().timestamp_millis();
        t.e.aprs.table.apply(&net, NET_PORT, now - 60_000);
        heard_rf(
            &mut t.e,
            "OE5OLD",
            hamterm_aprs::stations::RF_PREFERRED_MS + 60_000,
        );
        for (i, to) in ["OE5XYZ-9", "OE5OLD", "OE5NEW"].into_iter().enumerate() {
            let row = send(&mut t.e, to, "text");
            msg_events(&mut t.ev);
            run_in(&mut t.e, if i == 0 { 0 } else { 10_000 }).await;
            let nr = row.number.unwrap();
            assert_eq!(
                net_msgs(&spawned),
                [format!("OE2WAO>APHMTM,TCPIP*::{to:<9}:text{{{nr}}}\r\n")],
                "{to}"
            );
            assert!(sent_msgs(&mut t.wire1).is_empty(), "{to}");
            let s = stored(&t.fake, row.id);
            assert_eq!(s.port, NET_PORT, "{to}");
            assert_eq!(msg_events(&mut t.ev).last(), Some(&s));
            // Wiederholungen stören den nächsten Durchgang nicht.
            t.e.aprs_msg_action(row.id, AprsMsgAction::Discard).unwrap();
        }
    }

    #[tokio::test(start_paused = true)]
    async fn auto_falls_back_to_rf_when_net_unverified() {
        let (mut t, spawned) = net_engine(false);
        let row = send(&mut t.e, "OE5NEW", "text");
        run_in(&mut t.e, 0).await;
        assert_eq!(sent_msgs(&mut t.wire1).len(), 1);
        assert!(net_msgs(&spawned).is_empty());
        assert_eq!(stored(&t.fake, row.id).port, 1);
        // Umgekehrt: über Funk gehört, Funkport nicht bereit → NET.
        let (mut t, spawned) = net_engine(true);
        heard_rf(&mut t.e, "OE5XYZ-9", 60_000);
        t.e.ports.get_mut(&P1).unwrap().up = false;
        let row = send(&mut t.e, "OE5XYZ-9", "text");
        run_in(&mut t.e, 0).await;
        assert!(sent_msgs(&mut t.wire1).is_empty());
        assert_eq!(net_msgs(&spawned).len(), 1);
        assert_eq!(stored(&t.fake, row.id).port, NET_PORT);
    }

    #[tokio::test(start_paused = true)]
    async fn fixed_net_waits_when_not_ready() {
        let (mut t, spawned) = net_engine(false);
        heard_rf(&mut t.e, "OE5XYZ-9", 60_000);
        assert_eq!(
            t.e.aprs_set_route("oe5xyz-9", AprsRoute::Net),
            Ok(CommandReply::None)
        );
        assert_eq!(
            t.e.aprs_routes(),
            Ok(CommandReply::AprsRoutes(vec![(
                "OE5XYZ-9".into(),
                AprsRoute::Net
            )]))
        );
        let row = send(&mut t.e, "OE5XYZ-9", "text");
        let start = t.e.now_ms();
        run_to(&mut t.e, start).await;
        assert!(sent_msgs(&mut t.wire1).is_empty());
        assert!(net_msgs(&spawned).is_empty());
        assert_eq!(stored(&t.fake, row.id).tries, 0, "kein Versuch verbraucht");
        assert_eq!(t.e.aprs_msgs_deadline(), Some(start + BLOCKED_RETRY_MS));
        // Ein anderes Gespräch (Automatik, Funk) hält sie nicht auf.
        let other = send(&mut t.e, "OE2ABC", "frei");
        run_to(&mut t.e, start + BLOCKED_RETRY_MS).await;
        let out = sent_msgs(&mut t.wire1);
        assert_eq!(out.len(), 1);
        assert!(out[0].contains("OE2ABC"), "{out:?}");
        assert_eq!(stored(&t.fake, other.id).port, 1);
        assert_eq!(stored(&t.fake, row.id).tries, 0);
        // NET bestätigt: jetzt geht sie über NET (obwohl über Funk gehört).
        net_up(&mut t.e, true);
        net_lines(&spawned, 0);
        run_to(&mut t.e, start + BLOCKED_RETRY_MS + 10_000).await;
        assert_eq!(net_msgs(&spawned).len(), 1);
        assert!(sent_msgs(&mut t.wire1).is_empty());
        let s = stored(&t.fake, row.id);
        assert_eq!((s.port, s.tries), (NET_PORT, 1));
        // Zurück auf Automatik: die Zeile verschwindet.
        t.e.aprs_set_route("OE5XYZ-9", AprsRoute::Auto).unwrap();
        assert_eq!(t.e.aprs_routes(), Ok(CommandReply::AprsRoutes(vec![])));
    }

    #[tokio::test(start_paused = true)]
    async fn fixed_rf_waits_when_port_down() {
        let (mut t, spawned) = net_engine(true);
        t.e.aprs_set_route("OE5NEW", AprsRoute::Rf).unwrap();
        t.e.ports.get_mut(&P1).unwrap().up = false;
        let row = send(&mut t.e, "OE5NEW", "text");
        run_in(&mut t.e, 0).await;
        assert!(net_msgs(&spawned).is_empty());
        assert_eq!(stored(&t.fake, row.id).tries, 0);
        t.e.ports.get_mut(&P1).unwrap().up = true;
        run_in(&mut t.e, BLOCKED_RETRY_MS).await;
        assert_eq!(sent_msgs(&mut t.wire1).len(), 1);
        assert_eq!(stored(&t.fake, row.id).port, 1);
    }

    #[tokio::test(start_paused = true)]
    async fn net_only_setup_sends_over_net() {
        // Ohne Funk-Sendeport (nur NET): Automatik geht über NET, ohne NET
        // wartet die Nachricht.
        let mut t = tx_engine();
        t.e.settings.aprs.tx_ports.clear();
        t.e.settings.aprs.net_enabled = true;
        let spawned = fake_net(&mut t.e);
        t.e.aprs_start();
        let row = send(&mut t.e, "OE2ABC", "text");
        run_in(&mut t.e, 0).await;
        assert_eq!(stored(&t.fake, row.id).tries, 0);
        net_up(&mut t.e, true);
        net_lines(&spawned, 0);
        run_in(&mut t.e, BLOCKED_RETRY_MS).await;
        assert_eq!(net_msgs(&spawned).len(), 1);
        assert_eq!(stored(&t.fake, row.id).port, NET_PORT);
    }

    #[tokio::test(start_paused = true)]
    async fn rf_way_uses_all_ready_tx_ports() {
        let mut t = tx_engine();
        t.e.settings.aprs.tx_ports = vec![P1.0, P2.0];
        t.e.aprs_start();
        let row = send(&mut t.e, "OE2ABC", "text");
        run_in(&mut t.e, 0).await;
        assert_eq!(sent_msgs(&mut t.wire1).len(), 1);
        assert_eq!(sent_msgs(&mut t.wire2).len(), 1);
        assert_eq!(stored(&t.fake, row.id).port, 1, "erster Port");
        // Port 1 nicht bereit: nur Port 2, der dann als Weg gilt.
        t.e.ports.get_mut(&P1).unwrap().up = false;
        run_in(&mut t.e, 15_000).await;
        assert!(sent_msgs(&mut t.wire1).is_empty());
        assert_eq!(sent_msgs(&mut t.wire2).len(), 1);
        assert_eq!(stored(&t.fake, row.id).port, 2);
    }

    #[tokio::test(start_paused = true)]
    async fn delete_peer_removes_route_any_case() {
        let (mut t, _spawned) = net_engine(true);
        t.e.aprs_set_route("OE5XYZ-9", AprsRoute::Net).unwrap();
        t.e.aprs_delete_peer("OE2WAO", "oe5xyz-9").unwrap();
        assert!(t.fake.routes.lock().unwrap().is_empty());
        assert_eq!(t.e.aprs_routes(), Ok(CommandReply::AprsRoutes(vec![])));
    }

    #[tokio::test(start_paused = true)]
    async fn way_redetermined_on_retry() {
        let (mut t, spawned) = net_engine(true);
        let row = send(&mut t.e, "OE5XYZ-9", "text");
        run_in(&mut t.e, 0).await;
        assert_eq!(net_msgs(&spawned).len(), 1);
        assert_eq!(stored(&t.fake, row.id).port, NET_PORT);
        // Die Station taucht auf Funk auf: zweiter Versuch über Funk.
        rx(
            &mut t.e,
            P1,
            &aprs_frame("OE5XYZ-9", &[], &pos_info("48.10")),
        );
        run_in(&mut t.e, 10_000).await;
        assert_eq!(sent_msgs(&mut t.wire1).len(), 1);
        assert!(net_msgs(&spawned).is_empty());
        let s = stored(&t.fake, row.id);
        assert_eq!((s.port, s.tries), (1, 2));
    }

    #[tokio::test(start_paused = true)]
    async fn ack_on_receiving_way() {
        let (mut t, spawned) = net_engine(true);
        feed(
            &mut t.e,
            net_line("OE5XYZ-9>APRS,TCPIP*,qAC,T2TEST::OE2WAO   :Hallo{7"),
        );
        assert_eq!(
            net_lines(&spawned, 0),
            ["OE2WAO>APHMTM,TCPIP*::OE5XYZ-9 :ack7\r\n"]
        );
        assert!(sent(&mut t.wire1).is_empty());
        let got = incoming(&t.fake);
        assert_eq!(got.len(), 1);
        assert_eq!((got[0].peer.as_str(), got[0].port), ("OE5XYZ-9", NET_PORT));
        // Über Funkport 1: ack auf Port 1, nicht über NET.
        rx(
            &mut t.e,
            P1,
            &aprs_frame("OE2ABC", &[], ":OE2WAO   :Servus{8"),
        );
        assert_eq!(
            sent(&mut t.wire1),
            ["OE2WAO>APHMTM,WIDE2-1::OE2ABC   :ack8"]
        );
        assert!(net_lines(&spawned, 0).is_empty());
        // NET nicht bestätigt: kein ack über NET (und nicht über Funk).
        let (mut t, spawned) = net_engine(false);
        feed(
            &mut t.e,
            net_line("OE5XYZ-9>APRS,TCPIP*,qAC,T2TEST::OE2WAO   :Hallo{9"),
        );
        assert!(net_lines(&spawned, 0).is_empty());
        assert!(sent(&mut t.wire1).is_empty());
        assert_eq!(incoming(&t.fake).len(), 1);
    }

    #[tokio::test(start_paused = true)]
    async fn net_ack_accepted_for_rf_message() {
        let (mut t, _spawned) = net_engine(false);
        let row = send(&mut t.e, "OE5XYZ-9", "text");
        run_in(&mut t.e, 0).await;
        assert_eq!(sent_msgs(&mut t.wire1).len(), 1);
        assert_eq!(stored(&t.fake, row.id).port, 1);
        let nr = row.number.unwrap();
        feed(
            &mut t.e,
            net_line(&format!(
                "OE5XYZ-9>APRS,TCPIP*,qAC,T2TEST::OE2WAO   :ack{nr}"
            )),
        );
        assert_eq!(stored(&t.fake, row.id).state, Some(OutState::Acked));
    }

    /// Wie OE5DXL (aprsmap) über NET: `ackWB}` im Reply-Ack-Format bestätigt,
    /// und es landet nicht als Textnachricht im Posteingang.
    #[tokio::test(start_paused = true)]
    async fn net_reply_ack_format_accepted() {
        let (mut t, _spawned) = net_engine(false);
        let row = send(&mut t.e, "OE5XYZ-9", "text");
        run_in(&mut t.e, 0).await;
        let nr = row.number.unwrap();
        feed(
            &mut t.e,
            net_line(&format!(
                "OE5XYZ-9>APLM01,TCPIP*,qAC,T2TEST::OE2WAO   :ack{nr}}}"
            )),
        );
        assert_eq!(stored(&t.fake, row.id).state, Some(OutState::Acked));
        let msgs = t.fake.msgs.lock().unwrap();
        assert!(msgs.iter().all(|m| m.outgoing), "{msgs:?}");
    }

    #[tokio::test(start_paused = true)]
    async fn queue_resumes_after_restart() {
        let mut t = tx_engine();
        let clock = t.e.aprs_clock();
        let row = |id: i64, own: &str, state: OutState, tries: u8, last: Option<i64>| AprsMsgRow {
            id,
            own_call: own.into(),
            peer: format!("OE2AB{id}"),
            outgoing: true,
            text: format!("Text {id}"),
            number: Some(format!("0{id}")),
            state: Some(state),
            tries,
            created_ms: clock - 60_000,
            last_tx_ms: last,
            done_ms: None,
            port: 0,
            read: true,
            bulletin: false,
        };
        t.fake.msgs.lock().unwrap().extend([
            row(1, "OE2WAO", OutState::Waiting, 1, Some(clock - 20_000)),
            row(2, "OE2WAO", OutState::Paused, 1, Some(clock - 20_000)),
            row(3, "OE2WAO-7", OutState::Queued, 0, None),
            row(4, "OE2WAO", OutState::Acked, 1, Some(clock - 20_000)),
        ]);
        t.e.aprs_start();
        let now = t.e.now_ms();
        assert_eq!(t.e.aprs_msgs_deadline(), Some(now), "sofort fällig");
        run_to(&mut t.e, now).await;
        assert_eq!(
            sent_msgs(&mut t.wire1),
            ["OE2WAO>APHMTM,WIDE2-1::OE2AB1   :Text 1{01}"]
        );
        let s = stored(&t.fake, 1);
        assert_eq!((s.state, s.tries), (Some(OutState::Waiting), 2));
        // Nächster Versuch 30 s nach dem zweiten.
        assert_eq!(t.e.aprs_msgs_deadline(), Some(now + 30_000));
        run_to(&mut t.e, now + 3_600_000).await;
        let out = sent_msgs(&mut t.wire1);
        assert!(out.iter().all(|s| s.contains("OE2AB1")), "{out:?}");
        assert_eq!(stored(&t.fake, 2).state, Some(OutState::Paused));
        assert_eq!(stored(&t.fake, 3).tries, 0);
    }
}
