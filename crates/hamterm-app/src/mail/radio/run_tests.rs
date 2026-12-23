//! Abgleich über Funk gegen die simulierte OpenBCM-Box (`BcmSim`) und
//! `Store::open_memory()`.

use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use super::bcmsim::{BcmSim, BcmState};
use super::link::BoxLink;
use super::run::*;
use crate::mail::sync::{SyncReport, SyncRoute};
use crate::store::mail::{MailFolder, MailMessage, NewMail};
use crate::store::Store;

const OWN: &str = "OE2WAO";
const GROUP: &str = "ampr.bbs.vereine.oevsv";
const DAY: i64 = 86_400_000;

fn now() -> i64 {
    chrono::NaiveDate::from_ymd_opt(2026, 12, 5)
        .unwrap()
        .and_hms_opt(12, 0, 0)
        .unwrap()
        .and_utc()
        .timestamp_millis()
}

/// `dd.mm.yy hh:mm` (UTC) als ms.
fn ms(date: &str, time: &str) -> i64 {
    let dt =
        chrono::NaiveDateTime::parse_from_str(&format!("{date} {time}"), "%d.%m.%y %H:%M").unwrap();
    dt.and_utc().timestamp_millis()
}

fn timing() -> Timing {
    Timing {
        login: Duration::from_millis(300),
        command: Duration::from_millis(300),
        quit: Duration::from_millis(300),
        quiet: Duration::from_millis(30),
    }
}

fn opts(n: u32) -> RadioOptions {
    RadioOptions {
        own_call: OWN.into(),
        board_titles: n,
        scope: RadioScope::Full,
        box_call: String::new(),
        box_type: crate::settings::BoxType::OpenBcm,
        station: StationAnswers::default(),
    }
}

fn sim() -> BcmSim {
    BcmSim::new(OWN, "OE0BOX")
}

fn run_n(sim: BcmSim, s: &Store, n: u32) -> (SyncReport, Arc<Mutex<BcmState>>) {
    let state = sim.state();
    let mut link = sim.link();
    let abort = AtomicBool::new(false);
    let rep = run_radio_sync_with(&mut link, s, &opts(n), now(), &abort, &|_| {}, timing());
    (rep, state)
}

fn run(sim: BcmSim, s: &Store) -> (SyncReport, Arc<Mutex<BcmState>>) {
    run_n(sim, s, 30)
}

fn commands(st: &Arc<Mutex<BcmState>>) -> Vec<String> {
    st.lock().unwrap().commands.clone()
}

fn has_cmd(st: &Arc<Mutex<BcmState>>, c: &str) -> bool {
    commands(st).iter().any(|x| x == c)
}

fn all(s: &Store, folder: MailFolder, board: &str) -> Vec<MailMessage> {
    s.mail_of("OE2WAO")
        .list(folder, board, "", 1000)
        .unwrap()
        .into_iter()
        .map(|m| s.mail_get(m.id).unwrap().unwrap())
        .collect()
}

fn by_rid(v: &[MailMessage], rid: &str) -> MailMessage {
    v.iter()
        .find(|m| m.remote_id == rid)
        .unwrap_or_else(|| panic!("{rid} fehlt in {v:#?}"))
        .clone()
}

#[allow(clippy::too_many_arguments)]
fn inbox_row(
    rid: &str,
    no: Option<i64>,
    from: &str,
    subject: &str,
    date: &str,
    time: &str,
    body: &str,
) -> NewMail {
    NewMail {
        folder: MailFolder::Inbox,
        board: String::new(),
        remote_id: rid.into(),
        article_no: no,
        radio_no: None,
        from_addr: from.into(),
        to_addr: "oe2wao@oe0box".into(),
        subject: subject.into(),
        date_ms: Some(ms(date, time)),
        size: body.len() as i64,
        lines: body.lines().count() as i64,
        body: Some(body.into()),
        raw_headers: String::new(),
        unread: false,
        raw: None,
    }
}

fn board_sim(range: std::ops::RangeInclusive<i64>) -> BcmSim {
    let mut s = sim();
    for n in range {
        s = s.board(
            "VEREINE/OEVSV",
            n,
            "OE5ZYW",
            "01.12.26",
            &format!("Beitrag {n}"),
            &format!("Text {n}"),
            &format!("B{n:03}OE0BOX"),
        );
    }
    s
}

fn subscribe(s: &Store, group: &str, last: i64) {
    s.mail_of("OE2WAO")
        .subscribe(group, true, 30, now() - DAY)
        .unwrap();
    s.mail_of("OE2WAO").group_set_last(group, last).unwrap();
}

// ------------------------------------------------------------ persönlich

#[test]
fn first_run_reads_unread_and_lists_read_titles() {
    let sim = sim()
        .personal(
            1, 'R', "OE5ZYX", "28.11.26", "10:00", "Alt eins", "a\nb", "MID1",
        )
        .personal(
            2, 'r', "OE1ABC", "29.11.26", "11:00", "Alt zwei", "c", "MID2",
        )
        .personal(
            3,
            ')',
            "OE5ZYX",
            "04.12.26",
            "09:15",
            "Neu",
            "Neuer Text\nZeile 2",
            "MID3",
        );
    let s = Store::open_memory().unwrap();
    let (rep, st) = run(sim, &s);
    assert_eq!(rep.errors, Vec::<String>::new());
    assert_eq!(rep.route, SyncRoute::Radio);
    assert_eq!(rep.new_personal, 3);
    let v = all(&s, MailFolder::Inbox, "");
    assert_eq!(v.len(), 3);
    let neu = by_rid(&v, "MID3");
    assert_eq!(neu.body.as_deref(), Some("Neuer Text\nZeile 2"));
    assert_eq!(neu.article_no, Some(3));
    assert_eq!(neu.subject, "Neu");
    assert!(neu.unread);
    let alt = by_rid(&v, "OE2WAO#1");
    assert_eq!(alt.body, None);
    assert_eq!(alt.article_no, Some(1));
    assert_eq!(alt.subject, "Alt eins");
    assert_eq!(alt.date_ms, Some(ms("28.11.26", "10:00")));
    assert!(!alt.unread);
    assert_eq!(by_rid(&v, "OE2WAO#2").body, None);
    assert!(has_cmd(&st, "D OE2WAO -30"));
    assert!(has_cmd(&st, "R OE2WAO 3"));
    assert!(!commands(&st).iter().any(|c| c.starts_with("R OE2WAO 1")));
    // Abschluss: Q, getrennt, Bytes gezählt
    assert_eq!(commands(&st).last().map(String::as_str), Some("Q"));
    assert!(st.lock().unwrap().closed);
    assert!(rep.rx_bytes > 0 && rep.tx_bytes > 0);
}

#[test]
fn next_run_lists_only_after_highest_number() {
    let s = Store::open_memory().unwrap();
    s.mail_of("OE2WAO")
        .insert(&inbox_row(
            "MID3",
            Some(3),
            "OE5ZYX",
            "Alt",
            "01.12.26",
            "08:00",
            "x",
        ))
        .unwrap();
    let sim = sim()
        .personal(3, 'R', "OE5ZYX", "01.12.26", "08:00", "Alt", "x", "MID3")
        .personal(
            4, ')', "OE1ABC", "04.12.26", "10:00", "Vier", "vier", "MID4",
        )
        .personal(
            5, 'R', "OE1ABC", "04.12.26", "11:00", "Fünf", "fünf", "MID5",
        );
    let (rep, st) = run(sim, &s);
    assert_eq!(rep.errors, Vec::<String>::new());
    assert!(has_cmd(&st, "D OE2WAO 4-"));
    // nach dem ersten Lauf werden alle neuen ganz gelesen, in einem Befehl
    assert!(has_cmd(&st, "R OE2WAO 4-5"));
    assert_eq!(rep.new_personal, 2);
    let v = all(&s, MailFolder::Inbox, "");
    assert_eq!(by_rid(&v, "MID5").body.as_deref(), Some("fünf"));
    assert_eq!(by_rid(&v, "MID4").article_no, Some(4));
}

#[test]
fn skips_mail_known_from_tcp() {
    let s = Store::open_memory().unwrap();
    s.mail_of("OE2WAO")
        .insert(&inbox_row(
            "TB[OE0BOX01Z",
            None,
            "<oe5zyx@oe0box.#oe2.aut.eu>",
            "Testnachricht",
            "29.11.26",
            "16:38",
            "Dies ist ein Test.\nZweite Zeile.",
        ))
        .unwrap();
    let sim = sim().personal(
        7,
        ')',
        "OE5ZYX",
        "29.11.26",
        "16:38",
        "Testnachricht",
        "Dies ist ein Test.\nZweite Zeile.",
        "TB[OE0BOX01Z",
    );
    let (rep, st) = run(sim, &s);
    assert_eq!(rep.errors, Vec::<String>::new());
    assert!(!commands(&st).iter().any(|c| c.starts_with("R ")));
    let v = all(&s, MailFolder::Inbox, "");
    assert_eq!(v.len(), 1);
    assert_eq!(v[0].article_no, Some(7));
    assert_eq!(rep.new_personal, 0);
}

