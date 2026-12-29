//! Eigene APRS-Objekte und Items: setzen, wiederholen, verschieben, löschen.
//!
//! Beenden sendet die Löschmeldung `KILLS` Mal im Abstand von `KILL_GAP_MS`,
//! damit das Objekt auch bei Stationen verschwindet, die eine verpassen. Das
//! läuft auch nach einem Neustart weiter, der Nutzer hat es ja verlangt.
//! Alles andere ist nach einem Neustart (oder Aus- und Einschalten von APRS)
//! angehalten, bis er zustimmt: Der Sammelplatz kann längst woanders sein.
//! Ist kein Weg bereit, wartet die Aussendung, statt auszufallen.
//!
//! Namen gelten in APRS weltweit: Ein gleichnamiges Objekt einer anderen
//! Station würde überschrieben. Bekannte fremde Namen sind deshalb gesperrt.

use hamterm_aprs::object::{compose, info, ObjectOut, ObjectProblem, ObjectText};
use hamterm_aprs::stations::{StationKind, NET_PORT, OBJECT_KEY_PREFIX};
use hamterm_aprs::Position;
use hamterm_transport::PortId;
use serde::{Deserialize, Serialize};

use super::state::{Engine, MSG_RESTORING};
use super::{BulletinAction, BulletinWay, CommandReply, Event};

/// Wie oft und wie lange.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ObjectRepeat {
    Once,
    /// Alle 10 Minuten, 4 Stunden lang.
    Min10,
    /// Alle 30 Minuten, 24 Stunden lang.
    Min30,
    /// Alle 30 Minuten, bis der Nutzer es beendet.
    Always,
}

impl ObjectRepeat {
    fn every_ms(self) -> Option<i64> {
        match self {
            ObjectRepeat::Once => None,
            ObjectRepeat::Min10 => Some(10 * MINUTE_MS),
            ObjectRepeat::Min30 | ObjectRepeat::Always => Some(30 * MINUTE_MS),
        }
    }

    /// Laufzeit; bei einmaligem Senden: so lange wird auf einen Weg gewartet.
    fn span_ms(self) -> Option<i64> {
        match self {
            ObjectRepeat::Once | ObjectRepeat::Min10 => Some(4 * 60 * MINUTE_MS),
            ObjectRepeat::Min30 => Some(DAY_MS),
            ObjectRepeat::Always => None,
        }
    }
}

/// Was der Nutzer im Formular eingibt.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ObjectSpec {
    pub content: ObjectText,
    pub repeat: ObjectRepeat,
    pub way: BulletinWay,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ObjectState {
    Running,
    /// Wartet auf Zustimmung (Neustart).
    Held,
    /// Löschmeldungen gehen noch hinaus.
    Ending,
    /// Laufzeit abgelaufen; bei anderen Stationen kann es noch stehen.
    Done,
}

/// Ein eigenes Objekt (Ablage und Anzeige).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct OwnObject {
    pub id: i64,
    pub own_call: String,
    pub spec: ObjectSpec,
    /// Name und Text, wie sie hinausgehen.
    pub name: String,
    pub text: String,
    pub state: ObjectState,
    pub created_ms: i64,
    /// `None`: bis der Nutzer es beendet.
    pub until_ms: Option<i64>,
    pub next_ms: i64,
    pub last_ms: Option<i64>,
    /// Wege der letzten Aussendung.
    pub sent_rf: bool,
    pub sent_net: bool,
    /// Fällig, aber kein Weg bereit.
    pub waiting: bool,
    /// Noch ausstehende Löschmeldungen (nur bei `Ending`).
    pub kills: u8,
}

/// Aussendung fürs Logbuch: gesetzt bzw. geändert oder gelöscht.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ObjectSent {
    pub local: String,
    pub name: String,
    pub text: String,
    pub pos: Position,
    pub removed: bool,
    /// Erster Funkport, sonst `NET_PORT`.
    pub port: u32,
    /// Namen aller Wege.
    pub port_name: String,
    pub time_ms: i64,
}

