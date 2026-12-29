//! Eigene APRS-Bulletins: anlegen, wiederholen, ändern, beenden.
//!
//! Jedes Bulletin hat eine oder mehrere Zeilen (`hamterm_aprs::bulletin`), die
//! im Abstand von `LINE_GAP_MS` hinausgehen, damit der Kanal dazwischen frei
//! wird. Bestätigt wird nie. Ist kein Weg bereit, wartet die Aussendung, statt
//! auszufallen. Nach einem Neustart (oder Aus- und Einschalten von APRS) ist
//! alles Laufende angehalten, bis der Nutzer zustimmt: Der Inhalt kann
//! überholt sein. Abgelaufenes ist dann beendet, ohne Frage.

use hamterm_aprs::bulletin::{compose, BulletinLine, BulletinProblem, BulletinText};
use hamterm_aprs::encode;
use serde::{Deserialize, Serialize};

use super::state::{Engine, MSG_RESTORING};
use super::{CommandReply, Event};

/// Wie oft und wie lange.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BulletinRepeat {
    Once,
    /// Alle 20 Minuten, 4 Stunden lang.
    Min20,
    /// Jede Stunde, 4 Tage lang.
    Hourly,
}

impl BulletinRepeat {
    fn every_ms(self) -> Option<i64> {
        match self {
            BulletinRepeat::Once => None,
            BulletinRepeat::Min20 => Some(20 * MINUTE_MS),
            BulletinRepeat::Hourly => Some(60 * MINUTE_MS),
        }
    }

    /// Laufzeit; bei einmaligem Senden: so lange wird auf einen Weg gewartet.
    fn span_ms(self) -> i64 {
        match self {
            BulletinRepeat::Once | BulletinRepeat::Min20 => 4 * 60 * MINUTE_MS,
            BulletinRepeat::Hourly => 4 * 24 * 60 * MINUTE_MS,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BulletinWay {
    Rf,
    Net,
    Both,
}

/// Was der Nutzer im Formular eingibt.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BulletinSpec {
    pub content: BulletinText,
    pub repeat: BulletinRepeat,
    pub way: BulletinWay,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BulletinState {
    Running,
    /// Wartet auf Zustimmung (Neustart).
    Held,
    Done,
}

/// Nutzeraktion an einem eigenen Bulletin.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BulletinAction {
    /// Jetzt senden, der Zeitplan folgt ab dieser Aussendung.
    Now,
    /// Angehaltenes weiter senden.
    Resume,
    /// Beenden und aus der Liste nehmen.
    End,
}

/// Ein eigenes Bulletin (Ablage und Anzeige).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct OwnBulletin {
    pub id: i64,
    pub own_call: String,
    pub spec: BulletinSpec,
    /// Zeilen, wie sie hinausgehen.
    pub lines: Vec<BulletinLine>,
    pub state: BulletinState,
    pub created_ms: i64,
    pub until_ms: i64,
    /// Nächste Aussendung bzw. nächste Zeile der laufenden.
    pub next_ms: i64,
    /// Beginn der letzten Aussendung.
    pub last_ms: Option<i64>,
    /// Wege, über die die letzte Aussendung vollständig hinausging.
    pub sent_rf: bool,
    pub sent_net: bool,
    /// Fällig, aber kein Weg bereit.
    pub waiting: bool,
    /// Nächste Zeile der laufenden Aussendung (nicht gespeichert).
    #[serde(skip)]
    pub line: usize,
}

/// Erste Zeile eines Bulletins ging zum ersten Mal hinaus (fürs Logbuch).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BulletinSent {
    pub local: String,
    pub addr: String,
    pub text: String,
    /// Erster Funkport, sonst `NET_PORT`.
    pub port: u32,
    /// Namen aller Wege.
    pub port_name: String,
    pub time_ms: i64,
}

/// Laufzeitzustand der eigenen Bulletins.
#[derive(Default)]
pub(super) struct AprsBulletinRun {
    call: Option<String>,
    items: Vec<OwnBulletin>,
}