#[test]
fn duplicate_mid_gets_number_and_is_not_reread() {
    // Gleiche MID schon da, aber Liste passt nicht (anderer Betreff lokal):
    // wird einmal gelesen, still übersprungen, Nummer übernommen.
    let s = Store::open_memory().unwrap();
    s.mail_of("OE2WAO")
        .insert(&inbox_row(
            "MID9", None, "OE5ZYX", "Anders", "01.12.26", "08:00", "x",
        ))
        .unwrap();
    let mk = || sim().personal(9, ')', "OE5ZYX", "01.12.26", "08:00", "Neu", "x", "MID9");
    let (rep, _) = run(mk(), &s);
    assert_eq!(rep.new_personal, 0);
    let v = all(&s, MailFolder::Inbox, "");
    assert_eq!(v.len(), 1);
    assert_eq!(v[0].article_no, Some(9));
    let (_, st) = run(mk(), &s);
    assert!(has_cmd(&st, "D OE2WAO 10-"));
}

// ------------------------------------------------------------ Postausgang

#[test]
fn sends_outbox_and_marks_sent() {
    let s = Store::open_memory().unwrap();
    let id = s
        .mail_of("OE2WAO")
        .queue("oe1abc @ oe9box", "Hallo Welt", "Zeile 1\n/EX\nZeile 3")
        .unwrap();
    let (rep, st) = run(sim(), &s);
    assert_eq!(rep.errors, Vec::<String>::new());
    assert_eq!(rep.sent, 1);
    let sent = st.lock().unwrap().sent.clone();
    assert_eq!(sent.len(), 1);
    assert_eq!(sent[0].to, "OE1ABC");
    assert_eq!(sent[0].subject, "Hallo Welt");
    assert_eq!(sent[0].body, "Zeile 1\n /EX\nZeile 3");
    assert!(has_cmd(&st, "S OE1ABC @ OE9BOX"));
    assert_eq!(s.mail_get(id).unwrap().unwrap().folder, MailFolder::Sent);
}

#[test]
fn subject_is_shortened_and_defused() {
    assert_eq!(radio_subject("#Test"), " #Test");
    assert_eq!(radio_subject("<x"), " <x");
    assert_eq!(radio_subject("Normal"), "Normal");
    assert_eq!(radio_subject(&"a".repeat(100)).chars().count(), 79);
    assert_eq!(
        radio_subject(&format!("@{}", "b".repeat(100)))
            .chars()
            .count(),
        79
    );
    assert_eq!(radio_subject("a\tb\u{7}c"), "a bc");
}

#[test]
fn send_rejected_sets_error() {
    let s = Store::open_memory().unwrap();
    let id = s.mail_of("OE2WAO").queue("OE9XYZ", "Nix", "Text").unwrap();
    let ok = s.mail_of("OE2WAO").queue("OE1ABC", "Geht", "Text").unwrap();
    let (rep, st) = run(sim().reject("OE9XYZ", "REJ - USER UNKNOWN"), &s);
    let m = s.mail_get(id).unwrap().unwrap();
    assert_eq!(m.folder, MailFolder::Outbox);
    assert_eq!(m.error.as_deref(), Some("REJ - USER UNKNOWN"));
    assert!(!m.held);
    assert_eq!(
        rep.errors,
        vec!["Funk: „Nix“: REJ - USER UNKNOWN".to_string()]
    );
    // die nächste Mail geht trotzdem
    assert_eq!(rep.sent, 1);
    assert_eq!(s.mail_get(ok).unwrap().unwrap().folder, MailFolder::Sent);
    assert!(st.lock().unwrap().closed);
}

#[test]
fn send_unconfirmed_is_not_resent() {
    let s = Store::open_memory().unwrap();
    let id = s
        .mail_of("OE2WAO")
        .queue("OE1ABC", "Unklar", "Text")
        .unwrap();
    let (rep, _) = run(sim().silent_after("/EX"), &s);
    let m = s.mail_get(id).unwrap().unwrap();
    assert_eq!(m.folder, MailFolder::Outbox);
    assert!(m.held);
    assert!(m.error.as_deref().unwrap().starts_with("Zustellung unklar"));
    assert_eq!(rep.sent, 0);
    assert!(
        rep.errors.iter().any(|e| e.starts_with("Funk: ")),
        "{:?}",
        rep.errors
    );
    // zweiter Lauf sendet sie nicht erneut
    let (rep, st) = run(sim(), &s);
    assert_eq!(rep.sent, 0);
    assert!(st.lock().unwrap().sent.is_empty());
    assert!(!commands(&st).iter().any(|c| c.starts_with("S ")));
}

#[test]
fn attachment_mail_waits_for_tcp() {
    let s = Store::open_memory().unwrap();
    let body = "--b\nContent-Type: text/plain\n\nHallo\n--b\nContent-Disposition: attachment; \
                filename=\"a.txt\"\n\nQQ==\n--b--\n";
    let id = s
        .mail_of("OE2WAO")
        .queue_mime(
            "OE1ABC",
            "Mit Anhang",
            body,
            "MIME-Version: 1.0\nContent-Type: multipart/mixed; boundary=\"b\"",
        )
        .unwrap();
    let (rep, st) = run(sim(), &s);
    assert_eq!(rep.held_for_tcp, 1);
    assert_eq!(rep.sent, 0);
    let m = s.mail_get(id).unwrap().unwrap();
    assert_eq!(m.folder, MailFolder::Outbox);
    assert!(!m.held);
    assert!(!commands(&st).iter().any(|c| c.starts_with("S ")));
}

/// Postausgangs-Mail mit Anhängen (Name, base64) als MIME.
fn queue_with_files(s: &Store, subject: &str, files: &[(&str, &str)]) -> i64 {
    let mut body = String::from("--b\nContent-Type: text/plain\n\nHallo\n\n73 de OE2WAO\n");
    for (name, b64) in files {
        body.push_str(&format!(
            "--b\nContent-Disposition: attachment; filename=\"{name}\"\n\
             Content-Transfer-Encoding: base64\n\n{b64}\n"
        ));
    }
    body.push_str("--b--\n");
    s.mail_of("OE2WAO")
        .queue_mime(
            "OE1ABC",
            subject,
            &body,
            "MIME-Version: 1.0\nContent-Type: multipart/mixed; boundary=\"b\"",
        )
        .unwrap()
}

#[test]
fn released_attachment_mail_goes_with_didadit() {
    // Freigegeben: Text im S-Dialog, statt /EX die Datei; die Box meldet
    // „N Bytes, M Zeilen … gespeichert“ (Mitschnitt 05.12.2026).
    let s = Store::open_memory().unwrap();
    let id = queue_with_files(&s, "Mit Bild", &[("bild.jpg", "QUJD")]);
    s.mail_set_fetch_pending(id, true).unwrap();
    let (rep, st) = run(sim(), &s);
    assert_eq!(rep.errors, Vec::<String>::new());
    assert_eq!((rep.sent, rep.held_for_tcp), (1, 0));
    let sent = st.lock().unwrap().sent.clone();
    assert_eq!(sent.len(), 1);
    assert_eq!(sent[0].subject, "Mit Bild");
    assert_eq!(sent[0].body, "Hallo\n\n73 de OE2WAO");
    assert_eq!(
        sent[0].file,
        Some(("bild.jpg".to_string(), b"ABC".to_vec()))
    );
    assert!(!commands(&st).iter().any(|c| c == "/EX"));
    let m = s.mail_get(id).unwrap().unwrap();
    assert_eq!(m.folder, MailFolder::Sent);
    assert!(!m.fetch_pending);
}

#[test]
fn several_attachments_go_as_one_zip() {
    let s = Store::open_memory().unwrap();
    let id = queue_with_files(&s, "Zwei", &[("a.txt", "QQ=="), ("b.txt", "Qg==")]);
    s.mail_set_fetch_pending(id, true).unwrap();
    let (rep, st) = run(sim(), &s);
    assert_eq!(rep.errors, Vec::<String>::new());
    let sent = st.lock().unwrap().sent.clone();
    let (name, data) = sent[0].file.clone().unwrap();
    assert_eq!(name, "anhang.zip");
    let mut z = zip::ZipArchive::new(std::io::Cursor::new(data)).unwrap();
    let mut names: Vec<String> = (0..z.len())
        .map(|i| z.by_index(i).unwrap().name().to_string())
        .collect();
    names.sort();
    assert_eq!(names, ["a.txt", "b.txt"]);
}