/// Vorschau: Infofeld mit der jetzigen Uhrzeit.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ObjectPreview {
    pub info: String,
    pub cut: bool,
}

/// Laufzeitzustand der eigenen Objekte.
#[derive(Default)]
pub(super) struct AprsObjectRun {
    call: Option<String>,
    items: Vec<OwnObject>,
}

const MINUTE_MS: i64 = 60_000;
const DAY_MS: i64 = 24 * 60 * MINUTE_MS;
/// Abstand zwischen zwei eigenen Objekten, damit der Kanal frei wird (ms).
const GAP_MS: i64 = 5_000;
/// Kein Weg bereit: so lange bis zum nächsten Versuch warten (ms).
const BLOCKED_RETRY_MS: i64 = 5_000;
/// „Jetzt senden“ höchstens so oft (ms).
const NOW_GAP_MS: i64 = 30_000;
const KILLS: u8 = 3;
/// Über der Doppelerkennung von Digis und NET (30 s).
const KILL_GAP_MS: i64 = MINUTE_MS;
/// Beendete bleiben so lange in der Liste, Löschmeldungen warten so lange.
const KEEP_MS: i64 = DAY_MS;

fn problem_text(p: ObjectProblem) -> String {
    match p {
        ObjectProblem::Name => "Name des Objekts fehlt oder ist zu lang",
        ObjectProblem::NameShort => "Name eines Items braucht mindestens 3 Zeichen",
        ObjectProblem::Symbol => "Symbol des Objekts ungültig",
        ObjectProblem::Position => "Position des Objekts fehlt",
    }
    .into()
}

/// Tag, Stunde und Minute in UTC, wie ein Objekt sie nennt.
fn stamp(clock: i64) -> String {
    chrono::DateTime::from_timestamp_millis(clock)
        .unwrap_or_default()
        .format("%d%H%M")
        .to_string()
}

pub fn object_preview(content: &ObjectText) -> Result<ObjectPreview, ObjectProblem> {
    let o = compose(content)?;
    Ok(ObjectPreview {
        info: info(&o, true, &stamp(super::aprs::wall_now())),
        cut: o.cut,
    })
}

fn outdated(o: &OwnObject, clock: i64) -> bool {
    match o.state {
        ObjectState::Done => clock > o.last_ms.or(o.until_ms).unwrap_or(o.created_ms) + KEEP_MS,
        ObjectState::Ending => o.until_ms.is_some_and(|u| clock > u),
        ObjectState::Running | ObjectState::Held => false,
    }
}

impl Engine {
    /// Liste an Schalter und Rufzeichen anpassen. Geladenes läuft nie von
    /// selbst weiter, nur begonnenes Löschen.
    pub(super) fn aprs_objects_reload(&mut self) {
        let call = if self.settings.aprs.enabled {
            self.aprs_own_call()
        } else {
            None
        };
        if call == self.aprs.objects.call {
            return;
        }
        let clock = self.aprs_clock();
        let rows = match (&call, &self.aprs.store) {
            (Some(c), Some(st)) => st.own_objects(c),
            _ => Ok(Vec::new()),
        };
        let mut items = self.aprs_store_result(rows).unwrap_or_default();
        let mut changed = Vec::new();
        for o in &mut items {
            o.waiting = false;
            let state = match o.state {
                ObjectState::Running | ObjectState::Held => {
                    if o.until_ms.is_some_and(|u| clock >= u) {
                        ObjectState::Done
                    } else {
                        ObjectState::Held
                    }
                }
                s => s,
            };
            if state != o.state {
                o.state = state;
                changed.push(o.clone());
            }
        }
        self.aprs.objects = AprsObjectRun { call, items };
        for o in &changed {
            self.aprs_object_save(o);
        }
        self.aprs_objects_purge();
        self.aprs_objects_emit();
    }

    fn aprs_object_save(&mut self, o: &OwnObject) {
        let res = match &self.aprs.store {
            Some(st) => st.own_object_save(o).map(|_| ()),
            None => Ok(()),
        };
        self.aprs_store_result(res);
    }

