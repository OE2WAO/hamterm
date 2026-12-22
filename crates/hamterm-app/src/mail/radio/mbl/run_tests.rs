//! MBL-Abgleich (`run_mbl_sync`) gegen die simulierte BPQ-/FBB-Box
//! (`MblSim`) und `Store::open_memory()`.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use super::run::{run_mbl_sync, StationAnswers, HELD_HINT, NAME_MISSING, QTH_MISSING, UNCONFIRMED};
use super::{Bpq, Fbb, FbbLang, MblKind, Profile, Sid};
use crate::mail::radio::link::{BoxLink, Dialog};
use crate::mail::radio::mblsim::{MblSim, MblState};
use crate::mail::radio::run::{RadioOptions, RadioScope, Timing};
use crate::mail::sync::SyncReport;
use crate::store::mail::{MailFolder, MailMessage, NewMail};
use crate::store::Store;

const OWN: &str = "OE2WAO";
const BOX: &str = "OE0BOX";

type V = (MblKind, FbbLang);
const BPQ: V = (MblKind::Bpq, FbbLang::En);
const FBB_EN: V = (MblKind::Fbb, FbbLang::En);
const FBB_DE: V = (MblKind::Fbb, FbbLang::De);
/// BPQ und FBB englisch (Auswahl auch deutsch, siehe einzelne Tests).
const BOTH: [V; 2] = [BPQ, FBB_EN];
const ALL3: [V; 3] = [BPQ, FBB_EN, FBB_DE];

fn now() -> i64 {
    chrono::Utc::now().timestamp_millis()
}

fn timing() -> Timing {
    Timing {
        login: Duration::from_secs(2),
        command: Duration::from_secs(2),
        quit: Duration::from_millis(300),
        quiet: Duration::from_millis(30),
    }
}

fn opts() -> RadioOptions {
    RadioOptions {
        own_call: OWN.into(),
        board_titles: 30,
        scope: RadioScope::Full,
        box_call: BOX.into(),
        box_type: crate::settings::BoxType::Auto,
        station: station(),
    }
}

fn station() -> StationAnswers {
    StationAnswers {
        name: "Mike".into(),
        qth: "Salzburg".into(),
        home_bbs: BOX.into(),
    }
}

fn sim(v: V) -> MblSim {
    MblSim::new(v.0, OWN, BOX).lang(v.1)
}

fn profile(v: V) -> Box<dyn Profile> {
    match v.0 {
        MblKind::Bpq => Box::new(Bpq),
        MblKind::Fbb => Box::new(Fbb { lang: v.1 }),
    }
}

fn sid(v: V) -> Sid {
    match v.0 {
        MblKind::Bpq => Sid {
            name: "BPQ".into(),
            version: "6.0.24.1".into(),
        },
        MblKind::Fbb => Sid {
            name: "FBB".into(),
            version: "7.05f".into(),
        },
    }
}

/// Box-Kennung, unter der die Funk-Nummern gespeichert sind.
fn box_id(v: V) -> String {
    match v.0 {
        MblKind::Bpq => format!("bpq:{BOX}"),
        MblKind::Fbb => format!("fbb:{BOX}"),
    }
}

/// Lauf mit allen Angaben; `on_send` sieht Abbruch-Flag und Mail.
fn run_full(
    v: V,
    sim: MblSim,
    s: &Store,
    o: &RadioOptions,
    st: &StationAnswers,
    on_send: &dyn Fn(&AtomicBool, Option<i64>),
) -> (SyncReport, Arc<Mutex<MblState>>) {
    let state = sim.state();
    let mut link = sim.link();
    let abort = AtomicBool::new(false);
    let p = profile(v);
    let mut rep = SyncReport::default();
    {
        let mut d = Dialog::new(&mut link, &abort);
        run_mbl_sync(
            &mut d,
            &*p,
            &sid(v),
            s,
            o,
            st,
            now(),
            &abort,
            &|_| {},
            &|id| on_send(&abort, id),
            timing(),
            &mut rep,
        );
    }
    link.close();
    (rep, state)
}

fn run(v: V, sim: MblSim, s: &Store) -> (SyncReport, Arc<Mutex<MblState>>) {
    run_full(v, sim, s, &opts(), &station(), &|_, _| {})
}

fn run_ok(v: V, sim: MblSim, s: &Store) -> (SyncReport, Arc<Mutex<MblState>>) {
    let (rep, st) = run(v, sim, s);
    assert_eq!(rep.errors, Vec::<String>::new(), "{v:?}");
    (rep, st)
}

fn commands(st: &Arc<Mutex<MblState>>) -> Vec<String> {
    st.lock().unwrap().commands.clone()
}

fn has_cmd(st: &Arc<Mutex<MblState>>, c: &str) -> bool {
    commands(st).iter().any(|x| x == c)
}

fn all(s: &Store, folder: MailFolder, board: &str) -> Vec<MailMessage> {
    s.mail_of(OWN)
        .list(folder, board, "", 1000)
        .unwrap()
        .into_iter()
        .map(|m| s.mail_get(m.id).unwrap().unwrap())
        .collect()
}

/// Store mit gespeicherter Box-Kennung und Höchststand.
fn store_at(v: V, high: i64) -> Store {
    let s = Store::open_memory().unwrap();
    s.mail_of(OWN).set_radio_box(&box_id(v)).unwrap();
    s.mail_of(OWN).set_radio_high(high).unwrap();
    s
}

fn subscribe(s: &Store, name: &str) {
    s.mail_of(OWN).subscribe(name, true, 30, now()).unwrap();
}

// ------------------------------------------------------------ Fenster