#[test]
fn fetch_scope_sends_only_released_attachment_mail() {
    // „Jetzt“ freigegeben: nur diese Mail, Textmails warten auf den Abgleich.
    let s = Store::open_memory().unwrap();
    let text = s
        .mail_of("OE2WAO")
        .queue("OE1ABC", "Nur Text", "x")
        .unwrap();
    let id = queue_with_files(&s, "Mit Bild", &[("bild.jpg", "QUJD")]);
    s.mail_set_fetch_pending(id, true).unwrap();
    let sim = sim();
    let state = sim.state();
    let mut link = sim.link();
    let abort = AtomicBool::new(false);
    let o = RadioOptions {
        scope: RadioScope::Fetch,
        ..opts(30)
    };
    let rep = run_radio_sync_with(&mut link, &s, &o, now(), &abort, &|_| {}, timing());
    assert_eq!(rep.errors, Vec::<String>::new());
    assert_eq!(rep.sent, 1);
    let sent = state.lock().unwrap().sent.clone();
    assert_eq!(sent.len(), 1);
    assert_eq!(sent[0].subject, "Mit Bild");
    assert_eq!(
        s.mail_get(text).unwrap().unwrap().folder,
        MailFolder::Outbox
    );
    assert!(!commands(&state).iter().any(|c| c.starts_with("D ")));
}

#[test]
fn sevenplus_raw_sent_bytewise() {
    let s = Store::open_memory().unwrap();
    let mut raw = b" go_7+. 001 of 001 TEST.ZIP\r\n".to_vec();
    let high: Vec<u8> = (0x80u8..=0xFC).collect();
    raw.extend_from_slice(&high);
    raw.extend_from_slice(b"\r\n stop_7+. (TEST.ZIP)\r\n");
    s.mail_of("OE2WAO")
        .queue_raw("OE1ABC", "TEST.ZIP 1/1", "Vorschau", &raw)
        .unwrap();
    let (rep, st) = run(sim(), &s);
    assert_eq!(rep.errors, Vec::<String>::new());
    assert_eq!(rep.sent, 1);
    let mut want = b" go_7+. 001 of 001 TEST.ZIP\r".to_vec();
    want.extend_from_slice(&high);
    want.extend_from_slice(b"\r stop_7+. (TEST.ZIP)\r");
    let st = st.lock().unwrap();
    assert_eq!(st.raw, want);
    let latin1: String = high.iter().map(|&b| b as char).collect();
    assert!(st.sent[0].body.contains(&latin1));
}

// ------------------------------------------------------------ Löschen

#[test]
fn erase_known_number() {
    let s = Store::open_memory().unwrap();
    let id = s
        .mail_of("OE2WAO")
        .insert(&inbox_row(
            "MID5",
            Some(5),
            "OE1ABC",
            "Weg damit",
            "03.12.26",
            "10:00",
            "x",
        ))
        .unwrap()
        .unwrap();
    s.mail_delete_local(id).unwrap();
    let sim = sim().personal(
        5,
        'R',
        "OE1ABC",
        "03.12.26",
        "10:00",
        "Weg damit",
        "x",
        "MID5",
    );
    let (rep, st) = run(sim, &s);
    assert_eq!(rep.errors, Vec::<String>::new());
    assert!(has_cmd(&st, "D OE2WAO 5"));
    assert_eq!(st.lock().unwrap().erased, vec![5]);
    assert_eq!(rep.deleted, 1);
    assert!(s.mail_of("OE2WAO").pending_deletes().unwrap().is_empty());
}

#[test]
fn erase_matches_despite_other_line_count() {
    // Beobachtet 23.12.2026: gespeichert 10 Zeilen, die Box listet 14. Die
    // Mail muss trotzdem erkannt und gelöscht werden; sonst bleibt das
    // Löschen hängen und jeder Abruf legt sie als neuen Titel an.
    let s = Store::open_memory().unwrap();
    let mut row = inbox_row(
        "MID1",
        Some(1),
        "OE1ABC",
        "Funktioniert",
        "03.12.26",
        "10:00",
        "x",
    );
    row.lines = 10;
    let id = s.mail_of("OE2WAO").insert(&row).unwrap().unwrap();
    s.mail_delete_local(id).unwrap();
    let body = "z\n".repeat(14);
    let sim = sim().personal(
        1,
        'R',
        "OE1ABC",
        "03.12.26",
        "10:00",
        "Funktioniert",
        &body,
        "MID1",
    );
    let (rep, st) = run(sim, &s);
    assert_eq!(rep.errors, Vec::<String>::new());
    assert_eq!(st.lock().unwrap().erased, vec![1]);
    assert_eq!(rep.new_personal, 0);
    assert!(s.mail_of("OE2WAO").pending_deletes().unwrap().is_empty());
}

#[test]
fn erase_checks_line_before_erasing() {
    let s = Store::open_memory().unwrap();
    let id = s
        .mail_of("OE2WAO")
        .insert(&inbox_row(
            "MID5",
            Some(5),
            "OE1ABC",
            "Meine",
            "03.12.26",
            "10:00",
            "x",
        ))
        .unwrap()
        .unwrap();
    s.mail_delete_local(id).unwrap();
    // unter Nummer 5 steht jetzt eine andere Mail
    let sim = sim().personal(5, 'R', "OE7XYZ", "04.12.26", "12:00", "Fremd", "y", "MID7");
    let (_, st) = run(sim, &s);
    assert!(!commands(&st).iter().any(|c| c.starts_with("E ")));
    assert!(st.lock().unwrap().erased.is_empty());
    let m = s.mail_get(id).unwrap().unwrap();
    assert_eq!(m.article_no, None);
    assert_eq!(s.mail_of("OE2WAO").pending_deletes().unwrap().len(), 1);
}

#[test]
fn erase_without_number_lists_once() {
    let s = Store::open_memory().unwrap();
    let id = s
        .mail_of("OE2WAO")
        .insert(&inbox_row(
            "MID4", None, "OE1ABC", "Ohne Nr", "02.12.26", "09:00", "z",
        ))
        .unwrap()
        .unwrap();
    s.mail_delete_local(id).unwrap();
    let sim = sim()
        .personal(3, 'R', "OE5ZYX", "01.12.26", "08:00", "Andere", "q", "MID3")
        .personal(
            4, 'R', "OE1ABC", "02.12.26", "09:00", "Ohne Nr", "z", "MID4",
        );
    let (rep, st) = run(sim, &s);
    assert_eq!(rep.errors, Vec::<String>::new());
    assert_eq!(commands(&st).iter().filter(|c| *c == "D OE2WAO").count(), 1);
    assert!(has_cmd(&st, "E OE2WAO 4"));
    assert_eq!(st.lock().unwrap().erased, vec![4]);
    assert_eq!(rep.deleted, 1);
}

// ------------------------------------------------------------ Rubriken

#[test]
fn records_gap_when_more_than_limit() {
    let s = Store::open_memory().unwrap();
    subscribe(&s, GROUP, 10);
    let (rep, st) = run(board_sim(1..=100), &s);
    assert_eq!(rep.errors, Vec::<String>::new());
    assert!(has_cmd(&st, "D VEREINE/OEVSV 71-"));
    let v = all(&s, MailFolder::Board, GROUP);
    let mut nos: Vec<i64> = v.iter().filter_map(|m| m.article_no).collect();
    nos.sort();
    assert_eq!(nos, (71..=100).collect::<Vec<_>>());
    assert_eq!(rep.new_board, 30);
    assert!(v.iter().all(|m| m.body.is_none()));
    assert_eq!(
        by_rid(&v, "ampr.bbs.vereine.oevsv#80").subject,
        "Beitrag 80"
    );
    let gaps = s.mail_of("OE2WAO").gaps(GROUP).unwrap();
    assert_eq!(gaps.len(), 1);
    assert_eq!((gaps[0].lo, gaps[0].hi), (11, 70));
    let g = s.mail_of("OE2WAO").groups().unwrap();
    assert_eq!(g[0].last_article, 100);
}

#[test]
fn first_board_run_takes_newest_without_gap() {
    let s = Store::open_memory().unwrap();
    subscribe(&s, GROUP, 0);
    let (_, st) = run_n(board_sim(1..=50), &s, 20);
    assert!(has_cmd(&st, "D VEREINE/OEVSV 31-"));
    assert!(s.mail_of("OE2WAO").gaps(GROUP).unwrap().is_empty());
    assert_eq!(all(&s, MailFolder::Board, GROUP).len(), 20);
}

#[test]
fn small_update_lists_from_last() {
    let s = Store::open_memory().unwrap();
    subscribe(&s, GROUP, 97);
    let (rep, st) = run(board_sim(1..=100), &s);
    assert_eq!(rep.errors, Vec::<String>::new());
    assert!(has_cmd(&st, "D VEREINE/OEVSV 98-"));
    assert_eq!(rep.new_board, 3);
    assert!(s.mail_of("OE2WAO").gaps(GROUP).unwrap().is_empty());
}