    /// Eigene Objekte für die Anzeige.
    pub(super) fn aprs_objects_own(&self) -> Vec<OwnObject> {
        self.aprs.objects.items.clone()
    }

    fn aprs_objects_emit(&self) {
        self.emit(Event::AprsObjects {
            list: self.aprs_objects_own(),
        });
    }

    fn aprs_object_remove(&mut self, id: i64) {
        self.aprs.objects.items.retain(|o| o.id != id);
        let res = match &self.aprs.store {
            Some(st) => st.own_object_delete(id),
            None => Ok(()),
        };
        self.aprs_store_result(res);
        self.aprs_objects_emit();
    }

    /// Beendetes und aufgegebenes Löschen nach einem Tag aus der Liste nehmen.
    pub(super) fn aprs_objects_purge(&mut self) {
        let clock = self.aprs_clock();
        let items = &self.aprs.objects.items;
        let old: Vec<i64> = items
            .iter()
            .filter(|o| outdated(o, clock))
            .map(|o| o.id)
            .collect();
        for id in old {
            self.aprs_object_remove(id);
        }
    }

    fn aprs_object_next(&self) -> Option<&OwnObject> {
        let items = &self.aprs.objects.items;
        items
            .iter()
            .filter(|o| matches!(o.state, ObjectState::Running | ObjectState::Ending))
            .min_by_key(|o| o.next_ms)
    }

    pub(super) fn aprs_objects_deadline(&self) -> Option<u64> {
        let next = self.aprs_object_next()?.next_ms;
        self.aprs_setup().ok()?;
        Some(self.aprs_mono(next))
    }

    /// Das am längsten fällige Objekt senden, weitere folgen im Abstand.
    pub(super) fn aprs_objects_tick(&mut self, now: u64) {
        if !self.aprs_objects_deadline().is_some_and(|d| d <= now) {
            return;
        }
        let clock = self.aprs_clock();
        let Some(id) = self.aprs_object_next().map(|o| o.id) else {
            return;
        };
        let mut items = std::mem::take(&mut self.aprs.objects.items);
        let mut gone = false;
        for o in &mut items {
            let before = o.clone();
            if o.id == id {
                gone = !self.aprs_object_step(o, clock);
            } else if matches!(o.state, ObjectState::Running | ObjectState::Ending) {
                o.next_ms = o.next_ms.max(clock + GAP_MS);
            }
            if *o != before {
                self.aprs_object_save(o);
            }
        }
        self.aprs.objects.items = items;
        if gone {
            self.aprs_object_remove(id);
        } else {
            self.aprs_objects_emit();
        }
    }

    /// `o` senden bzw. warten oder beenden; `false`: fertig gelöscht.
    fn aprs_object_step(&mut self, o: &mut OwnObject, clock: i64) -> bool {
        let ending = o.state == ObjectState::Ending;
        if o.until_ms.is_some_and(|u| clock >= u) {
            o.state = ObjectState::Done;
            o.waiting = false;
            return !ending;
        }
        let (Ok(tx), Ok(out)) = (self.aprs_setup(), compose(&o.spec.content)) else {
            o.next_ms = clock + BLOCKED_RETRY_MS;
            return true;
        };
        let line = info(&out, !ending, &stamp(clock));
        let rf = if o.spec.way == BulletinWay::Net {
            Vec::new()
        } else {
            self.aprs_transmit(&tx, &tx.ports, &line)
        };
        let net =
            o.spec.way != BulletinWay::Rf && self.aprs_transmit_net_as(&tx, &line, rf.is_empty());
        if rf.is_empty() && !net {
            o.waiting = true;
            o.next_ms = clock + BLOCKED_RETRY_MS;
            return true;
        }
        o.waiting = false;
        o.sent_rf = !rf.is_empty();
        o.sent_net = net;
        if o.last_ms.is_none() || (ending && o.kills == KILLS) {
            self.aprs_object_log(o, &out, &rf, net, clock);
        }
        o.last_ms = Some(clock);
        if ending {
            o.kills = o.kills.saturating_sub(1);
            o.next_ms = clock + KILL_GAP_MS;
            return o.kills > 0;
        }
        match o.spec.repeat.every_ms().map(|e| clock + e) {
            Some(n) if o.until_ms.is_none_or(|u| n < u) => o.next_ms = n,
            _ => o.state = ObjectState::Done,
        }
        true
    }