const MINUTE_MS: i64 = 60_000;
/// Abstand zwischen zwei Zeilen derselben Aussendung (ms).
const LINE_GAP_MS: i64 = 5_000;
/// Kein Weg bereit: so lange bis zum nächsten Versuch warten (ms).
const BLOCKED_RETRY_MS: i64 = 5_000;
/// „Jetzt senden“ höchstens so oft (ms).
const NOW_GAP_MS: i64 = 30_000;
/// Beendete bleiben so lange in der Liste (ms).
const KEEP_DONE_MS: i64 = 24 * 60 * MINUTE_MS;

fn problem_text(p: BulletinProblem) -> String {
    match p {
        BulletinProblem::Empty => "Text des Bulletins fehlt",
        BulletinProblem::Group => "Gruppe des Bulletins ungültig",
        BulletinProblem::Id => "Kennung des Bulletins ungültig",
        BulletinProblem::TooLong => "Bulletin zu lang: So viele Kennungen gibt es nicht",
    }
    .into()
}

fn outdated(b: &OwnBulletin, clock: i64) -> bool {
    b.state == BulletinState::Done && clock > b.last_ms.unwrap_or(b.until_ms) + KEEP_DONE_MS
}

impl Engine {
    /// Liste an Schalter und Rufzeichen anpassen. Geladenes läuft nie von
    /// selbst weiter.
    pub(super) fn aprs_bulletins_reload(&mut self) {
        let call = if self.settings.aprs.enabled {
            self.aprs_own_call()
        } else {
            None
        };
        if call == self.aprs.bulletins.call {
            return;
        }
        let clock = self.aprs_clock();
        let rows = match (&call, &self.aprs.store) {
            (Some(c), Some(st)) => st.own_bulletins(c),
            _ => Ok(Vec::new()),
        };
        let mut items = self.aprs_store_result(rows).unwrap_or_default();
        let mut changed = Vec::new();
        items.retain_mut(|b| {
            if outdated(b, clock) {
                changed.push((b.id, None));
                return false;
            }
            let state = match b.state {
                BulletinState::Done => BulletinState::Done,
                _ if clock >= b.until_ms => BulletinState::Done,
                _ => BulletinState::Held,
            };
            if state != b.state {
                b.state = state;
                changed.push((b.id, Some(b.clone())));
            }
            true
        });
        self.aprs.bulletins = AprsBulletinRun { call, items };
        for (id, b) in changed {
            match b {
                Some(b) => self.aprs_bulletin_save(&b),
                None => self.aprs_bulletin_drop(id),
            }
        }
        self.aprs_bulletins_emit();
    }

    fn aprs_bulletin_save(&mut self, b: &OwnBulletin) {
        let res = match &self.aprs.store {
            Some(st) => st.own_bulletin_save(b).map(|_| ()),
            None => Ok(()),
        };
        self.aprs_store_result(res);
    }

    fn aprs_bulletin_drop(&mut self, id: i64) {
        let res = match &self.aprs.store {
            Some(st) => st.own_bulletin_delete(id),
            None => Ok(()),
        };
        self.aprs_store_result(res);
    }

    /// Eigene Bulletins für die Anzeige.
    pub(super) fn aprs_bulletins_own(&self) -> Vec<OwnBulletin> {
        self.aprs.bulletins.items.clone()
    }

    fn aprs_bulletins_emit(&self) {
        self.emit(Event::AprsBulletins {
            list: self.aprs_bulletins_own(),
        });
    }

    /// Beendetes nach einem Tag aus der Liste nehmen (stündlich).
    pub(super) fn aprs_bulletins_purge(&mut self) {
        let clock = self.aprs_clock();
        let items = &mut self.aprs.bulletins.items;
        let old: Vec<i64> = items
            .iter()
            .filter(|b| outdated(b, clock))
            .map(|b| b.id)
            .collect();
        if old.is_empty() {
            return;
        }
        items.retain(|b| !old.contains(&b.id));
        for id in old {
            self.aprs_bulletin_drop(id);
        }
        self.aprs_bulletins_emit();
    }