#[test]
fn first_run_window() {
    for v in ALL3 {
        let s = Store::open_memory().unwrap();
        let sim = sim(v)
            .personal(850, "DL1ABC", "Alt", "alter Text")
            .bulletin(950, "ALL", "F6ABC", "Rundspruch", "Text")
            .other(990, "DL9XYZ", "DL1ABC", "Fremd", "Geheim")
            .personal(1000, "DL1ABC", "Neu", "Hallo Mike");
        let (rep, st) = run_ok(v, sim, &s);
        let cmds = commands(&st);
        assert_eq!(cmds[..2], ["LL 1", "L 901-"], "{v:?}");
        assert!(has_cmd(&st, "R 1000"), "{v:?}");
        assert!(!has_cmd(&st, "R 850"), "{v:?}");
        assert_eq!(cmds.last().map(String::as_str), Some("B"), "{v:?}");
        assert!(rep.radio_skipped_old, "{v:?}");
        assert_eq!(rep.new_personal, 1, "{v:?}");
        assert_eq!(s.mail_of(OWN).radio_high().unwrap(), Some(1000));
        assert_eq!(s.mail_of(OWN).radio_box().unwrap(), Some(box_id(v)));
        let v_in = all(&s, MailFolder::Inbox, "");
        assert_eq!(v_in.len(), 1);
        assert_eq!(v_in[0].radio_no, Some(1000));
        assert_eq!(v_in[0].article_no, None);
        assert_eq!(v_in[0].body.as_deref(), Some("Hallo Mike"), "{v:?}");
        let info = rep.box_info.unwrap();
        assert!(info == "BPQMail 6.0.24.1" || info == "FBB 7.05f", "{info}");
    }
}

#[test]
fn small_box_first_run_lists_from_one() {
    for v in BOTH {
        let s = Store::open_memory().unwrap();
        let sim = sim(v).personal(7, "DL1ABC", "Sieben", "x");
        let (rep, st) = run_ok(v, sim, &s);
        assert!(has_cmd(&st, "L 1-"), "{v:?}");
        assert!(!rep.radio_skipped_old);
        assert_eq!(s.mail_of(OWN).radio_high().unwrap(), Some(7));
    }
}

#[test]
fn regular_run_from_high() {
    for v in BOTH {
        let s = store_at(v, 20);
        let sim = sim(v)
            .personal(15, "DL1ABC", "Schon da", "alt")
            .personal(21, "DL1ABC", "Neu", "neu");
        let (rep, st) = run_ok(v, sim, &s);
        assert!(has_cmd(&st, "L 21-"), "{v:?}");
        assert!(has_cmd(&st, "R 21"));
        assert!(!has_cmd(&st, "R 15"));
        assert!(!rep.radio_skipped_old);
        assert_eq!(s.mail_of(OWN).radio_high().unwrap(), Some(21));
        // Nichts Neues: kein `L`
        let sim2 = super::super::mblsim::MblSim::new(v.0, OWN, BOX)
            .lang(v.1)
            .personal(21, "DL1ABC", "Neu", "neu");
        let (_, st) = run_ok(v, sim2, &s);
        assert_eq!(commands(&st), vec!["LL 1", "B"], "{v:?}");
    }
}

#[test]
fn long_pause_skips_old() {
    for v in BOTH {
        let s = store_at(v, 20);
        let sim = sim(v)
            .personal(100, "DL1ABC", "Übersprungen", "x")
            .personal(500, "DL1ABC", "Neu", "y");
        let (rep, st) = run_ok(v, sim, &s);
        assert!(has_cmd(&st, "L 401-"), "{v:?}");
        assert!(!has_cmd(&st, "R 100"));
        assert!(rep.radio_skipped_old);
        assert_eq!(s.mail_of(OWN).radio_high().unwrap(), Some(500));
    }
}

// ------------------------------------------------------------ Lesen

#[test]
fn personal_read_and_bid() {
    for v in ALL3 {
        let s = store_at(v, 4);
        // Mail 6 kam schon über TCP (gleiche BID)
        let tcp = NewMail {
            folder: MailFolder::Inbox,
            board: String::new(),
            remote_id: "TCP6_OE0BOX".into(),
            article_no: Some(77),
            radio_no: None,
            from_addr: "dl1abc@oe0box".into(),
            to_addr: "oe2wao@oe0box".into(),
            subject: "Schon da".into(),
            date_ms: None,
            size: 1,
            lines: 1,
            body: Some("t".into()),
            raw_headers: String::new(),
            unread: false,
            raw: None,
        };
        let tcp_id = s.mail_of(OWN).insert(&tcp).unwrap().unwrap();
        let sim = sim(v)
            .personal(
                5,
                "DL1ABC",
                "Test mail",
                "Hallo Mike,\nzweite Zeile.\n\n73 de DL1ABC",
            )
            .bid(5, "B5MIKE")
            .personal(6, "DL1ABC", "Schon da", "t")
            .bid(6, "TCP6_OE0BOX");
        let (rep, _) = run_ok(v, sim, &s);
        assert_eq!(rep.new_personal, 1, "{v:?}");
        let inbox = all(&s, MailFolder::Inbox, "");
        assert_eq!(inbox.len(), 2, "{inbox:#?}");
        let m = inbox.iter().find(|m| m.remote_id == "B5MIKE").unwrap();
        assert_eq!(m.radio_no, Some(5));
        assert_eq!(
            m.body.as_deref(),
            Some("Hallo Mike,\nzweite Zeile.\n\n73 de DL1ABC"),
            "{v:?}"
        );
        assert_eq!(m.subject, "Test mail");
        assert!(m.unread);
        let t = s.mail_get(tcp_id).unwrap().unwrap();
        assert_eq!(t.radio_no, Some(6));
        assert_eq!(t.article_no, Some(77));
    }
}