#[test]
fn old_board_titles_are_skipped() {
    let s = Store::open_memory().unwrap();
    subscribe(&s, GROUP, 0);
    let sim = sim()
        .board("VEREINE/OEVSV", 1, "OE5ZYW", "01.01.26", "Uralt", "t", "B1")
        .board(
            "VEREINE/OEVSV",
            2,
            "OE5ZYW",
            "04.12.26",
            "Frisch",
            "t",
            "B2",
        );
    let (rep, _) = run(sim, &s);
    assert_eq!(rep.new_board, 1);
    assert_eq!(all(&s, MailFolder::Board, GROUP)[0].subject, "Frisch");
}

#[test]
fn group_renamed_to_full_box_dir() {
    let s = Store::open_memory().unwrap();
    subscribe(&s, "ampr.bbs.oevsv", 0);
    let (rep, st) = run(board_sim(1..=5), &s);
    assert_eq!(rep.errors, Vec::<String>::new());
    assert!(has_cmd(&st, "D OEVSV -1"));
    let groups = s.mail_of("OE2WAO").groups().unwrap();
    assert_eq!(groups.len(), 1);
    assert_eq!(groups[0].name, GROUP);
    assert!(groups[0].subscribed);
    assert_eq!(groups[0].last_article, 5);
    assert_eq!(all(&s, MailFolder::Board, GROUP).len(), 5);
}

#[test]
fn unknown_board_is_reported_and_run_continues() {
    let s = Store::open_memory().unwrap();
    subscribe(&s, "ampr.bbs.gibtsnicht", 0);
    subscribe(&s, GROUP, 4);
    let (rep, _) = run(board_sim(1..=5), &s);
    assert_eq!(rep.errors.len(), 1, "{:?}", rep.errors);
    assert!(rep.errors[0].starts_with("Funk: Rubrik ampr.bbs.gibtsnicht"));
    assert_eq!(rep.new_board, 1);
}

#[test]
fn wanted_gap_fetches_top_block() {
    let s = Store::open_memory().unwrap();
    subscribe(&s, GROUP, 100);
    s.mail_of("OE2WAO").gap_add(GROUP, 11, 70).unwrap();
    s.mail_of("OE2WAO").gap_want(GROUP, 11, 1).unwrap();
    let (rep, st) = run(board_sim(1..=100), &s);
    assert_eq!(rep.errors, Vec::<String>::new());
    assert!(has_cmd(&st, "D VEREINE/OEVSV 41-70"));
    let v = all(&s, MailFolder::Board, GROUP);
    let mut nos: Vec<i64> = v.iter().filter_map(|m| m.article_no).collect();
    nos.sort();
    assert_eq!(nos, (41..=70).collect::<Vec<_>>());
    let gaps = s.mail_of("OE2WAO").gaps(GROUP).unwrap();
    assert_eq!(gaps.len(), 1);
    assert_eq!((gaps[0].lo, gaps[0].hi, gaps[0].want), (11, 40, 0));
}

#[test]
fn wanted_whole_gap_in_blocks() {
    let s = Store::open_memory().unwrap();
    subscribe(&s, GROUP, 250);
    s.mail_of("OE2WAO").gap_add(GROUP, 1, 230).unwrap();
    s.mail_of("OE2WAO").gap_want(GROUP, 1, 2).unwrap();
    let (rep, st) = run(board_sim(1..=250), &s);
    assert_eq!(rep.errors, Vec::<String>::new());
    assert!(has_cmd(&st, "D VEREINE/OEVSV 131-230"));
    assert!(has_cmd(&st, "D VEREINE/OEVSV 31-130"));
    assert!(has_cmd(&st, "D VEREINE/OEVSV 1-30"));
    assert_eq!(all(&s, MailFolder::Board, GROUP).len(), 230);
    assert!(s.mail_of("OE2WAO").gaps(GROUP).unwrap().is_empty());
}

// ------------------------------------------------------------ Inhalt holen

fn board_title(s: &Store, n: i64, subject: &str) -> i64 {
    s.mail_of("OE2WAO")
        .insert(&NewMail {
            folder: MailFolder::Board,
            board: GROUP.into(),
            remote_id: format!("{GROUP}#{n}"),
            article_no: Some(n),
            radio_no: None,
            from_addr: "OE5ZYW".into(),
            to_addr: "OEVSV".into(),
            subject: subject.into(),
            date_ms: Some(ms("01.12.26", "00:00")),
            size: 0,
            lines: 1,
            body: None,
            raw_headers: String::new(),
            unread: true,
            raw: None,
        })
        .unwrap()
        .unwrap()
}

#[test]
fn pending_body_fetched_and_rid_replaced() {
    let s = Store::open_memory().unwrap();
    subscribe(&s, GROUP, 100);
    let id = board_title(&s, 74, "Beitrag 74");
    s.mail_set_fetch_pending(id, true).unwrap();
    let (rep, st) = run(board_sim(1..=100), &s);
    assert_eq!(rep.errors, Vec::<String>::new());
    assert!(has_cmd(&st, "R VEREINE/OEVSV 74"));
    let m = s.mail_get(id).unwrap().unwrap();
    assert_eq!(m.body.as_deref(), Some("Text 74"));
    assert_eq!(m.remote_id, "B074OE0BOX");
    assert!(!m.fetch_pending);
    let head = s.mail_raw_headers(id).unwrap().unwrap();
    assert!(head.contains("BID : B074OE0BOX"), "{head}");
}

#[test]
fn fetch_scope_reads_only_requested_mail() {
    // „Jetzt holen“: nur `R` der angeforderten Mail, keine Listen, kein
    // Senden, kein Löschen.
    let s = Store::open_memory().unwrap();
    subscribe(&s, GROUP, 90);
    let id = board_title(&s, 74, "Beitrag 74");
    s.mail_set_fetch_pending(id, true).unwrap();
    let gone = s
        .mail_of("OE2WAO")
        .insert(&inbox_row(
            "MID5",
            Some(5),
            "OE1ABC",
            "Weg damit",
            "03.12.26",
            "10:00",
            "x",
        ))
        .unwrap()
        .unwrap();
    s.mail_delete_local(gone).unwrap();
    let sim = board_sim(1..=100).personal(
        5,
        'R',
        "OE1ABC",
        "03.12.26",
        "10:00",
        "Weg damit",
        "x",
        "MID5",
    );
    let state = sim.state();
    let mut link = sim.link();
    let abort = AtomicBool::new(false);
    let o = RadioOptions {
        scope: RadioScope::Fetch,
        ..opts(30)
    };
    let rep = run_radio_sync_with(&mut link, &s, &o, now(), &abort, &|_| {}, timing());
    assert_eq!(rep.errors, Vec::<String>::new());
    let cmds = commands(&state);
    assert_eq!(
        cmds.first().map(String::as_str),
        Some("R VEREINE/OEVSV 74"),
        "{cmds:?}"
    );
    assert!(
        !cmds
            .iter()
            .any(|c| c.starts_with("D ") || c.starts_with("E ") || c.starts_with("S ")),
        "{cmds:?}"
    );
    assert_eq!(
        s.mail_get(id).unwrap().unwrap().body.as_deref(),
        Some("Text 74")
    );
    assert_eq!(
        s.mail_of("OE2WAO").pending_deletes().unwrap().len(),
        1,
        "Löschen wartet"
    );
}

#[test]
fn pending_personal_title_merges_into_existing_mid() {
    let s = Store::open_memory().unwrap();
    // Titel aus dem ersten Funk-Lauf, dazu dieselbe Mail aus POP3 (MID),
    // die die Liste nicht zuordnen konnte.
    let pop = s
        .mail_of("OE2WAO")
        .insert(&inbox_row(
            "MID1",
            None,
            "OE5ZYX",
            "Ganz anders",
            "28.11.26",
            "10:00",
            "",
        ))
        .unwrap()
        .unwrap();
    let mut t = inbox_row(
        "OE2WAO#1",
        Some(1),
        "OE5ZYX",
        "Alt eins",
        "28.11.26",
        "10:00",
        "",
    );
    t.body = None;
    let title = s.mail_of("OE2WAO").insert(&t).unwrap().unwrap();
    s.mail_set_fetch_pending(title, true).unwrap();
    let sim = sim().personal(
        1, 'R', "OE5ZYX", "28.11.26", "10:00", "Alt eins", "a\nb", "MID1",
    );
    let (rep, st) = run(sim, &s);
    assert_eq!(rep.errors, Vec::<String>::new());
    assert!(has_cmd(&st, "R OE2WAO 1"));
    let v = all(&s, MailFolder::Inbox, "");
    assert_eq!(v.len(), 1);
    assert_eq!(v[0].id, title, "die angeforderte Zeile bleibt");
    assert_eq!(v[0].remote_id, "MID1");
    assert_eq!(v[0].article_no, Some(1));
    assert!(s.mail_get(pop).unwrap().is_none());
}