    pub(super) fn aprs_bulletins_deadline(&self) -> Option<u64> {
        let next = self
            .aprs
            .bulletins
            .items
            .iter()
            .filter(|b| b.state == BulletinState::Running)
            .map(|b| b.next_ms)
            .min()?;
        self.aprs_setup().ok()?;
        Some(self.aprs_mono(next))
    }

    /// Fällige Zeilen senden, höchstens eine je Bulletin.
    pub(super) fn aprs_bulletins_tick(&mut self, now: u64) {
        if !self.aprs_bulletins_deadline().is_some_and(|d| d <= now) {
            return;
        }
        let clock = self.aprs_clock();
        let mut items = std::mem::take(&mut self.aprs.bulletins.items);
        let before = items.clone();
        for b in &mut items {
            if b.state == BulletinState::Running && b.next_ms <= clock {
                self.aprs_bulletin_step(b, clock);
            }
        }
        let changed: Vec<OwnBulletin> = items
            .iter()
            .zip(&before)
            .filter(|(a, b)| a != b)
            .map(|(a, _)| a.clone())
            .collect();
        self.aprs.bulletins.items = items;
        for b in &changed {
            self.aprs_bulletin_save(b);
        }
        self.aprs_bulletins_emit();
    }

    /// Nächste Zeile von `b` senden bzw. warten oder beenden.
    fn aprs_bulletin_step(&mut self, b: &mut OwnBulletin, clock: i64) {
        if clock >= b.until_ms {
            b.state = BulletinState::Done;
            b.waiting = false;
            b.line = 0;
            return;
        }
        let (Ok(tx), Some(line)) = (self.aprs_setup(), b.lines.get(b.line).cloned()) else {
            b.next_ms = clock + BLOCKED_RETRY_MS;
            return;
        };
        let info = encode::message(&line.addr, &line.text, None, None);
        let rf = if b.spec.way == BulletinWay::Net {
            Vec::new()
        } else {
            self.aprs_transmit(&tx, &tx.ports, &info)
        };
        let net =
            b.spec.way != BulletinWay::Rf && self.aprs_transmit_net_as(&tx, &info, rf.is_empty());
        if rf.is_empty() && !net {
            b.waiting = true;
            b.next_ms = clock + BLOCKED_RETRY_MS;
            return;
        }
        b.waiting = false;
        if b.line == 0 {
            if b.last_ms.is_none() {
                self.aprs_bulletin_log(b, &rf, net, clock);
            }
            b.last_ms = Some(clock);
            b.sent_rf = !rf.is_empty();
            b.sent_net = net;
        } else {
            b.sent_rf &= !rf.is_empty();
            b.sent_net &= net;
        }
        b.line += 1;
        if b.line < b.lines.len() {
            b.next_ms = clock + LINE_GAP_MS;
            return;
        }
        b.line = 0;
        // Abstand ab dem Beginn der Aussendung.
        let next = b
            .spec
            .repeat
            .every_ms()
            .map(|e| b.last_ms.unwrap_or(clock) + e);
        match next {
            Some(n) if n < b.until_ms => b.next_ms = n,
            _ => b.state = BulletinState::Done,
        }
    }

    /// Erste Aussendung fürs Logbuch melden.
    fn aprs_bulletin_log(&self, b: &OwnBulletin, rf: &[u32], net: bool, clock: i64) {
        let net_port = hamterm_aprs::stations::NET_PORT;
        let mut names: Vec<String> = rf
            .iter()
            .filter_map(|p| self.ports.get(&hamterm_transport::PortId(*p)))
            .map(|p| p.cfg.name.clone())
            .collect();
        if net {
            names.push("NET".into());
        }
        let text: Vec<String> = b
            .lines
            .iter()
            .map(|l| format!("{}: {}", l.addr, l.text))
            .collect();
        self.emit(Event::AprsBulletinSent {
            sent: BulletinSent {
                local: b.own_call.clone(),
                addr: b.lines.first().map(|l| l.addr.clone()).unwrap_or_default(),
                text: text.join(" / "),
                port: rf.first().copied().unwrap_or(net_port),
                port_name: names.join(" + "),
                time_ms: clock,
            },
        });
    }