    fn aprs_object_log(&self, o: &OwnObject, out: &ObjectOut, rf: &[u32], net: bool, clock: i64) {
        let mut names: Vec<String> = rf
            .iter()
            .filter_map(|p| self.ports.get(&PortId(*p)))
            .map(|p| p.cfg.name.clone())
            .collect();
        if net {
            names.push("NET".into());
        }
        self.emit(Event::AprsObjectSent {
            sent: ObjectSent {
                local: o.own_call.clone(),
                name: out.name.clone(),
                text: out.text.clone(),
                pos: out.pos,
                removed: o.state == ObjectState::Ending,
                port: rf.first().copied().unwrap_or(NET_PORT),
                port_name: names.join(" + "),
                time_ms: clock,
            },
        });
    }

    /// Andere Station, die diesen Namen gerade verwendet: als Objekt oder als
    /// Rufzeichen. Eigene mit anderer SSID zählen nicht.
    fn aprs_object_foreign(&self, name: &str) -> Option<String> {
        let base = |c: &str| c.split('-').next().unwrap_or(c).to_string();
        let own = base(&self.aprs_own_call()?);
        let by_name = self.aprs.table.get(&format!("{OBJECT_KEY_PREFIX}{name}"));
        [by_name, self.aprs.table.get(name)]
            .into_iter()
            .flatten()
            .map(|s| match &s.kind {
                StationKind::Object { from } | StationKind::Item { from } => from.clone(),
                StationKind::Station => s.name.clone(),
            })
            .find(|c| base(c) != own)
    }

    fn aprs_object_check_name(&self, name: &str) -> Result<(), String> {
        match self.aprs_object_foreign(name) {
            Some(by) => Err(format!("Name {name} gehört schon zu {by}")),
            None => Ok(()),
        }
    }

    /// `Command::AprsObjectSend`: neues Objekt bzw. neuer Inhalt für
    /// `replace`; die erste Aussendung folgt sofort.
    pub(super) fn aprs_object_send(
        &mut self,
        spec: ObjectSpec,
        replace: Option<i64>,
    ) -> Result<CommandReply, String> {
        let tx = self.aprs_ready()?;
        if self.restoring {
            return Err(MSG_RESTORING.into());
        }
        let out = compose(&spec.content).map_err(problem_text)?;
        if spec.way != BulletinWay::Net && tx.ports.is_empty() {
            return Err("Kein Port mit „APRS senden“ eingerichtet".into());
        }
        if spec.way != BulletinWay::Rf && !self.settings.aprs.net_enabled {
            return Err("NET ist ausgeschaltet".into());
        }
        self.aprs_objects_reload();
        self.aprs_object_check_name(&out.name)?;
        let items = &self.aprs.objects.items;
        if let Some(id) = replace {
            // Unter neuem Namen bliebe das alte bei den anderen stehen.
            let same = |o: &OwnObject| o.name == out.name && o.spec.content.kind == out.kind;
            if !items.iter().any(|o| o.id == id && same(o)) {
                return Err("Objekt nicht gefunden".into());
            }
        }
        // Beendetes gleichen Namens löst das neue ab.
        let mut old = Vec::new();
        for o in items.iter().filter(|o| o.name == out.name) {
            if Some(o.id) == replace {
                continue;
            }
            if o.state != ObjectState::Done {
                return Err(format!("Dein Objekt {} läuft noch", o.name));
            }
            old.push(o.id);
        }
        let clock = self.aprs_clock();
        let mut o = OwnObject {
            id: replace.unwrap_or(0),
            own_call: tx.from.to_string(),
            name: out.name,
            text: out.text,
            state: ObjectState::Running,
            created_ms: clock,
            until_ms: spec.repeat.span_ms().map(|s| clock + s),
            next_ms: clock,
            last_ms: None,
            sent_rf: false,
            sent_net: false,
            waiting: false,
            kills: 0,
            spec,
        };
        // Ohne Ablage ginge es nach einem Neustart unbemerkt verloren.
        let Some(store) = &self.aprs.store else {
            return Err("APRS-Ablage nicht verfügbar".into());
        };
        o.id = store.own_object_save(&o)?;
        for id in old {
            self.aprs_object_remove(id);
        }
        let items = &mut self.aprs.objects.items;
        match items.iter_mut().find(|x| x.id == o.id) {
            Some(x) => *x = o,
            None => items.push(o),
        }
        self.aprs_objects_emit();
        Ok(CommandReply::None)
    }