/// Titel einer persönlichen Mail (ohne Text) mit Nummer `n`.
fn inbox_title(s: &Store, n: i64, subject: &str) -> i64 {
    let mut t = inbox_row(
        &format!("OE2WAO#{n}"),
        Some(n),
        "OE2WAO",
        subject,
        "26.11.26",
        "12:39",
        "",
    );
    t.body = None;
    s.mail_of("OE2WAO").insert(&t).unwrap().unwrap()
}

/// Box mit Binärmail 116 („(BIN) test2“, MID QB1).
fn sim_bin116() -> BcmSim {
    sim()
        .personal(
            116,
            'R',
            "OE2WAO",
            "26.11.26",
            "12:39",
            "(BIN) test2",
            "Test mit Anhang\n\n73 de OE2WAO\n",
            "QB1",
        )
        .binary(116)
}

#[test]
fn empty_box_is_no_error() {
    // Keine Nachricht in der Box: kein Fehler, keine Wartezeit, nichts neu.
    let s = Store::open_memory().unwrap();
    let t0 = std::time::Instant::now();
    let (rep, st) = run(sim(), &s);
    assert_eq!(rep.errors, Vec::<String>::new());
    assert_eq!(rep.new_personal, 0);
    assert!(t0.elapsed() < Duration::from_millis(1500));
    assert!(st.lock().unwrap().closed);
}

#[test]
fn requested_binary_mail_comes_as_attachment() {
    // Angefordert: `R` mit erlaubtem DIDADIT; die Datei hängt danach an der
    // Mail, Betreff ohne „(BIN)“, Kennung = MID.
    let dir = tempfile::tempdir().unwrap();
    let s = Store::open_memory().unwrap();
    let id = inbox_title(&s, 116, "(BIN) test2");
    s.mail_set_fetch_pending(id, true).unwrap();
    let (rep, st) = run(sim_bin116().binary_dir(dir.path()), &s);
    assert_eq!(rep.errors, Vec::<String>::new());
    assert!(has_cmd(&st, "R OE2WAO 116"), "{:?}", commands(&st));
    let m = s.mail_view(id).unwrap().unwrap();
    assert_eq!(m.subject, "test2");
    assert_eq!(m.remote_id, "QB1");
    assert!(!m.fetch_pending);
    assert_eq!(m.attachments.len(), 1, "{m:#?}");
    assert_eq!(m.attachments[0].name, "bild116.png");
    // Text der Mail aus der Box, ohne Ankündigung und Erfolgsmeldung.
    let body = m.body.unwrap();
    assert!(body.contains("Test mit Anhang\n\n73 de OE2WAO"), "{body}");
    assert!(!body.contains("DIDADIT"), "{body}");
    // Die Datei steckt in der Mail; im Download-Ordner bleibt nichts liegen
    // (gespeichert wird erst auf Wunsch).
    let (_, data) = s.mail_attachment(id, 0).unwrap().unwrap();
    assert_eq!(data, b"PNG-116");
    assert!(!dir.path().join("bild116.png").exists());
}

#[test]
fn binary_mail_without_transfer_is_not_retried() {
    // Die Box überträgt nicht (bleibt stumm): Fehler, Vormerkung weg.
    let s = Store::open_memory().unwrap();
    let id = inbox_title(&s, 116, "(BIN) test2");
    s.mail_set_fetch_pending(id, true).unwrap();
    let (rep, st) = run(sim_bin116(), &s);
    assert!(has_cmd(&st, "R OE2WAO 116"));
    assert!(!rep.errors.is_empty());
    let m = s.mail_get(id).unwrap().unwrap();
    assert!(!m.fetch_pending);
    assert_eq!(m.body, None);
}

#[test]
fn binary_mail_is_never_fetched_unrequested() {
    // Ohne Anforderung: kein `R` einer Binärmail, auch nicht im ersten Lauf.
    let dir = tempfile::tempdir().unwrap();
    let s = Store::open_memory().unwrap();
    inbox_title(&s, 116, "(BIN) test2");
    let (_, st) = run(sim_bin116().binary_dir(dir.path()), &s);
    assert!(!has_cmd(&st, "R OE2WAO 116"), "{:?}", commands(&st));
}

#[test]
fn didadit_start_ends_run_and_clears_request() {
    // Ohne `(BIN)` im Titel: die Box startet DIDADIT. Der Lauf endet sofort
    // (nicht erst nach der Frist), die Mail ist gekennzeichnet und nicht
    // mehr vorgemerkt – kein Wiederholen in jedem Lauf.
    let s = Store::open_memory().unwrap();
    let id = inbox_title(&s, 116, "test2");
    s.mail_set_fetch_pending(id, true).unwrap();
    let sim = sim()
        .personal(116, 'R', "OE2WAO", "26.11.26", "12:39", "test2", "", "QB1")
        .binary(116);
    let t0 = std::time::Instant::now();
    let (rep, st) = run(sim, &s);
    assert!(has_cmd(&st, "R OE2WAO 116"));
    assert!(t0.elapsed() < Duration::from_millis(1500));
    assert!(
        rep.errors.iter().any(|e| e.contains("Binärmail")),
        "{:?}",
        rep.errors
    );
    let m = s.mail_get(id).unwrap().unwrap();
    assert!(!m.fetch_pending);
    assert_eq!(m.subject, "(BIN) test2");
    assert_eq!(m.body, None);
}

#[test]
fn requested_autobin_mail_comes_as_attachment() {
    // Konto mit BINMODE AutoBIN: die Box kündigt mit `#BIN#…` an; hamterm
    // nimmt die Datei ebenso als Anhang, der Text endet vor der Kopfzeile.
    let dir = tempfile::tempdir().unwrap();
    let s = Store::open_memory().unwrap();
    let id = inbox_title(&s, 116, "(BIN) test2");
    s.mail_set_fetch_pending(id, true).unwrap();
    let (rep, st) = run(sim_bin116().autobin().binary_dir(dir.path()), &s);
    assert_eq!(rep.errors, Vec::<String>::new());
    assert!(has_cmd(&st, "R OE2WAO 116"), "{:?}", commands(&st));
    let m = s.mail_view(id).unwrap().unwrap();
    assert_eq!(m.subject, "test2");
    assert_eq!(m.attachments.len(), 1, "{m:#?}");
    let body = m.body.unwrap();
    assert!(body.contains("Test mit Anhang\n\n73 de OE2WAO"), "{body}");
    assert!(!body.contains("#BIN#"), "{body}");
    let (_, data) = s.mail_attachment(id, 0).unwrap().unwrap();
    assert_eq!(data, b"PNG-116");
}

#[test]
fn autobin_start_ends_run_and_clears_request() {
    // Ohne `(BIN)` im Titel, Box mit AutoBIN: wie bei DIDADIT endet der Lauf
    // nach der kurzen Ruhe-Frist statt nach der Leerlauf-Frist, die Mail ist
    // gekennzeichnet und nicht mehr vorgemerkt.
    let s = Store::open_memory().unwrap();
    let id = inbox_title(&s, 116, "test2");
    s.mail_set_fetch_pending(id, true).unwrap();
    let sim = sim()
        .personal(116, 'R', "OE2WAO", "26.11.26", "12:39", "test2", "", "QB1")
        .binary(116)
        .autobin();
    let t0 = std::time::Instant::now();
    let (rep, st) = run(sim, &s);
    assert!(has_cmd(&st, "R OE2WAO 116"));
    assert!(t0.elapsed() < Duration::from_millis(1500));
    assert!(
        rep.errors.iter().any(|e| e.contains("Binärmail")),
        "{:?}",
        rep.errors
    );
    let m = s.mail_get(id).unwrap().unwrap();
    assert!(!m.fetch_pending);
    assert_eq!(m.subject, "(BIN) test2");
}

#[test]
fn new_binary_personal_mail_becomes_title() {
    // Neue Binärmail im Fach: nur Titel (ungelesen), kein `R`.
    let s = Store::open_memory().unwrap();
    inbox_3_7_9(&s);
    let sim = sim_3_7_9()
        .personal(
            10,
            ')',
            "OE1ABC",
            "04.12.26",
            "10:00",
            "(BIN) bild",
            "",
            "BIN10",
        )
        .binary(10);
    let (rep, st) = run(sim, &s);
    assert_eq!(rep.errors, Vec::<String>::new());
    assert!(!has_cmd(&st, "R OE2WAO 10"), "{:?}", commands(&st));
    assert_eq!(rep.new_personal, 1);
    let v = all(&s, MailFolder::Inbox, "");
    let b = by_rid(&v, "OE2WAO#10");
    assert!(b.unread);
    assert_eq!(b.body, None);
    assert_eq!(b.article_no, Some(10));
}