    /// `Command::AprsBulletinSend`: neues Bulletin bzw. neuer Text für das
    /// laufende `replace`; die erste Aussendung folgt sofort.
    pub(super) fn aprs_bulletin_send(
        &mut self,
        spec: BulletinSpec,
        replace: Option<i64>,
    ) -> Result<CommandReply, String> {
        let tx = self.aprs_ready()?;
        if self.restoring {
            return Err(MSG_RESTORING.into());
        }
        let lines = compose(&spec.content).map_err(problem_text)?;
        if spec.way != BulletinWay::Net && tx.ports.is_empty() {
            return Err("Kein Port mit „APRS senden“ eingerichtet".into());
        }
        if spec.way != BulletinWay::Rf && !self.settings.aprs.net_enabled {
            return Err("NET ist ausgeschaltet".into());
        }
        self.aprs_bulletins_reload();
        let items = &self.aprs.bulletins.items;
        if replace.is_some_and(|id| !items.iter().any(|b| b.id == id)) {
            return Err("Bulletin nicht gefunden".into());
        }
        let taken = items
            .iter()
            .filter(|b| b.state != BulletinState::Done && Some(b.id) != replace)
            .flat_map(|b| &b.lines)
            .find(|l| lines.iter().any(|n| n.addr == l.addr));
        if let Some(l) = taken {
            return Err(format!("Dein Bulletin {} läuft noch", l.addr));
        }
        let clock = self.aprs_clock();
        let mut b = OwnBulletin {
            id: replace.unwrap_or(0),
            own_call: tx.from.to_string(),
            lines,
            state: BulletinState::Running,
            created_ms: clock,
            until_ms: clock + spec.repeat.span_ms(),
            next_ms: clock,
            last_ms: None,
            sent_rf: false,
            sent_net: false,
            waiting: false,
            line: 0,
            spec,
        };
        // Ohne Ablage ginge es nach einem Neustart unbemerkt verloren.
        let Some(store) = &self.aprs.store else {
            return Err("APRS-Ablage nicht verfügbar".into());
        };
        b.id = store.own_bulletin_save(&b)?;
        let items = &mut self.aprs.bulletins.items;
        match items.iter_mut().find(|x| x.id == b.id) {
            Some(x) => *x = b,
            None => items.push(b),
        }
        self.aprs_bulletins_emit();
        Ok(CommandReply::None)
    }

    /// `Command::AprsBulletinAction`.
    pub(super) fn aprs_bulletin_action(
        &mut self,
        id: i64,
        action: BulletinAction,
    ) -> Result<CommandReply, String> {
        let clock = self.aprs_clock();
        let not_found = || "Bulletin nicht gefunden".to_string();
        if action == BulletinAction::End {
            let items = &mut self.aprs.bulletins.items;
            let i = items
                .iter()
                .position(|b| b.id == id)
                .ok_or_else(not_found)?;
            items.remove(i);
            // Sofort nicht mehr senden, auch wenn die Ablage klemmt.
            let res = match &self.aprs.store {
                Some(st) => st.own_bulletin_delete(id),
                None => Ok(()),
            };
            self.aprs_bulletins_emit();
            return res.map(|()| CommandReply::None);
        }
        self.aprs_ready()?;
        let items = &mut self.aprs.bulletins.items;
        let b = items
            .iter_mut()
            .find(|b| b.id == id)
            .ok_or_else(not_found)?;
        match (action, b.state) {
            (BulletinAction::Now, BulletinState::Running) => {
                if b.line > 0 || b.last_ms.is_some_and(|l| clock < l + NOW_GAP_MS) {
                    return Err("Bulletin eben erst gesendet".into());
                }
            }
            (BulletinAction::Resume, BulletinState::Held) => b.state = BulletinState::Running,
            _ => return Err("Bulletin läuft nicht".into()),
        }
        b.next_ms = clock;
        let b = b.clone();
        self.aprs_bulletin_save(&b);
        self.aprs_bulletins_emit();
        Ok(CommandReply::None)
    }
}