#[test]
fn prompt_in_mail_text_does_not_end_read() {
    for v in BOTH {
        let s = store_at(v, 0);
        let fake = match v.0 {
            MblKind::Bpq => format!("de {BOX}>"),
            MblKind::Fbb => format!("(1) {BOX} BBS (H for help) >"),
        };
        let body = format!("Anfang\n{fake}\nEnde");
        let sim = sim(v).personal(1, "DL1ABC", "Trick", &body);
        run_ok(v, sim, &s);
        let inbox = all(&s, MailFolder::Inbox, "");
        assert_eq!(inbox[0].body.as_deref(), Some(body.as_str()), "{v:?}");
    }
}

#[test]
fn bulletin_titles_only_subscribed_and_capped() {
    for v in BOTH {
        let s = store_at(v, 0);
        subscribe(&s, "ALL");
        let o = RadioOptions {
            board_titles: 2,
            ..opts()
        };
        let sim = sim(v)
            .bulletin(1, "ALL", "F6ABC", "Eins", "1")
            .bulletin(2, "ALL", "F6ABC", "Zwei", "2")
            .bulletin(3, "ALL", "F6ABC", "Drei", "3")
            .bulletin(4, "DX", "N1ABC", "DX news", "4");
        let (rep, st) = run_full(v, sim, &s, &o, &station(), &|_, _| {});
        assert_eq!(rep.errors, Vec::<String>::new());
        assert_eq!(rep.new_board, 2, "{v:?}");
        assert!(!commands(&st).iter().any(|c| c.starts_with("R ")));
        let titles = all(&s, MailFolder::Board, "ALL");
        let mut nos: Vec<_> = titles.iter().map(|m| m.radio_no).collect();
        nos.sort();
        assert_eq!(nos, vec![Some(2), Some(3)]);
        assert!(titles.iter().all(|m| m.body.is_none()));
        assert!(titles
            .iter()
            .any(|m| m.remote_id == format!("ALL:{}#3", tag(v))));
        assert!(all(&s, MailFolder::Board, "DX").is_empty());
        // Höchststand auch über die verworfenen Zeilen
        assert_eq!(s.mail_of(OWN).radio_high().unwrap(), Some(4));
    }
}

// ------------------------------------------------------------ Senden

#[test]
fn send_and_confirm() {
    for v in ALL3 {
        let s = store_at(v, 0);
        s.mail_of(OWN)
            .queue("DL1ABC", "Hallo", "Zeile 1\nZeile 2")
            .unwrap();
        s.mail_of(OWN)
            .queue("ALL @ WW", "Rundspruch", "An alle")
            .unwrap();
        let (rep, st) = run_ok(v, sim(v), &s);
        assert_eq!(rep.sent, 2, "{v:?}");
        assert!(has_cmd(&st, "SP DL1ABC"));
        assert!(has_cmd(&st, "SB ALL @ WW"));
        let sent = st.lock().unwrap().sent.clone();
        assert_eq!(sent.len(), 2);
        let p = sent.iter().find(|m| m.kind == 'P').unwrap();
        assert_eq!(p.to, "DL1ABC");
        assert_eq!(p.subject, "Hallo");
        assert_eq!(p.body, "Zeile 1\nZeile 2");
        let b = sent.iter().find(|m| m.kind == 'B').unwrap();
        assert_eq!((b.to.as_str(), b.at.as_deref()), ("ALL", Some("WW")));
        assert!(all(&s, MailFolder::Outbox, "").is_empty());
        assert_eq!(all(&s, MailFolder::Sent, "").len(), 2);
        // Danach geht der Lauf weiter (Liste)
        assert!(has_cmd(&st, "LL 1"));
    }
}

#[test]
fn send_unknown_confirmation_keeps_mail() {
    for v in BOTH {
        let s = store_at(v, 0);
        s.mail_of(OWN).queue("DL1ABC", "Hallo", "Text").unwrap();
        s.mail_of(OWN).queue("DL2ABC", "Zweite", "Text").unwrap();
        let (rep, st) = run(v, sim(v).unknown_confirmation(), &s);
        assert_eq!(rep.sent, 0);
        assert_eq!(rep.errors.len(), 1, "{:?}", rep.errors);
        assert!(rep.errors[0].contains(UNCONFIRMED), "{:?}", rep.errors);
        let out = all(&s, MailFolder::Outbox, "");
        assert_eq!(out.len(), 2);
        let m = out.iter().find(|m| m.subject == "Hallo").unwrap();
        assert!(m.held);
        assert_eq!(m.error.as_deref(), Some(UNCONFIRMED));
        // Lauf endet: nach dem Senden nur noch `B`
        assert_eq!(commands(&st), vec!["SP DL1ABC", "B"], "{v:?}");
    }
}

#[test]
fn bpq_held_mail_hint() {
    let s = store_at(BPQ, 0);
    s.mail_of(OWN).queue("DL1ABC", "Hallo", "Text").unwrap();
    let (rep, st) = run_ok(BPQ, sim(BPQ).hold_new(), &s);
    assert_eq!(rep.sent, 1);
    assert!(has_cmd(&st, "L 1"));
    assert_eq!(rep.hints.len(), 1, "{:?}", rep.hints);
    assert!(rep.hints[0].contains(HELD_HINT));
    // Ohne Zurückhalten kein Hinweis; FBB prüft nicht
    let s = store_at(BPQ, 0);
    s.mail_of(OWN).queue("DL1ABC", "Hallo", "Text").unwrap();
    let (rep, st) = run_ok(BPQ, sim(BPQ), &s);
    assert!(has_cmd(&st, "L 1"));
    assert!(rep.hints.is_empty());
    let s = store_at(FBB_EN, 0);
    s.mail_of(OWN)
        .queue("DL1ABC @ OE0BOX", "Hallo", "Text")
        .unwrap();
    let (rep, st) = run_ok(FBB_EN, sim(FBB_EN), &s);
    assert_eq!(rep.sent, 1);
    assert!(!has_cmd(&st, "L 1"));
}