    /// `Command::AprsObjectAction`.
    pub(super) fn aprs_object_action(
        &mut self,
        id: i64,
        action: BulletinAction,
    ) -> Result<CommandReply, String> {
        let clock = self.aprs_clock();
        let items = &self.aprs.objects.items;
        let Some(mut o) = items.iter().find(|o| o.id == id).cloned() else {
            return Err("Objekt nicht gefunden".into());
        };
        match (action, o.state) {
            (BulletinAction::End, state) => {
                // Nie gesendet, schon beim Löschen oder inzwischen von einer
                // anderen Station übernommen: ohne (weitere) Löschmeldung.
                if o.last_ms.is_none()
                    || state == ObjectState::Ending
                    || self.aprs_object_foreign(&o.name).is_some()
                {
                    self.aprs_object_remove(id);
                    return Ok(CommandReply::None);
                }
                o.state = ObjectState::Ending;
                o.kills = KILLS;
                o.until_ms = Some(clock + KEEP_MS);
            }
            (BulletinAction::Now, ObjectState::Running) => {
                self.aprs_ready()?;
                if o.last_ms.is_some_and(|l| clock < l + NOW_GAP_MS) {
                    return Err("Objekt eben erst gesendet".into());
                }
            }
            (BulletinAction::Resume, ObjectState::Held) => {
                self.aprs_ready()?;
                self.aprs_object_check_name(&o.name)?;
                o.state = ObjectState::Running;
            }
            _ => return Err("Objekt läuft nicht".into()),
        }
        o.next_ms = clock;
        o.waiting = false;
        self.aprs_object_save(&o);
        if let Some(x) = self.aprs.objects.items.iter_mut().find(|x| x.id == id) {
            *x = o;
        }
        self.aprs_objects_emit();
        Ok(CommandReply::None)
    }

    /// Antwort auf `?APRSO`: Namen der laufenden Objekte, nur ganze.
    pub(super) fn aprs_objects_answer(&self) -> String {
        let mut text = String::from("Objects:");
        for o in &self.aprs.objects.items {
            let on_air = o.state == ObjectState::Running && o.last_ms.is_some();
            if on_air && text.len() + 1 + o.name.len() <= 67 {
                text.push(' ');
                text.push_str(&o.name);
            }
        }
        if text.ends_with(':') {
            text = "No objects".into();
        }
        text
    }
}

#[cfg(test)]
mod tests {
    use hamterm_aprs::object::ObjectKind;
    use tokio::sync::{broadcast, mpsc};

    use super::super::aprs::testkit::*;
    use super::*;

    const MIN: u64 = 60_000;

    fn spec(name: &str, repeat: ObjectRepeat) -> ObjectSpec {
        ObjectSpec {
            content: ObjectText {
                kind: ObjectKind::Object,
                name: name.into(),
                symbol: "\\?".into(),
                pos: Some(Position {
                    lat: 47.8,
                    lon: 13.0,
                }),
                text: "hier".into(),
                exercise: false,
            },
            repeat,
            way: BulletinWay::Rf,
        }
    }

    fn started() -> Tx {
        let mut t = tx_engine();
        t.e.aprs_start();
        t
    }

    fn send(e: &mut Engine, name: &str, repeat: ObjectRepeat) -> i64 {
        e.aprs_object_send(spec(name, repeat), None).unwrap();
        e.aprs_objects_own().last().unwrap().id
    }