#[cfg(test)]
mod tests {
    use hamterm_aprs::bulletin::BulletinKind;
    use tokio::sync::{broadcast, mpsc};

    use super::super::aprs::testkit::*;
    use super::*;

    const MIN: u64 = 60_000;

    fn spec(first: char, text: &str, repeat: BulletinRepeat, way: BulletinWay) -> BulletinSpec {
        BulletinSpec {
            content: BulletinText {
                kind: BulletinKind::General,
                group: String::new(),
                first,
                text: text.into(),
                exercise: false,
            },
            repeat,
            way,
        }
    }

    fn started() -> Tx {
        let mut t = tx_engine();
        t.e.aprs_start();
        t
    }

    fn send(e: &mut Engine, s: BulletinSpec) -> i64 {
        e.aprs_bulletin_send(s, None).unwrap();
        e.aprs_bulletins_own().last().unwrap().id
    }

    /// Gesendete Bulletins (`BLN0:Text`), ohne Baken.
    fn out(wire: &mut mpsc::Receiver<Vec<u8>>) -> Vec<String> {
        sent(wire)
            .iter()
            .filter_map(|s| s.split_once("::BLN"))
            .map(|(_, r)| format!("BLN{}", r.replacen(' ', "", 9 - r.find(' ').unwrap_or(9))))
            .map(|s| s.replace(' ', ""))
            .collect()
    }

    /// Alle Fristen der nächsten `ms` abarbeiten.
    async fn run_for(e: &mut Engine, ms: u64) {
        let until = e.now_ms() + ms;
        while let Some(d) = e.next_deadline().filter(|d| *d <= until) {
            run_to(e, d).await;
        }
        run_to(e, until).await;
    }

    fn state(e: &Engine, id: i64) -> OwnBulletin {
        let v = e.aprs_bulletins_own();
        v.into_iter().find(|b| b.id == id).unwrap()
    }

    fn logged(ev: &mut broadcast::Receiver<Event>) -> Vec<BulletinSent> {
        std::iter::from_fn(|| ev.try_recv().ok())
            .filter_map(|e| match e {
                Event::AprsBulletinSent { sent } => Some(sent),
                _ => None,
            })
            .collect()
    }

    /// Dieselbe Ablage in einer neuen Engine (Neustart).
    fn restarted(old: &Tx) -> Tx {
        let mut t = tx_engine();
        t.fake = old.fake.clone();
        t.e.aprs.store = Some(Box::new(old.fake.clone()));
        t
    }

    #[tokio::test(start_paused = true)]
    async fn repeats_every_20_minutes_for_4_hours() {
        let mut t = started();
        let id = send(
            &mut t.e,
            spec('0', "Runde", BulletinRepeat::Min20, BulletinWay::Rf),
        );
        run_for(&mut t.e, 0).await;
        assert_eq!(out(&mut t.wire1), ["BLN0:Runde"]);
        run_for(&mut t.e, 20 * MIN - 1).await;
        assert!(out(&mut t.wire1).is_empty());
        run_for(&mut t.e, 1).await;
        assert_eq!(out(&mut t.wire1).len(), 1);
        run_for(&mut t.e, 6 * 60 * MIN).await;
        assert_eq!(out(&mut t.wire1).len(), 10, "zwölf in vier Stunden");
        assert_eq!(state(&t.e, id).state, BulletinState::Done);
        assert_eq!(logged(&mut t.ev).len(), 1, "nur die erste im Logbuch");
        assert!(out(&mut t.wire2).is_empty());
    }

    #[tokio::test(start_paused = true)]
    async fn lines_are_spaced_and_end_stops_at_once() {
        let mut t = started();
        let id = send(
            &mut t.e,
            spec('0', "a\nb\nc", BulletinRepeat::Min20, BulletinWay::Rf),
        );
        run_for(&mut t.e, 0).await;
        assert_eq!(out(&mut t.wire1), ["BLN0:a"]);
        run_for(&mut t.e, 5_000).await;
        assert_eq!(out(&mut t.wire1), ["BLN1:b"]);
        t.e.aprs_bulletin_action(id, BulletinAction::End).unwrap();
        run_for(&mut t.e, 60 * MIN).await;
        assert!(out(&mut t.wire1).is_empty());
        assert!(t.fake.own.lock().unwrap().is_empty());
    }