#[test]
fn pending_with_other_mail_under_number_is_dropped() {
    let s = Store::open_memory().unwrap();
    subscribe(&s, GROUP, 100);
    let id = board_title(&s, 74, "Ganz was anderes");
    s.mail_set_fetch_pending(id, true).unwrap();
    let (rep, _) = run(board_sim(1..=100), &s);
    assert_eq!(rep.errors.len(), 1, "{:?}", rep.errors);
    assert!(rep.errors[0].starts_with("Funk: "));
    let m = s.mail_get(id).unwrap().unwrap();
    assert_eq!(m.body, None);
    assert!(!m.fetch_pending);
}

// ------------------------------------------------------------ Leitung

#[test]
fn aborts_cleanly_when_link_drops_mid_read() {
    let big = "Lange Zeile mit Text\n".repeat(200);
    let mk = || {
        sim()
            .personal(
                1, ')', "OE5ZYX", "01.12.26", "08:00", "Eins", "kurz", "MID1",
            )
            .personal(2, 'R', "OE5ZYX", "02.12.26", "08:00", "Zwei", "t", "MID2")
            .personal(3, ')', "OE5ZYX", "03.12.26", "08:00", "Drei", &big, "MID3")
    };
    // Bytes bis einschließlich der Antwort auf `R OE2WAO 1` messen
    let mut probe = mk().link();
    let abort = AtomicBool::new(false);
    {
        let mut d = super::link::Dialog::new(&mut probe, &abort);
        d.wait_prompt(Duration::from_millis(300)).unwrap();
        d.command("D OE2WAO -30").unwrap();
        d.command("R OE2WAO 1").unwrap();
    }
    let (_, rx) = probe.bytes();
    let s = Store::open_memory().unwrap();
    let (rep, st) = run(mk().drop_after_bytes(rx as usize + 500), &s);
    assert_eq!(rep.errors.len(), 1, "{:?}", rep.errors);
    assert!(rep.errors[0].starts_with("Funk: "), "{:?}", rep.errors);
    assert!(rep.errors[0].contains("getrennt"), "{:?}", rep.errors);
    let v = all(&s, MailFolder::Inbox, "");
    assert_eq!(v.len(), 2, "{v:#?}");
    assert_eq!(by_rid(&v, "MID1").body.as_deref(), Some("kurz"));
    assert_eq!(by_rid(&v, "OE2WAO#2").body, None);
    assert!(!v.iter().any(|m| m.remote_id == "MID3"));
    assert_eq!(rep.new_personal, 2);
    // nach Abbruch der Leitung kein `Q` mehr
    assert!(!has_cmd(&st, "Q"));
}

#[test]
fn answers_paging_prompt() {
    let s = Store::open_memory().unwrap();
    subscribe(&s, GROUP, 0);
    let (rep, st) = run(board_sim(1..=40).paging(10), &s);
    assert_eq!(rep.errors, Vec::<String>::new());
    assert!(has_cmd(&st, "C"));
    assert_eq!(rep.new_board, 30);
}

#[test]
fn quits_through_node() {
    let s = Store::open_memory().unwrap();
    let (rep, st) = run(sim().behind_node("OE0NOD"), &s);
    assert_eq!(rep.errors, Vec::<String>::new());
    let c = commands(&st);
    assert_eq!(&c[c.len() - 2..], ["Q", "Q"]);
    assert!(st.lock().unwrap().closed);
}

#[test]
fn abort_flag_stops_and_quits() {
    let s = Store::open_memory().unwrap();
    s.mail_of("OE2WAO").queue("OE1ABC", "x", "y").unwrap();
    let sim = sim();
    let state = sim.state();
    let mut link = sim.link();
    let abort = AtomicBool::new(true);
    let rep = run_radio_sync_with(&mut link, &s, &opts(30), now(), &abort, &|_| {}, timing());
    assert_eq!(rep.errors, vec!["Funk: Abgebrochen".to_string()]);
    assert_eq!(rep.sent, 0);
    assert!(state.lock().unwrap().closed);
    assert_eq!(state.lock().unwrap().commands, vec!["Q".to_string()]);
}

#[test]
fn abort_in_first_run_does_not_lose_lower_unread() {
    let big = "Lange Zeile mit Text\n".repeat(200);
    let mk = || {
        sim()
            .personal(5, ')', "OE5ZYX", "01.12.26", "08:00", "Fünf", &big, "MID5")
            .personal(6, 'R', "OE5ZYX", "02.12.26", "08:00", "Sechs", "t", "MID6")
    };
    // Bytes bis nach der Liste messen; die Leitung bricht dann mitten in `R 5`
    let mut probe = mk().link();
    let abort = AtomicBool::new(false);
    {
        let mut d = super::link::Dialog::new(&mut probe, &abort);
        d.wait_prompt(Duration::from_millis(300)).unwrap();
        d.command("D OE2WAO -30").unwrap();
    }
    let (_, rx) = probe.bytes();
    let s = Store::open_memory().unwrap();
    let (rep, st) = run(mk().drop_after_bytes(rx as usize + 200), &s);
    assert!(has_cmd(&st, "R OE2WAO 5"));
    assert_eq!(rep.errors.len(), 1, "{:?}", rep.errors);
    // nichts über der abgebrochenen Mail gespeichert (auch kein Titel #6)
    assert!(all(&s, MailFolder::Inbox, "").is_empty());
    let (rep, st) = run(mk(), &s);
    assert_eq!(rep.errors, Vec::<String>::new());
    assert!(has_cmd(&st, "R OE2WAO 5"));
    let v = all(&s, MailFolder::Inbox, "");
    assert_eq!(v.len(), 2);
    let body = by_rid(&v, "MID5").body.unwrap();
    assert_eq!(body.trim_end(), big.trim_end());
    assert_eq!(by_rid(&v, "OE2WAO#6").body, None);
}

#[test]
fn unreadable_listed_mail_becomes_title_and_folder_continues() {
    let s = Store::open_memory().unwrap();
    s.mail_of("OE2WAO")
        .insert(&inbox_row(
            "MID3",
            Some(3),
            "OE5ZYX",
            "Alt",
            "01.12.26",
            "08:00",
            "x",
        ))
        .unwrap();
    let mk = || {
        sim()
            .personal(3, 'R', "OE5ZYX", "01.12.26", "08:00", "Alt", "x", "MID3")
            .personal(
                4, ')', "OE1ABC", "02.12.26", "09:00", "Vier", "vier", "MID4",
            )
            .personal(5, ')', "OE1ABC", "03.12.26", "09:00", "Kaputt", "k", "MID5")
            .personal(
                6, ')', "OE7XYZ", "04.12.26", "09:00", "Sechs", "sechs", "MID6",
            )
            .unreadable(5)
    };
    let (rep, st) = run(mk(), &s);
    assert!(has_cmd(&st, "R OE2WAO 4-6"));
    assert_eq!(rep.errors.len(), 1, "{:?}", rep.errors);
    assert!(rep.errors[0].contains("Nr. 5"), "{:?}", rep.errors);
    let v = all(&s, MailFolder::Inbox, "");
    assert_eq!(by_rid(&v, "MID4").article_no, Some(4));
    assert_eq!(by_rid(&v, "MID6").article_no, Some(6));
    let t = by_rid(&v, "OE2WAO#5");
    assert_eq!(t.body, None);
    assert!(t.unread);
    assert_eq!(t.subject, "Kaputt");
    // zweiter Lauf: ab 7, nichts erneut angefordert
    let (rep, st) = run(mk(), &s);
    assert_eq!(rep.errors, Vec::<String>::new());
    assert!(has_cmd(&st, "D OE2WAO 7-"));
    assert!(!commands(&st).iter().any(|c| c.starts_with("R ")));
}

#[test]
fn max_age_zero_keeps_only_today() {
    let s = Store::open_memory().unwrap();
    s.mail_of("OE2WAO")
        .subscribe(GROUP, true, 0, now() - DAY)
        .unwrap();
    let sim = sim()
        .board(
            "VEREINE/OEVSV",
            1,
            "OE5ZYW",
            "04.12.26",
            "Gestern",
            "t",
            "B1",
        )
        .board("VEREINE/OEVSV", 2, "OE5ZYW", "05.12.26", "Heute", "t", "B2");
    let (rep, _) = run(sim, &s);
    assert_eq!(rep.new_board, 1);
    let v = all(&s, MailFolder::Board, GROUP);
    assert_eq!(v.len(), 1);
    assert_eq!(v[0].subject, "Heute");
}