#[test]
fn defused_text_arrives_intact() {
    for v in BOTH {
        let s = store_at(v, 0);
        s.mail_of(OWN)
            .queue(
                "DL1ABC",
                "Trick",
                "Anfang\r\n/EX\nInvalid Command\n[OT] x\n/ab\nEnde",
            )
            .unwrap();
        let (rep, st) = run_ok(v, sim(v), &s);
        assert_eq!(rep.sent, 1);
        let body = st.lock().unwrap().sent[0].body.clone();
        let want = match v.0 {
            MblKind::Bpq => "Anfang\n /EX\n Invalid Command\n [OT] x\n/ab\nEnde",
            MblKind::Fbb => "Anfang\n /EX\nInvalid Command\n[OT] x\n /ab\nEnde",
        };
        assert_eq!(body, want, "{v:?}");
        assert!(has_cmd(&st, "LL 1"));
    }
}

#[test]
fn abort_in_send_sends_no_bye() {
    for v in BOTH {
        // Abbruch nach dem Titel: Box wartet auf Text, `B` wäre Text.
        let s = store_at(v, 0);
        s.mail_of(OWN).queue("DL1ABC", "Hallo", "Text").unwrap();
        let flag = Arc::new(AtomicBool::new(false));
        let bx = sim(v).abort_on("Hallo", flag.clone());
        let state = bx.state();
        let mut link = bx.link();
        let p = profile(v);
        let mut rep = SyncReport::default();
        {
            let mut d = Dialog::new(&mut link, &flag);
            run_mbl_sync(
                &mut d,
                &*p,
                &sid(v),
                &s,
                &opts(),
                &station(),
                now(),
                &flag,
                &|_| {},
                &|_| {},
                timing(),
                &mut rep,
            );
        }
        link.close();
        assert_eq!(rep.errors, vec!["Funk: Abgebrochen".to_string()]);
        assert_eq!(commands(&state), vec!["SP DL1ABC"], "{v:?}");
        assert!(state.lock().unwrap().sent.is_empty());
        let out = all(&s, MailFolder::Outbox, "");
        assert_eq!(out.len(), 1);
        assert!(!out[0].held);

        // Abbruch vor dem Sendebefehl: kein `SP`, Abmelden mit `B`.
        let s = store_at(v, 0);
        s.mail_of(OWN).queue("DL1ABC", "Hallo", "Text").unwrap();
        let (rep, st) = run_full(v, sim(v), &s, &opts(), &station(), &|a, id| {
            if id.is_some() {
                a.store(true, Ordering::Relaxed);
            }
        });
        assert_eq!(rep.errors, vec!["Funk: Abgebrochen".to_string()]);
        assert_eq!(commands(&st), vec!["B"], "{v:?}");
        assert_eq!(all(&s, MailFolder::Outbox, "").len(), 1);
    }
}

// ------------------------------------------------------------ Löschen

#[test]
fn delete_checks_list_line() {
    for v in BOTH {
        let s = store_at(v, 4);
        let mk = || sim(v).personal(5, "DL1ABC", "Weg damit", "x");
        run_ok(v, mk(), &s);
        let id = all(&s, MailFolder::Inbox, "")[0].id;
        s.mail_delete_local(id).unwrap();
        let (rep, st) = run_ok(v, mk(), &s);
        let cmds = commands(&st);
        assert_eq!(cmds[..2], ["L 5", "K 5"], "{v:?}");
        assert_eq!(st.lock().unwrap().killed, vec![5]);
        assert_eq!(rep.deleted, 1);
        assert!(s.mail_of(OWN).pending_deletes().unwrap().is_empty());

        // Unter der Nummer steht eine andere Mail: kein `K`; die Nummer
        // bleibt (MBL-Boxen nummerieren nicht um), der Bericht nennt es.
        let s = store_at(v, 4);
        run_ok(v, mk(), &s);
        let id = all(&s, MailFolder::Inbox, "")[0].id;
        s.mail_delete_local(id).unwrap();
        let other = sim(v).personal(5, "DL7XYZ", "Etwas anderes", "y");
        let (rep, st) = run(v, other, &s);
        assert!(has_cmd(&st, "L 5"));
        assert!(!commands(&st).iter().any(|c| c.starts_with("K ")), "{v:?}");
        assert_eq!(rep.deleted, 0);
        assert_eq!(
            rep.errors,
            vec![
                "Funk: Löschen von „Weg damit“ übersprungen: Box zeigt unter Nr. 5 eine andere \
                 Nachricht"
                    .to_string()
            ],
            "{v:?}"
        );
        let m = s.mail_get(id).unwrap().unwrap();
        assert_eq!(m.radio_no, Some(5));
        assert_eq!(s.mail_of(OWN).pending_deletes().unwrap().len(), 1);
    }
}