    #[tokio::test(start_paused = true)]
    async fn waits_for_a_way_instead_of_skipping() {
        let mut t = started();
        t.e.ports.get_mut(&P1).unwrap().up = false;
        let id = send(
            &mut t.e,
            spec('0', "x", BulletinRepeat::Once, BulletinWay::Rf),
        );
        run_for(&mut t.e, 10 * MIN).await;
        assert!(state(&t.e, id).waiting);
        t.e.ports.get_mut(&P1).unwrap().up = true;
        run_for(&mut t.e, 5_000).await;
        assert_eq!(out(&mut t.wire1), ["BLN0:x"]);
        let b = state(&t.e, id);
        assert!(!b.waiting && b.sent_rf && !b.sent_net);
        assert_eq!(b.state, BulletinState::Done);
        // Geht nie etwas hinaus, endet es sichtbar als nicht gesendet.
        t.e.ports.get_mut(&P1).unwrap().up = false;
        let id = send(
            &mut t.e,
            spec('1', "y", BulletinRepeat::Once, BulletinWay::Rf),
        );
        run_for(&mut t.e, 4 * 60 * MIN).await;
        let b = state(&t.e, id);
        assert_eq!((b.state, b.last_ms), (BulletinState::Done, None));
    }

    #[tokio::test(start_paused = true)]
    async fn restart_holds_until_the_user_agrees() {
        let mut t = started();
        let id = send(
            &mut t.e,
            spec('0', "x", BulletinRepeat::Min20, BulletinWay::Rf),
        );
        run_for(&mut t.e, 0).await;
        let mut n = restarted(&t);
        n.e.aprs_start();
        assert_eq!(state(&n.e, id).state, BulletinState::Held);
        run_for(&mut n.e, 60 * MIN).await;
        assert!(out(&mut n.wire1).is_empty());
        n.e.aprs_bulletin_action(id, BulletinAction::Resume)
            .unwrap();
        run_for(&mut n.e, 0).await;
        assert_eq!(out(&mut n.wire1), ["BLN0:x"]);
        assert!(logged(&mut n.ev).is_empty(), "steht schon im Logbuch");
        // Laufzeit zählt weiter: nach dem Ablauf keine Frage mehr.
        run_for(&mut n.e, 2 * 60 * MIN).await;
        let mut last = restarted(&n);
        last.fake.own.lock().unwrap()[0].until_ms = 1;
        last.e.aprs_start();
        assert_eq!(state(&last.e, id).state, BulletinState::Done);
    }

    #[tokio::test(start_paused = true)]
    async fn aprs_off_and_on_also_holds() {
        let mut t = started();
        let id = send(
            &mut t.e,
            spec('0', "x", BulletinRepeat::Min20, BulletinWay::Rf),
        );
        run_for(&mut t.e, 0).await;
        for on in [false, true] {
            let old = t.e.settings.aprs.clone();
            t.e.settings.aprs.enabled = on;
            t.e.aprs_settings_changed(&old);
        }
        assert_eq!(state(&t.e, id).state, BulletinState::Held);
    }

    #[tokio::test(start_paused = true)]
    async fn change_keeps_the_identifier_and_sends_at_once() {
        let mut t = started();
        let id = send(
            &mut t.e,
            spec('0', "alt", BulletinRepeat::Min20, BulletinWay::Rf),
        );
        run_for(&mut t.e, 0).await;
        let e = t.e.aprs_bulletin_send(
            spec('0', "neu", BulletinRepeat::Min20, BulletinWay::Rf),
            None,
        );
        assert_eq!(e.unwrap_err(), "Dein Bulletin BLN0 läuft noch");
        t.e.aprs_bulletin_send(
            spec('0', "neu", BulletinRepeat::Min20, BulletinWay::Rf),
            Some(id),
        )
        .unwrap();
        run_for(&mut t.e, 0).await;
        assert_eq!(out(&mut t.wire1), ["BLN0:alt", "BLN0:neu"]);
        assert_eq!(t.e.aprs_bulletins_own().len(), 1);
        assert_eq!(logged(&mut t.ev).len(), 2);
    }