#[test]
fn reading_body_restores_full_subject() {
    let s = Store::open_memory().unwrap();
    subscribe(&s, GROUP, 100);
    let b = board_title(&s, 74, "Beitr");
    s.mail_set_fetch_pending(b, true).unwrap();
    let mut t = inbox_row(
        "OE2WAO#1",
        Some(1),
        "OE5ZYX",
        "Alt",
        "28.11.26",
        "10:00",
        "",
    );
    t.body = None;
    let p = s.mail_of("OE2WAO").insert(&t).unwrap().unwrap();
    s.mail_set_fetch_pending(p, true).unwrap();
    let sim = board_sim(1..=100).personal(
        1,
        'R',
        "OE5ZYX",
        "28.11.26",
        "10:00",
        "Alt eins mit langem Titel",
        "a\nb",
        "MID1",
    );
    let (rep, _) = run(sim, &s);
    assert_eq!(rep.errors, Vec::<String>::new());
    assert_eq!(s.mail_get(b).unwrap().unwrap().subject, "Beitrag 74");
    let m = s.mail_get(p).unwrap().unwrap();
    assert_eq!(m.subject, "Alt eins mit langem Titel");
    assert_eq!(m.remote_id, "MID1");
}

#[test]
fn raw_with_marker_line_waits_for_tcp() {
    let s = Store::open_memory().unwrap();
    let id = s
        .mail_of("OE2WAO")
        .queue_raw("OE1ABC", "Roh", "Vorschau", b"Zeile\r\n/EX\r\nmehr\r\n")
        .unwrap();
    let (rep, st) = run(sim(), &s);
    assert_eq!(rep.held_for_tcp, 1);
    assert_eq!(rep.sent, 0);
    assert_eq!(
        rep.errors,
        vec![
            "Funk: „Roh“ enthält eine Zeile, die die Box als Befehl lesen würde – wartet auf TCP"
                .to_string()
        ]
    );
    assert!(!commands(&st).iter().any(|c| c.starts_with("S ")));
    let m = s.mail_get(id).unwrap().unwrap();
    assert_eq!(m.folder, MailFolder::Outbox);
    assert!(!m.held);
}

#[test]
fn invalid_recipient_is_not_sent() {
    let s = Store::open_memory().unwrap();
    let id = s.mail_of("OE2WAO").queue("oe1 abc", "Falsch", "x").unwrap();
    let (rep, st) = run(sim(), &s);
    assert_eq!(rep.sent, 0);
    assert!(!commands(&st).iter().any(|c| c.starts_with("S ")));
    let m = s.mail_get(id).unwrap().unwrap();
    assert!(m.error.as_deref().unwrap().contains("ungültig"));
}

#[test]
fn sending_hook_marks_each_mail_and_sends_fresh_text() {
    let s = Store::open_memory().unwrap();
    let a = s
        .mail_of("OE2WAO")
        .queue("OE1ABC", "Erste", "eins")
        .unwrap();
    let b = s
        .mail_of("OE2WAO")
        .queue("OE1ABC", "Zweite", "zwei")
        .unwrap();
    let c = s
        .mail_of("OE2WAO")
        .queue("OE1ABC", "Dritte", "drei")
        .unwrap();
    let sim = sim();
    let state = sim.state();
    let mut link = sim.link();
    let abort = AtomicBool::new(false);
    let seen = Mutex::new(Vec::new());
    // Während „Erste“ gesendet wird, ändert der Nutzer „Zweite“ und löscht
    // „Dritte“ (beides ist erlaubt: gesperrt ist nur die Mail in Arbeit).
    let hook = |id: Option<i64>| {
        seen.lock().unwrap().push(id);
        if id == Some(a) {
            assert!(s
                .mail_update_outbox(b, "OE1ABC", "Zweite neu", "neu")
                .unwrap());
            s.mail_delete_local(c).unwrap();
        }
    };
    let rep = run_radio_sync_hooked(
        &mut link,
        &s,
        &opts(30),
        now(),
        &abort,
        &|_| {},
        &hook,
        timing(),
    );
    assert_eq!(rep.errors, Vec::<String>::new());
    assert_eq!(rep.sent, 2);
    assert_eq!(
        *seen.lock().unwrap(),
        vec![Some(a), None, Some(b), None, Some(c), None]
    );
    let sent = state.lock().unwrap().sent.clone();
    assert_eq!(sent.len(), 2);
    assert_eq!(sent[1].subject, "Zweite neu");
    assert_eq!(sent[1].body, "neu");
    assert_eq!(s.mail_get(b).unwrap().unwrap().folder, MailFolder::Sent);
}

// ------------------------------------------------------------ Umnummerierung

/// Persönliches Fach nach dem ersten Lauf: Mails unter 3, 7, 9.
fn inbox_3_7_9(s: &Store) {
    for (n, mid, subj, day) in [
        (3, "MID3", "Drei", "01.12.26"),
        (7, "MID7", "Sieben", "02.12.26"),
        (9, "MID9", "Neun", "03.12.26"),
    ] {
        s.mail_of("OE2WAO")
            .insert(&inbox_row(mid, Some(n), "OE5ZYX", subj, day, "08:00", "x"))
            .unwrap();
    }
}

fn sim_3_7_9() -> BcmSim {
    sim()
        .personal(3, 'R', "OE5ZYX", "01.12.26", "08:00", "Drei", "x", "MID3")
        .personal(7, 'R', "OE5ZYX", "02.12.26", "08:00", "Sieben", "x", "MID7")
        .personal(9, 'R', "OE5ZYX", "03.12.26", "08:00", "Neun", "x", "MID9")
}

#[test]
fn inbox_detects_renumbering() {
    // Reorganisation nach `E`: 3, 7, 9 heißen jetzt 1, 2, 3; die neue Mail 4.
    let s = Store::open_memory().unwrap();
    inbox_3_7_9(&s);
    let sim = sim_3_7_9()
        .personal(
            12, ')', "OE1ABC", "04.12.26", "10:00", "Neu", "neu", "MID12",
        )
        .reorg();
    let (rep, st) = run(sim, &s);
    assert_eq!(rep.errors, Vec::<String>::new());
    assert!(has_cmd(&st, "D OE2WAO 9"), "{:?}", commands(&st));
    assert!(has_cmd(&st, "D OE2WAO -30"));
    assert!(has_cmd(&st, "D OE2WAO 4-"));
    assert_eq!(rep.new_personal, 1);
    let v = all(&s, MailFolder::Inbox, "");
    assert_eq!(v.len(), 4);
    assert_eq!(by_rid(&v, "MID3").article_no, Some(1));
    assert_eq!(by_rid(&v, "MID7").article_no, Some(2));
    assert_eq!(by_rid(&v, "MID9").article_no, Some(3));
    let neu = by_rid(&v, "MID12");
    assert_eq!(neu.article_no, Some(4));
    assert_eq!(neu.body.as_deref(), Some("neu"));
}

#[test]
fn inbox_detects_other_mail_under_highest_number() {
    // Unter 9 steht nach der Reorganisation eine andere (neue) Mail; 3 ist
    // weg (Box-seitig gelöscht), 7 → 1.
    let s = Store::open_memory().unwrap();
    inbox_3_7_9(&s);
    let mut sim = sim()
        .personal(7, 'R', "OE5ZYX", "02.12.26", "08:00", "Sieben", "x", "MID7")
        .personal(9, 'R', "OE5ZYX", "03.12.26", "08:00", "Neun", "x", "MID9");
    for n in 10..=16 {
        sim = sim.personal(
            n,
            ')',
            "OE1ABC",
            "04.12.26",
            "10:00",
            &format!("Neu {n}"),
            "neu",
            &format!("NEU{n}"),
        );
    }
    let (rep, st) = run(sim.reorg(), &s);
    assert_eq!(rep.errors, Vec::<String>::new());
    assert!(has_cmd(&st, "D OE2WAO 9"));
    assert!(has_cmd(&st, "D OE2WAO 3-"), "{:?}", commands(&st));
    assert_eq!(rep.new_personal, 7);
    let v = all(&s, MailFolder::Inbox, "");
    assert_eq!(by_rid(&v, "MID3").article_no, None);
    assert_eq!(by_rid(&v, "MID7").article_no, Some(1));
    assert_eq!(by_rid(&v, "MID9").article_no, Some(2));
    assert_eq!(by_rid(&v, "NEU16").article_no, Some(9));
}

#[test]
fn inbox_without_renumbering_only_probes() {
    let s = Store::open_memory().unwrap();
    inbox_3_7_9(&s);
    let (rep, st) = run(sim_3_7_9(), &s);
    assert_eq!(rep.errors, Vec::<String>::new());
    assert!(has_cmd(&st, "D OE2WAO 9"));
    assert!(!has_cmd(&st, "D OE2WAO -30"));
    assert!(has_cmd(&st, "D OE2WAO 10-"));
}