    /// Gesendete Objekte als `NAME*` bzw. `NAME_` (gelöscht).
    fn out(wire: &mut mpsc::Receiver<Vec<u8>>) -> Vec<String> {
        sent(wire)
            .iter()
            .filter_map(|s| s.split_once(":;"))
            .map(|(_, r)| r[..10].replace(' ', ""))
            .collect()
    }

    async fn run_for(e: &mut Engine, ms: u64) {
        let until = e.now_ms() + ms;
        while let Some(d) = e.next_deadline().filter(|d| *d <= until) {
            run_to(e, d).await;
        }
        run_to(e, until).await;
    }

    fn state(e: &Engine, id: i64) -> Option<OwnObject> {
        e.aprs_objects_own().into_iter().find(|o| o.id == id)
    }

    fn logged(ev: &mut broadcast::Receiver<Event>) -> Vec<(String, bool)> {
        std::iter::from_fn(|| ev.try_recv().ok())
            .filter_map(|e| match e {
                Event::AprsObjectSent { sent } => Some((sent.name, sent.removed)),
                _ => None,
            })
            .collect()
    }

    /// Dieselbe Ablage in einer neuen Engine (Neustart).
    fn restarted(old: &Tx) -> Tx {
        let mut t = tx_engine();
        t.fake = old.fake.clone();
        t.e.aprs.store = Some(Box::new(old.fake.clone()));
        t.e.aprs_start();
        t
    }

    fn end(e: &mut Engine, id: i64) {
        e.aprs_object_action(id, BulletinAction::End).unwrap();
    }

    #[tokio::test(start_paused = true)]
    async fn repeats_then_stays_listed_until_deleted_everywhere() {
        let mut t = started();
        let id = send(&mut t.e, "PLATZ", ObjectRepeat::Min10);
        run_for(&mut t.e, 0).await;
        assert_eq!(out(&mut t.wire1), ["PLATZ*"]);
        assert!(t.e.aprs.table.get("obj:PLATZ").is_some(), "auf der Karte");
        run_for(&mut t.e, 5 * 60 * MIN).await;
        assert_eq!(out(&mut t.wire1).len(), 23, "24 in vier Stunden");
        assert_eq!(state(&t.e, id).unwrap().state, ObjectState::Done);
        end(&mut t.e, id);
        run_for(&mut t.e, 10 * MIN).await;
        assert_eq!(out(&mut t.wire1), ["PLATZ_"; 3]);
        assert!(state(&t.e, id).is_none() && t.fake.objects.lock().unwrap().is_empty());
        assert!(t.e.aprs.table.get("obj:PLATZ").is_none());
        let log = logged(&mut t.ev);
        assert_eq!(log, [("PLATZ".into(), false), ("PLATZ".into(), true)]);
    }

    #[tokio::test(start_paused = true)]
    async fn always_has_no_end_and_several_are_spaced() {
        let mut t = started();
        let id = send(&mut t.e, "RELAIS", ObjectRepeat::Always);
        send(&mut t.e, "WASSER", ObjectRepeat::Once);
        run_for(&mut t.e, 0).await;
        assert_eq!(out(&mut t.wire1), ["RELAIS*"]);
        run_for(&mut t.e, 5_000).await;
        assert_eq!(out(&mut t.wire1), ["WASSER*"]);
        run_for(&mut t.e, 48 * 60 * MIN).await;
        assert_eq!(out(&mut t.wire1).len(), 96);
        assert_eq!(state(&t.e, id).unwrap().state, ObjectState::Running);
    }

    #[tokio::test(start_paused = true)]
    async fn moving_keeps_the_name_and_replaces_at_once() {
        let mut t = started();
        let id = send(&mut t.e, "PLATZ", ObjectRepeat::Min10);
        run_for(&mut t.e, 0).await;
        out(&mut t.wire1);
        let mut s = spec("PLATZ", ObjectRepeat::Min10);
        s.content.pos.as_mut().unwrap().lat = 47.9;
        t.e.aprs_object_send(s.clone(), Some(id)).unwrap();
        run_for(&mut t.e, 0).await;
        let line = sent(&mut t.wire1).pop().unwrap();
        assert!(line.contains(";PLATZ    *") && line.contains("z4754.00N"));
        assert_eq!(t.e.aprs_objects_own().len(), 1);
        s.content.name = "ANDERS".into();
        assert!(t.e.aprs_object_send(s, Some(id)).is_err());
        let again =
            t.e.aprs_object_send(spec("PLATZ", ObjectRepeat::Once), None);
        assert_eq!(again.unwrap_err(), "Dein Objekt PLATZ läuft noch");
    }