#[test]
fn delete_without_radio_number_stays_pending() {
    let v = BPQ;
    let s = store_at(v, 0);
    let row = NewMail {
        folder: MailFolder::Inbox,
        board: String::new(),
        remote_id: "TCPONLY".into(),
        article_no: Some(3),
        radio_no: None,
        from_addr: "dl1abc".into(),
        to_addr: "oe2wao".into(),
        subject: "Nur TCP".into(),
        date_ms: None,
        size: 1,
        lines: 1,
        body: Some("t".into()),
        raw_headers: String::new(),
        unread: false,
        raw: None,
    };
    let id = s.mail_of(OWN).insert(&row).unwrap().unwrap();
    s.mail_delete_local(id).unwrap();
    let (rep, st) = run_ok(v, sim(v), &s);
    assert!(!commands(&st).iter().any(|c| c.starts_with("K ")));
    assert_eq!(s.mail_of(OWN).pending_deletes().unwrap().len(), 1);
    assert_eq!(
        rep.hints,
        vec!["Funk: 1 Löschung(en) warten – Nummer in der Box unbekannt".to_string()]
    );
}

// ------------------------------------------------------------ Anmeldung

#[test]
fn new_user_answers_name() {
    let s = store_at(BPQ, 0);
    let (_, st) = run_ok(BPQ, sim(BPQ).new_user(), &s);
    assert_eq!(st.lock().unwrap().answers, vec!["Mike"]);
    assert!(has_cmd(&st, "LL 1"));
    for v in [FBB_EN, FBB_DE] {
        let s = store_at(v, 0);
        let (_, st) = run_ok(v, sim(v).new_user(), &s);
        assert_eq!(
            st.lock().unwrap().answers,
            vec!["Mike", "Salzburg", "OE0BOX", "-"],
            "{v:?}"
        );
        assert!(has_cmd(&st, "LL 1"));
    }
    // Ohne Heimat-Box: Box-Rufzeichen ohne SSID
    let s = store_at(FBB_EN, 0);
    let o = RadioOptions {
        box_call: "OE0BOX-8".into(),
        ..opts()
    };
    let st_answers = StationAnswers {
        name: "Mike".into(),
        qth: "Salzburg".into(),
        ..StationAnswers::default()
    };
    let (_, st) = run_full(
        FBB_EN,
        sim(FBB_EN).new_user(),
        &s,
        &o,
        &st_answers,
        &|_, _| {},
    );
    assert_eq!(
        st.lock().unwrap().answers,
        vec!["Mike", "Salzburg", "OE0BOX", "-"]
    );
}

/// Fehlende Angabe beim ersten Besuch: keine Zeile an die Box (sie wäre
/// die Antwort und änderte das Konto), der Lauf trennt selbst.
#[test]
fn missing_name_aborts() {
    let no_name = StationAnswers::default();
    let no_qth = StationAnswers {
        name: "Mike".into(),
        ..StationAnswers::default()
    };
    let cases = [
        (BPQ, &no_name, NAME_MISSING, 0),
        (FBB_EN, &no_name, NAME_MISSING, 0),
        (FBB_DE, &no_qth, QTH_MISSING, 1),
    ];
    for (v, answers, text, answered) in cases {
        let s = store_at(v, 0);
        s.mail_of(OWN).queue("DL1ABC", "Hallo", "Text").unwrap();
        let sim = sim(v).new_user();
        let state = sim.state();
        let mut link = sim.link();
        let abort = AtomicBool::new(false);
        let p = profile(v);
        let mut rep = SyncReport::default();
        {
            let mut d = Dialog::new(&mut link, &abort);
            run_mbl_sync(
                &mut d,
                &*p,
                &sid(v),
                &s,
                &opts(),
                answers,
                now(),
                &abort,
                &|_| {},
                &|_| {},
                timing(),
                &mut rep,
            );
        }
        // Der Lauf selbst hat getrennt (kein `link.close()` hier).
        let st = state.lock().unwrap();
        assert!(st.closed, "{v:?}");
        assert_eq!(rep.errors, vec![format!("Funk: {text}")], "{v:?}");
        assert_eq!(rep.sent, 0);
        assert_eq!(st.answers.len(), answered, "{v:?}: {:?}", st.answers);
        assert!(st.commands.is_empty());
        if answered == 0 {
            assert_eq!(link.bytes().0, 0, "{v:?}: Zeile an die Box gesendet");
        }
    }
}

#[test]
fn custom_prompt_is_pinned() {
    for v in BOTH {
        let s = store_at(v, 0);
        let sim = sim(v)
            .custom_prompt("Mailbox OE0BOX bereit>")
            .personal(1, "DL1ABC", "Eins", "x");
        let (rep, _) = run_ok(v, sim, &s);
        assert_eq!(rep.new_personal, 1);
    }
}

#[test]
fn changing_prompt_is_accepted() {
    // Benutzerzahl und Rubrik im Prompt wechseln bei jeder Antwort.
    for v in BOTH {
        for prompt in ["{n} Benutzer, Mailbox bereit>", "{w} de OE0BOX>"] {
            let s = store_at(v, 0);
            let sim = sim(v)
                .custom_prompt(prompt)
                .personal(1, "DL1ABC", "Eins", "x")
                .personal(2, "DL1ABC", "Zwei", "y");
            let (rep, _) = run_ok(v, sim, &s);
            assert_eq!(rep.new_personal, 2, "{v:?} {prompt}");
            assert!(rep.errors.is_empty(), "{v:?} {prompt}: {:?}", rep.errors);
        }
    }
}