#[test]
fn erasing_newest_is_no_renumbering() {
    // Die neueste Mail (9) wird gelöscht: danach gilt 7 als höchste Nummer,
    // keine Umnummerierung (kein `D OE2WAO -30`), auch nicht im nächsten Lauf.
    let s = Store::open_memory().unwrap();
    inbox_3_7_9(&s);
    let nine = by_rid(&all(&s, MailFolder::Inbox, ""), "MID9").id;
    s.mail_delete_local(nine).unwrap();
    let (rep, st) = run(sim_3_7_9(), &s);
    assert_eq!(rep.errors, Vec::<String>::new());
    assert_eq!(rep.deleted, 1);
    assert!(!has_cmd(&st, "D OE2WAO -30"), "{:?}", commands(&st));
    assert_eq!(s.mail_get(nine).unwrap().unwrap().article_no, None);
    let sim = sim()
        .personal(3, 'R', "OE5ZYX", "01.12.26", "08:00", "Drei", "x", "MID3")
        .personal(7, 'R', "OE5ZYX", "02.12.26", "08:00", "Sieben", "x", "MID7");
    let (rep, st) = run(sim, &s);
    assert_eq!(rep.errors, Vec::<String>::new());
    assert!(has_cmd(&st, "D OE2WAO 7"), "{:?}", commands(&st));
    assert!(!has_cmd(&st, "D OE2WAO -30"));
    assert!(has_cmd(&st, "D OE2WAO 8-"));
    let v = all(&s, MailFolder::Inbox, "");
    assert_eq!(by_rid(&v, "MID3").article_no, Some(3));
    assert_eq!(by_rid(&v, "MID7").article_no, Some(7));
}

#[test]
fn board_detects_renumbering() {
    // Abgelaufene Beiträge: von 1..=50 (gespeichert 21..=50, `last` 50)
    // bleiben 41..=50, die Box nummeriert sie 1..=10.
    let s = Store::open_memory().unwrap();
    subscribe(&s, GROUP, 0);
    let (rep, _) = run(board_sim(1..=50), &s);
    assert_eq!(rep.new_board, 30);
    s.mail_of("OE2WAO").gap_add(GROUP, 5, 10).unwrap();
    let sim = board_sim(1..=50).expire("VEREINE/OEVSV", 40).reorg();
    let (rep, st) = run(sim, &s);
    assert_eq!(rep.errors, Vec::<String>::new());
    assert!(has_cmd(&st, "D VEREINE/OEVSV 1-"), "{:?}", commands(&st));
    assert_eq!(rep.new_board, 0);
    assert!(s.mail_of("OE2WAO").gaps(GROUP).unwrap().is_empty());
    assert_eq!(s.mail_of("OE2WAO").groups().unwrap()[0].last_article, 10);
    let v = all(&s, MailFolder::Board, GROUP);
    assert_eq!(v.len(), 30);
    let b41 = v.iter().find(|m| m.subject == "Beitrag 41").unwrap();
    assert_eq!(b41.article_no, Some(1));
    assert_eq!(b41.remote_id, format!("{GROUP}#1"));
    let b30 = v.iter().find(|m| m.subject == "Beitrag 30").unwrap();
    assert_eq!(b30.article_no, None);
    assert_ne!(b30.remote_id, format!("{GROUP}#30"));
}

#[test]
fn board_detects_other_title_under_last() {
    // Ältere abgelaufen, viele neue: höchste Nummer über `last`, unter 50
    // steht aber ein anderer Titel. Neue Titel unter den Nummern alter
    // Ersatzkennungen gehen nicht verloren.
    let s = Store::open_memory().unwrap();
    subscribe(&s, GROUP, 0);
    run(board_sim(1..=50), &s);
    let sim = board_sim(1..=80).expire("VEREINE/OEVSV", 10).reorg();
    let (rep, st) = run(sim, &s);
    assert_eq!(rep.errors, Vec::<String>::new());
    assert!(has_cmd(&st, "D VEREINE/OEVSV 50"));
    assert!(has_cmd(&st, "D VEREINE/OEVSV 41-"), "{:?}", commands(&st));
    assert!(s.mail_of("OE2WAO").gaps(GROUP).unwrap().is_empty());
    assert_eq!(rep.new_board, 30);
    let v = all(&s, MailFolder::Board, GROUP);
    let b80 = v.iter().find(|m| m.subject == "Beitrag 80").unwrap();
    assert_eq!(b80.article_no, Some(70));
    let b51 = v.iter().find(|m| m.subject == "Beitrag 51").unwrap();
    assert_eq!(b51.article_no, Some(41));
    assert_eq!(b51.remote_id, format!("{GROUP}#41"));
}

// ------------------------------------------------------------ gefälschte Trennlinie

/// Text mit Trennlinie und gültiger Kopfzeile darunter (eine „Mail in der Mail“).
fn forged_body(head: &str, id: &str) -> String {
    format!(
        "Oben\n{}\n{head}\nMID : {id}\nSubj: Gefaelscht\n\nBoese\nUnten",
        "-".repeat(79)
    )
}

#[test]
fn forged_separator_in_body_creates_no_extra_mail() {
    let body = forged_body(
        "OE1EVL > OE2WAO   04.12.26 10:00z 1 Lines 10 Bytes #999 (0) @ OE0BOX",
        "FAKE1",
    );
    let sim = sim()
        .personal(4, ')', "OE5ZYX", "03.12.26", "09:00", "Vier", &body, "MID4")
        .personal(
            5, ')', "OE1ABC", "04.12.26", "10:00", "Fuenf", "fuenf", "MID5",
        );
    let s = Store::open_memory().unwrap();
    let (rep, st) = run(sim, &s);
    assert!(has_cmd(&st, "R OE2WAO 4-5"));
    assert!(has_cmd(&st, "R OE2WAO 4"), "{:?}", commands(&st));
    assert!(has_cmd(&st, "R OE2WAO 5"));
    assert_eq!(rep.errors.len(), 1, "{:?}", rep.errors);
    assert!(rep.errors[0].contains("nicht angeforderte Mail"));
    let v = all(&s, MailFolder::Inbox, "");
    assert_eq!(v.len(), 2, "{v:#?}");
    assert!(v.iter().all(|m| m.remote_id != "FAKE1"));
    let vier = by_rid(&v, "MID4");
    assert_eq!(vier.body.as_deref(), Some(body.as_str()));
    assert_eq!(vier.article_no, Some(4));
    assert_eq!(by_rid(&v, "MID5").body.as_deref(), Some("fuenf"));
}

#[test]
fn forged_copy_of_listed_head_is_not_stored_over_real_mail() {
    // Die gefälschte Kopfzeile ahmt Mail 5 nach: keine Zuordnung nach
    // Reihenfolge, beide werden einzeln gelesen.
    let body = forged_body(
        "OE1ABC > OE2WAO   04.12.26 10:00z 1 Lines 5 Bytes #999 (0) @ OE0BOX",
        "FAKE5",
    );
    let sim = sim()
        .personal(4, ')', "OE5ZYX", "03.12.26", "09:00", "Vier", &body, "MID4")
        .personal(
            5,
            ')',
            "OE1ABC",
            "04.12.26",
            "10:00",
            "Gefaelscht",
            "echt",
            "MID5",
        );
    let s = Store::open_memory().unwrap();
    let (_, st) = run(sim, &s);
    assert!(has_cmd(&st, "R OE2WAO 5"), "{:?}", commands(&st));
    let v = all(&s, MailFolder::Inbox, "");
    assert_eq!(v.len(), 2, "{v:#?}");
    assert_eq!(by_rid(&v, "MID5").body.as_deref(), Some("echt"));
    assert_eq!(by_rid(&v, "MID4").body.as_deref(), Some(body.as_str()));
}

#[test]
fn forged_separator_in_board_body_stays_text() {
    let s = Store::open_memory().unwrap();
    subscribe(&s, GROUP, 74);
    let id = board_title(&s, 74, "Beitrag 74");
    s.mail_set_fetch_pending(id, true).unwrap();
    let body = forged_body(
        "OE1EVL > OEVSV    01.12.26 00:00z 1 Lines 5 Bytes #999 (0) @ OE",
        "FAKEB",
    );
    let sim = sim().board(
        "VEREINE/OEVSV",
        74,
        "OE5ZYW",
        "01.12.26",
        "Beitrag 74",
        &body,
        "B074OE0BOX",
    );
    let (rep, _) = run(sim, &s);
    assert_eq!(rep.errors, Vec::<String>::new());
    let m = s.mail_get(id).unwrap().unwrap();
    assert_eq!(m.body.as_deref(), Some(body.as_str()));
    assert_eq!(m.remote_id, "B074OE0BOX");
    assert_eq!(all(&s, MailFolder::Board, GROUP).len(), 1);
}