    #[tokio::test(start_paused = true)]
    async fn names_of_other_stations_are_safe() {
        let mut t = started();
        rx(
            &mut t.e,
            P1,
            &aprs_frame("OE0XBB", &[], ";RELAIS   *291200z4748.10N/01302.69Er"),
        );
        let own =
            t.e.aprs_object_send(spec("relais", ObjectRepeat::Once), None);
        assert_eq!(own.unwrap_err(), "Name RELAIS gehört schon zu OE0XBB");
        let call =
            t.e.aprs_object_send(spec("OE0XBB", ObjectRepeat::Once), None);
        assert!(
            call.is_ok(),
            "nur als Absender bekannt, nicht auf der Karte"
        );
        // Übernimmt eine andere Station unseren Namen, löschen wir ihn nicht.
        let id = send(&mut t.e, "PLATZ", ObjectRepeat::Min10);
        run_for(&mut t.e, 10_000).await;
        out(&mut t.wire1);
        rx(
            &mut t.e,
            P1,
            &aprs_frame("OE0XBB", &[], ";PLATZ    *291200z4748.10N/01302.69Er"),
        );
        end(&mut t.e, id);
        run_for(&mut t.e, 9 * MIN).await;
        assert!(out(&mut t.wire1).is_empty() && state(&t.e, id).is_none());
    }

    #[tokio::test(start_paused = true)]
    async fn restart_asks_but_finishes_deleting() {
        let mut t = started();
        let id = send(&mut t.e, "PLATZ", ObjectRepeat::Always);
        let gone = send(&mut t.e, "ALT", ObjectRepeat::Min10);
        run_for(&mut t.e, 5_000).await;
        end(&mut t.e, gone);
        run_for(&mut t.e, 0).await;
        assert_eq!(out(&mut t.wire1), ["PLATZ*", "ALT*", "ALT_"]);
        let mut n = restarted(&t);
        run_for(&mut n.e, 40 * MIN).await;
        assert_eq!(out(&mut n.wire1), ["ALT_", "ALT_"]);
        assert_eq!(state(&n.e, id).unwrap().state, ObjectState::Held);
        assert_eq!(n.e.aprs_objects_answer(), "No objects");
        n.e.aprs_object_action(id, BulletinAction::Resume).unwrap();
        run_for(&mut n.e, 0).await;
        assert_eq!(out(&mut n.wire1), ["PLATZ*"]);
        assert_eq!(n.e.aprs_objects_answer(), "Objects: PLATZ");
    }

    #[tokio::test(start_paused = true)]
    async fn waits_for_a_way_also_when_deleting() {
        let mut t = started();
        let id = send(&mut t.e, "PLATZ", ObjectRepeat::Min10);
        run_for(&mut t.e, 0).await;
        out(&mut t.wire1);
        t.e.ports.get_mut(&P1).unwrap().up = false;
        end(&mut t.e, id);
        run_for(&mut t.e, 30 * MIN).await;
        assert!(state(&t.e, id).unwrap().waiting);
        t.e.ports.get_mut(&P1).unwrap().up = true;
        run_for(&mut t.e, 3 * MIN).await;
        assert_eq!(out(&mut t.wire1), ["PLATZ_"; 3]);
        // Nie gesendet: sofort weg, ohne Löschmeldung.
        t.e.ports.get_mut(&P1).unwrap().up = false;
        let id = send(&mut t.e, "NIE", ObjectRepeat::Min10);
        run_for(&mut t.e, MIN).await;
        end(&mut t.e, id);
        assert!(state(&t.e, id).is_none());
    }
}