#[test]
fn box_change_resets_numbers() {
    for v in BOTH {
        let s = Store::open_memory().unwrap();
        s.mail_of(OWN).set_radio_box("bpq:OE9OLD").unwrap();
        s.mail_of(OWN).set_radio_high(5000).unwrap();
        let row = NewMail {
            folder: MailFolder::Inbox,
            board: String::new(),
            remote_id: "OLD7".into(),
            article_no: None,
            radio_no: Some(7),
            from_addr: "dl1abc".into(),
            to_addr: "oe2wao".into(),
            subject: "Alt".into(),
            date_ms: None,
            size: 1,
            lines: 1,
            body: Some("t".into()),
            raw_headers: String::new(),
            unread: false,
            raw: None,
        };
        let id = s.mail_of(OWN).insert(&row).unwrap().unwrap();
        let sim = sim(v).personal(7, "DL1ABC", "Neu sieben", "n");
        let (rep, st) = run_ok(v, sim, &s);
        assert!(has_cmd(&st, "L 1-"), "{v:?}");
        assert_eq!(rep.new_personal, 1);
        assert_eq!(s.mail_of(OWN).radio_box().unwrap(), Some(box_id(v)));
        assert_eq!(s.mail_of(OWN).radio_high().unwrap(), Some(7));
        assert_eq!(s.mail_get(id).unwrap().unwrap().radio_no, None);
    }
}

// ------------------------------------------------------------ Fehler

#[test]
fn box_error_stops_commands() {
    for v in ALL3 {
        let s = Store::open_memory().unwrap();
        let sim = sim(v)
            .personal(1000, "DL1ABC", "Neu", "x")
            .invalid_on("L 901-");
        let (rep, st) = run(v, sim, &s);
        assert_eq!(commands(&st), vec!["LL 1", "L 901-", "B"], "{v:?}");
        assert_eq!(rep.errors.len(), 1, "{:?}", rep.errors);
        assert!(rep.errors[0].contains("L 901-"), "{:?}", rep.errors);
        assert_eq!(s.mail_of(OWN).radio_high().unwrap(), None);
    }
}

#[test]
fn paging_answered() {
    for v in ALL3 {
        let s = store_at(v, 0);
        let mut sim = sim(v).paging(3);
        for n in 1..=6 {
            sim = sim.personal(
                n,
                "DL1ABC",
                &format!("Mail {n}"),
                "Zeile 1\nZeile 2\nZeile 3\nZeile 4\nZeile 5",
            );
        }
        let (rep, st) = run_ok(v, sim, &s);
        assert_eq!(rep.new_personal, 6, "{v:?}");
        assert!(has_cmd(&st, ""), "{v:?}");
        let inbox = all(&s, MailFolder::Inbox, "");
        assert!(inbox
            .iter()
            .all(|m| m.body.as_deref() == Some("Zeile 1\nZeile 2\nZeile 3\nZeile 4\nZeile 5")));
    }
}

#[test]
fn fbb_lc_filter_hint() {
    for v in [FBB_EN, FBB_DE] {
        let s = store_at(v, 0);
        subscribe(&s, "ALL");
        let sim = sim(v)
            .lc_filter("DX")
            .bulletin(1, "ALL", "F6ABC", "Fehlt", "x")
            .bulletin(2, "DX", "N1ABC", "DX news", "y");
        let (rep, _) = run_ok(v, sim, &s);
        assert_eq!(rep.hints.len(), 1, "{:?}", rep.hints);
        assert!(
            rep.hints[0].contains("Rubrikenfilter (LC DX)"),
            "{:?}",
            rep.hints
        );
    }
    let s = store_at(FBB_EN, 0);
    let (rep, _) = run_ok(
        FBB_EN,
        sim(FBB_EN).bulletin(1, "ALL", "F6ABC", "x", "y"),
        &s,
    );
    assert!(rep.hints.is_empty());
}

#[test]
fn fetch_scope_only_pending() {
    for v in BOTH {
        let s = store_at(v, 0);
        let row = NewMail {
            folder: MailFolder::Board,
            board: "ALL".into(),
            remote_id: format!("ALL:{}#3", tag(v)),
            article_no: None,
            radio_no: Some(3),
            from_addr: "F6ABC".into(),
            to_addr: "ALL".into(),
            subject: "Test bulletin".into(),
            date_ms: None,
            size: 0,
            lines: 0,
            body: None,
            raw_headers: String::new(),
            unread: true,
            raw: None,
        };
        let id = s.mail_of(OWN).insert(&row).unwrap().unwrap();
        s.mail_set_fetch_pending(id, true).unwrap();
        // Nicht freigegeben: bleibt im Postausgang
        s.mail_of(OWN).queue("DL1ABC", "Später", "x").unwrap();
        let o = RadioOptions {
            scope: RadioScope::Fetch,
            ..opts()
        };
        let sim = sim(v)
            .personal(2, "DL1ABC", "Nicht holen", "x")
            .bulletin(3, "ALL", "F6ABC", "Test bulletin", "Bulletin-Text")
            .bid(3, "B3ALL");
        let (rep, st) = run_full(v, sim, &s, &o, &station(), &|_, _| {});
        assert_eq!(rep.errors, Vec::<String>::new());
        assert_eq!(commands(&st), vec!["R 3", "B"], "{v:?}");
        let m = all(&s, MailFolder::Board, "ALL");
        assert_eq!(m.len(), 1);
        assert_eq!(m[0].body.as_deref(), Some("Bulletin-Text"), "{v:?}");
        assert_eq!(m[0].remote_id, "B3ALL");
        assert!(!m[0].fetch_pending);
        assert_eq!(all(&s, MailFolder::Outbox, "").len(), 1);
        assert!(all(&s, MailFolder::Inbox, "").is_empty());
    }
}