    #[tokio::test(start_paused = true)]
    async fn now_restarts_the_interval_but_not_too_often() {
        let mut t = started();
        let id = send(
            &mut t.e,
            spec('0', "x", BulletinRepeat::Min20, BulletinWay::Rf),
        );
        run_for(&mut t.e, 0).await;
        assert!(t.e.aprs_bulletin_action(id, BulletinAction::Now).is_err());
        run_for(&mut t.e, 10 * MIN).await;
        t.e.aprs_bulletin_action(id, BulletinAction::Now).unwrap();
        run_for(&mut t.e, 0).await;
        assert_eq!(out(&mut t.wire1).len(), 2);
        run_for(&mut t.e, 20 * MIN - 1).await;
        assert!(out(&mut t.wire1).is_empty());
        run_for(&mut t.e, 1).await;
        assert_eq!(out(&mut t.wire1).len(), 1);
    }

    #[tokio::test(start_paused = true)]
    async fn both_ways_and_log_text() {
        let mut t = tx_engine();
        t.e.settings.aprs.net_enabled = true;
        let net = fake_net(&mut t.e);
        t.e.aprs_start();
        net_up(&mut t.e, true);
        net_lines(&net, 0);
        let mut s = spec(
            '0',
            "Übung läuft\nEnde 20 Uhr",
            BulletinRepeat::Once,
            BulletinWay::Both,
        );
        s.content.kind = BulletinKind::Group;
        s.content.group = "FRA".into();
        s.content.exercise = true;
        let id = send(&mut t.e, s);
        run_for(&mut t.e, 5_000).await;
        assert_eq!(out(&mut t.wire1).len(), 2);
        let lines = net_lines(&net, 0);
        assert!(
            lines[0].contains("::BLN0FRA  :UEBUNG: Uebung laeuft"),
            "{lines:?}"
        );
        let b = state(&t.e, id);
        assert!(b.sent_rf && b.sent_net);
        let l = logged(&mut t.ev).remove(0);
        assert_eq!(
            (l.addr.as_str(), l.port_name.as_str()),
            ("BLN0FRA", "Funk 1 + NET")
        );
        assert_eq!(
            l.text,
            "BLN0FRA: UEBUNG: Uebung laeuft / BLN1FRA: UEBUNG: Ende 20 Uhr"
        );
    }

    #[tokio::test(start_paused = true)]
    async fn refuses_what_cannot_go_out() {
        let mut t = started();
        let mut fail = |s| t.e.aprs_bulletin_send(s, None).unwrap_err();
        let once = BulletinRepeat::Once;
        assert!(fail(spec('0', " ", once, BulletinWay::Rf)).contains("fehlt"));
        assert!(fail(spec('9', "a\nb", once, BulletinWay::Rf)).contains("zu lang"));
        assert!(fail(spec('0', "a", once, BulletinWay::Both)).contains("NET"));
        t.e.settings.aprs.net_enabled = true;
        t.e.settings.aprs.tx_ports.clear();
        assert!(t
            .e
            .aprs_bulletin_send(spec('0', "a", once, BulletinWay::Rf), None)
            .is_err());
        assert!(t.e.aprs_bulletins_own().is_empty());
    }

    #[tokio::test(start_paused = true)]
    async fn ended_ones_leave_the_list_after_a_day() {
        let mut t = started();
        send(
            &mut t.e,
            spec('0', "x", BulletinRepeat::Once, BulletinWay::Rf),
        );
        run_for(&mut t.e, 23 * 60 * MIN).await;
        assert_eq!(t.e.aprs_bulletins_own().len(), 1);
        run_for(&mut t.e, 3 * 60 * MIN).await;
        assert!(t.e.aprs_bulletins_own().is_empty());
        assert!(t.fake.own.lock().unwrap().is_empty());
    }
}