#[test]
fn link_drop_mid_read_keeps_unread_for_next_run() {
    let v = BPQ;
    let big = "Lange Zeile mit Text\n".repeat(100);
    let mk = || {
        sim(v)
            .personal(1, "DL1ABC", "Eins", "kurz")
            .personal(2, "DL1ABC", "Zwei", &big)
            .personal(3, "DL1ABC", "Drei", "kurz")
    };
    // Bytes bis einschließlich `R 1` messen
    let mut probe = mk().link();
    let abort = AtomicBool::new(false);
    {
        let mut d = Dialog::new(&mut probe, &abort);
        let pr = |b: &str| b.trim_end().ends_with("de OE0BOX>");
        let q = Duration::from_millis(30);
        let i = Duration::from_secs(1);
        d.wait_quiet(&pr, q, i).unwrap();
        for c in ["LL 1", "L 1-", "R 1"] {
            d.send(c).unwrap();
            d.wait_quiet(&pr, q, i).unwrap();
        }
    }
    let (_, rx) = probe.bytes();
    let s = Store::open_memory().unwrap();
    let (rep, _) = run(v, mk().drop_after_bytes(rx as usize + 300), &s);
    assert_eq!(rep.errors.len(), 1, "{:?}", rep.errors);
    assert!(rep.errors[0].contains("getrennt"), "{:?}", rep.errors);
    assert_eq!(s.mail_of(OWN).radio_high().unwrap(), Some(1));
    let (rep, st) = run_ok(v, mk(), &s);
    assert!(has_cmd(&st, "L 2-"));
    assert_eq!(rep.new_personal, 2);
}

#[test]
fn known_rubric_with_digit_is_sent_as_bulletin() {
    let v = BPQ;
    let s = store_at(v, 0);
    // bekannt, nicht abonniert
    s.mail_of(OWN).subscribe("70CM", false, 30, now()).unwrap();
    s.mail_of(OWN).queue("70CM @ OE", "Relais", "Text").unwrap();
    s.mail_of(OWN).queue("OE2WAO", "An mich", "Text").unwrap();
    let (rep, st) = run_ok(v, sim(v), &s);
    assert_eq!(rep.sent, 2);
    assert!(has_cmd(&st, "SB 70CM @ OE"));
    assert!(has_cmd(&st, "SP OE2WAO"));
}

#[test]
fn delete_of_mail_gone_from_box_is_done() {
    for v in BOTH {
        let s = store_at(v, 4);
        run_ok(v, sim(v).personal(5, "DL1ABC", "Weg damit", "x"), &s);
        let id = all(&s, MailFolder::Inbox, "")[0].id;
        s.mail_delete_local(id).unwrap();
        // Box hat Nummer 5 nicht mehr
        let (rep, st) = run_ok(v, sim(v).personal(6, "DL1ABC", "Neu", "y"), &s);
        assert!(has_cmd(&st, "L 5"), "{v:?}");
        assert!(!commands(&st).iter().any(|c| c.starts_with("K ")));
        assert_eq!(rep.deleted, 0);
        assert!(
            s.mail_of(OWN).pending_deletes().unwrap().is_empty(),
            "{v:?}"
        );
        // Lauf geht weiter
        assert!(has_cmd(&st, "R 6"));
    }
}

#[test]
fn kill_refusal_is_reported_and_run_continues() {
    for v in BOTH {
        let s = store_at(v, 10);
        let row = NewMail {
            folder: MailFolder::Inbox,
            board: String::new(),
            remote_id: "X3".into(),
            article_no: None,
            radio_no: Some(3),
            from_addr: "F6ABC".into(),
            to_addr: "ALL".into(),
            subject: "Info".into(),
            date_ms: None,
            size: 1,
            lines: 1,
            body: Some("t".into()),
            raw_headers: String::new(),
            unread: false,
            raw: None,
        };
        let id = s.mail_of(OWN).insert(&row).unwrap().unwrap();
        s.mail_delete_local(id).unwrap();
        let sim = sim(v)
            .bulletin(3, "ALL", "F6ABC", "Info", "fremd")
            .personal(11, "DL1ABC", "Neu", "y");
        let (rep, st) = run(v, sim, &s);
        assert!(has_cmd(&st, "K 3"), "{v:?}");
        assert_eq!(rep.errors.len(), 1, "{:?}", rep.errors);
        assert!(rep.errors[0].contains("abgelehnt"), "{:?}", rep.errors);
        assert!(has_cmd(&st, "R 11"), "{v:?}");
        assert_eq!(s.mail_of(OWN).pending_deletes().unwrap().len(), 1);
    }
}

#[test]
fn pending_fetch_of_expired_bulletin_continues() {
    for v in [BPQ, FBB_EN, FBB_DE] {
        let s = store_at(v, 0);
        let mut ids = vec![];
        for (n, subj) in [(3, "Abgelaufen"), (4, "Noch da")] {
            let row = NewMail {
                folder: MailFolder::Board,
                board: "ALL".into(),
                remote_id: format!("ALL:{}#{n}", tag(v)),
                article_no: None,
                radio_no: Some(n),
                from_addr: "F6ABC".into(),
                to_addr: "ALL".into(),
                subject: subj.into(),
                date_ms: None,
                size: 0,
                lines: 0,
                body: None,
                raw_headers: String::new(),
                unread: true,
                raw: None,
            };
            let id = s.mail_of(OWN).insert(&row).unwrap().unwrap();
            s.mail_set_fetch_pending(id, true).unwrap();
            ids.push(id);
        }
        let o = RadioOptions {
            scope: RadioScope::Fetch,
            ..opts()
        };
        let sim = sim(v).bulletin(4, "ALL", "F6ABC", "Noch da", "Text");
        let (rep, st) = run_full(v, sim, &s, &o, &station(), &|_, _| {});
        assert_eq!(commands(&st), vec!["R 3", "R 4", "B"], "{v:?}");
        assert_eq!(rep.errors.len(), 1, "{:?}", rep.errors);
        let a = s.mail_get(ids[0]).unwrap().unwrap();
        assert!(!a.fetch_pending);
        assert!(a.body.is_none());
        let b = s.mail_get(ids[1]).unwrap().unwrap();
        assert_eq!(b.body.as_deref(), Some("Text"), "{v:?}");
    }
}

/// Kennung des Box-Typs in Ersatzkennungen (`ALL:bpq#3`).
fn tag(v: V) -> &'static str {
    match v.0 {
        MblKind::Bpq => "bpq",
        MblKind::Fbb => "fbb",
    }
}

/// Ersatzkennungen der MBL-Titel stoßen nicht mit `GROUP#n` der
/// OpenBCM-Box (über TCP/Funk) zusammen; die BID ersetzt sie beim Holen.
#[test]
fn fallback_ids_do_not_collide_with_openbcm() {
    for v in BOTH {
        let s = store_at(v, 0);
        subscribe(&s, "ALL");
        // Titel aus der OpenBCM-Box (andere Nummerierung).
        let row = NewMail {
            folder: MailFolder::Board,
            board: "ALL".into(),
            remote_id: "ALL#3".into(),
            article_no: Some(3),
            radio_no: None,
            from_addr: "OE5ABC".into(),
            to_addr: "ALL".into(),
            subject: "Andere Box".into(),
            date_ms: None,
            size: 0,
            lines: 0,
            body: None,
            raw_headers: String::new(),
            unread: true,
            raw: None,
        };
        s.mail_of(OWN).insert(&row).unwrap().unwrap();
        let first = sim(v).bulletin(3, "ALL", "F6ABC", "Drei", "3");
        let (rep, _) = run_ok(v, first, &s);
        assert_eq!(rep.new_board, 1, "{v:?}");
        let titles = all(&s, MailFolder::Board, "ALL");
        assert_eq!(titles.len(), 2, "{v:?}");
        let mbl = titles
            .iter()
            .find(|m| m.remote_id == format!("ALL:{}#3", tag(v)))
            .expect("MBL-Titel");
        assert_eq!(mbl.radio_no, Some(3));
        // Holen: die BID ersetzt die Ersatzkennung.
        s.mail_set_fetch_pending(mbl.id, true).unwrap();
        let o = RadioOptions {
            scope: RadioScope::Fetch,
            ..opts()
        };
        let sim2 = sim(v)
            .bulletin(3, "ALL", "F6ABC", "Drei", "3")
            .bid(3, "B3ALL");
        let (rep, _) = run_full(v, sim2, &s, &o, &station(), &|_, _| {});
        assert_eq!(rep.errors, Vec::<String>::new(), "{v:?}");
        let titles = all(&s, MailFolder::Board, "ALL");
        assert!(titles.iter().any(|m| m.remote_id == "B3ALL"), "{v:?}");
        assert!(titles.iter().any(|m| m.remote_id == "ALL#3"), "{v:?}");
    }
}

/// Stellt die Box dieselbe Frage gleich noch einmal (Antwort nicht
/// angenommen), keine zweite Antwort und kein `B`: nur trennen.
#[test]
fn repeated_question_hangs_up() {
    for (v, q, want) in [
        (FBB_EN, 2, vec!["Mike", "Salzburg", "OE0BOX"]),
        (FBB_DE, 2, vec!["Mike", "Salzburg", "OE0BOX"]),
        (BPQ, 0, vec!["Mike"]),
    ] {
        let s = store_at(v, 0);
        let sim = sim(v).new_user().reject_answer(q);
        let (rep, st) = run(v, sim, &s);
        assert_eq!(rep.errors.len(), 1, "{v:?} {:?}", rep.errors);
        assert!(rep.errors[0].contains("erneut"), "{:?}", rep.errors);
        let st = st.lock().unwrap();
        assert_eq!(st.answers, want, "{v:?}");
        assert!(st.commands.is_empty(), "{v:?} {:?}", st.commands);
    }
}

/// Über TCP geholte Mail, über die BID der Funk-Nummer zugeordnet: Datum
/// aus POP3 weicht ab (Zeitzone, Mitternacht). Bis zu einem Tag Abstand
/// passt sie über Absender und Betreff-Anfang; mehr nicht.
#[test]
fn delete_of_bid_matched_mail_tolerates_date() {
    use chrono::TimeZone;
    for v in BOTH {
        for (day, hour, kills) in [(10, 0, true), (8, 23, true), (12, 9, false)] {
            let s = store_at(v, 5);
            let date = chrono::Utc
                .with_ymd_and_hms(2026, 12, day, hour, 30, 0)
                .unwrap()
                .timestamp_millis();
            let row = NewMail {
                folder: MailFolder::Inbox,
                board: String::new(),
                remote_id: "B5BID".into(),
                article_no: Some(17),
                radio_no: Some(5),
                from_addr: "DL1ABC@OE0BOX.#SBG.AUT.EU".into(),
                to_addr: "OE2WAO".into(),
                subject: "Weg damit".into(),
                date_ms: Some(date),
                size: 1,
                lines: 1,
                body: Some("x".into()),
                raw_headers: String::new(),
                unread: false,
                raw: None,
            };
            let id = s.mail_of(OWN).insert(&row).unwrap().unwrap();
            s.mail_delete_local(id).unwrap();
            let (rep, st) = run(v, sim(v).personal(5, "DL1ABC", "Weg damit", "x"), &s);
            assert_eq!(has_cmd(&st, "K 5"), kills, "{v:?} {day}");
            assert_eq!(rep.errors.is_empty(), kills, "{v:?} {day} {:?}", rep.errors);
            assert_eq!(
                s.mail_of(OWN).pending_deletes().unwrap().is_empty(),
                kills,
                "{v:?} {day}"
            );
        }
    }
}
