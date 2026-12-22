//! Abgleich gegen die nachgebaute Box (nur 127.0.0.1) und `Store::open_memory()`.

use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::time::{Duration, Instant};

use super::conn::Timeouts;
use super::parse::parse_date;
use super::sync::*;
use super::testbox::TestBox;
use super::{Endpoint, MailError};
use crate::settings::{MailCharset, Settings};
use crate::store::mail::MailFolder;
use crate::store::Store;

const DAY: i64 = 86_400_000;
const GROUP: &str = "ampr.bbs.vereine.oevsv";

fn now() -> i64 {
    parse_date("Tue, 24 Nov 2026 12:00:00").unwrap()
}

/// Datum im Format der Box, `days` Tage vor `now()`.
fn date(days: i64) -> String {
    chrono::DateTime::from_timestamp_millis(now() - days * DAY)
        .unwrap()
        .format("%a, %d %b %Y %H:%M:%S")
        .to_string()
}

fn mail(bid: &str, days: Option<i64>, subject: &str) -> String {
    let d = days
        .map(|d| format!("Date: {}\n", date(d)))
        .unwrap_or_default();
    format!(
        "From: <oe1abc@oe1xab>\nTo: <oe2wao@oe2xzr>\n{d}Message-ID: <{bid}@OE1XAB>\n\
         Subject: {subject}\n\nText von {bid}\n.Punkt am Anfang\n"
    )
}

fn bx() -> TestBox {
    TestBox::start("OE2WAO", "geheim")
}

fn acc(b: &TestBox) -> MailAccount {
    MailAccount {
        pop3: b.pop3.clone(),
        smtp: b.smtp.clone(),
        nntp: b.nntp.clone(),
        user: "OE2WAO".into(),
        home_bbs: "OE2XZR".into(),
        charset: MailCharset::Latin1,
        call: "OE2WAO".into(),
    }
}

fn inbox(s: &Store) -> Vec<crate::store::mail::MailMessage> {
    s.mail_of("OE2WAO")
        .list(MailFolder::Inbox, "", "", 1000)
        .unwrap()
}

fn id_of(s: &Store, rid: &str) -> i64 {
    inbox(s).iter().find(|m| m.remote_id == rid).unwrap().id
}

fn sync(b: &TestBox, s: &Store) -> SyncReport {
    run_sync(&acc(b), "geheim", s, now())
}

// ------------------------------------------------------------ Konto, Adressen

#[test]
fn konto_aus_einstellungen() {
    let mut st = Settings::default();
    st.set_single_call("oe2wao-1", 1);
    assert!(MailAccount::from_settings(&st, "OE2WAO").is_none());
    st.calls[0].mail.host = "prbox.oe2xzr.hamnet.radio".into();
    st.calls[0].mail.tcp_enabled = true;
    let a = MailAccount::from_settings(&st, "OE2WAO").unwrap();
    assert_eq!(a.user, "OE2WAO");
    assert_eq!(a.home_bbs, "OE2XZR");
    assert_eq!(a.pop3, Endpoint::new("prbox.oe2xzr.hamnet.radio", 8110));
    assert_eq!(a.smtp.port, 8025);
    assert_eq!(a.nntp.port, 8119);
    assert_eq!(a.charset, MailCharset::Latin1);
    // Host als IP-Adresse: keine Heimat-Box erfinden.
    st.calls[0].mail.host = "44.143.1.2".into();
    let a = MailAccount::from_settings(&st, "OE2WAO").unwrap();
    assert_eq!(a.home_bbs, "");
    let e = smtp_address("OE1ABC", &a.home_bbs).unwrap_err();
    assert!(e.contains("Heimat-Box unbekannt"), "{e}");
}

#[test]
fn sync_uses_call_user_and_login() {
    use crate::own_calls::CallSettings;
    let mut st = Settings::default();
    st.set_single_call("OE2WAO", 1);
    st.calls[0].mail.host = "wao.box".into();
    st.calls[0].mail.tcp_enabled = true;
    let mut xkl = CallSettings {
        call: "OE2XKL".into(),
        ..Default::default()
    };
    xkl.mail.host = "xkl.box".into();
    xkl.mail.tcp_enabled = true;
    xkl.mail.home_bbs = "OE2XZR".into();
    st.calls.push(xkl);
    // Konto des genannten Rufzeichens, nie das des Standard-Rufzeichens.
    let a = MailAccount::from_settings(&st, "oe2xkl-3").unwrap();
    assert_eq!(a.user, "OE2XKL");
    assert_eq!(a.call, "OE2XKL");
    assert_eq!(a.pop3.host, "xkl.box");
    let w = MailAccount::from_settings(&st, "OE2WAO").unwrap();
    assert_eq!(
        (w.user.as_str(), w.pop3.host.as_str()),
        ("OE2WAO", "wao.box")
    );
    // Unbekanntes Rufzeichen: kein Konto (kein Ausweichen).
    assert!(MailAccount::from_settings(&st, "OE9XXX").is_none());
    // Ohne TCP bei OE2XKL: kein Konto, auch wenn OE2WAO TCP hat.
    st.calls[1].mail.tcp_enabled = false;
    assert!(MailAccount::from_settings(&st, "OE2XKL").is_none());
}

/// Holen über die Kennung nur mit dem Konto des Rufzeichens der Mail.
#[test]
fn fetch_article_refuses_foreign_account() {
    let b = bx();
    let s = Store::open_memory().unwrap();
    let id = s
        .mail_of("OE2XKL")
        .insert(&crate::store::mail::NewMail {
            folder: MailFolder::Board,
            board: GROUP.into(),
            remote_id: "B1".into(),
            article_no: Some(1),
            radio_no: None,
            from_addr: "oe1abc@oe1xab".into(),
            to_addr: "ALLE".into(),
            subject: "x".into(),
            date_ms: None,
            size: 1,
            lines: 1,
            body: None,
            raw_headers: String::new(),
            unread: true,
            raw: None,
        })
        .unwrap()
        .unwrap();
    let e = fetch_article(&acc(&b), &s, id).unwrap_err();
    assert_eq!(e, "Mail gehört zu Rufzeichen OE2XKL, nicht zu OE2WAO");
    let e = article_headers(&acc(&b), &s, id).unwrap_err();
    assert_eq!(e, "Mail gehört zu Rufzeichen OE2XKL, nicht zu OE2WAO");
}

#[test]
fn smtp_adressen() {
    assert_eq!(smtp_address("OE2WAO", "OE2XZR").unwrap(), "oe2wao@oe2xzr");
    assert_eq!(smtp_address(" oe1abc ", "OE2XZR").unwrap(), "oe1abc@oe2xzr");
    assert_eq!(smtp_address("OEVSV @ OE", "OE2XZR").unwrap(), "oevsv@oe");
    assert_eq!(smtp_address("OE1ABC@OE1XAB", "x").unwrap(), "oe1abc@oe1xab");
    assert_eq!(
        smtp_address("OE1ABC @ OE1XAB.#W.AUT.EU", "x").unwrap(),
        "oe1abc@oe1xab.#w.aut.eu"
    );
    for bad in [
        "",
        "  ",
        "OE 2WAO",
        "a@b@c",
        "@OE",
        "OE1ABC @ ",
        "<x>",
        "a,b",
        "ÖE1ABC",
    ] {
        let e = smtp_address(bad, "OE2XZR").unwrap_err();
        assert!(e.contains("Empfänger"), "{bad}: {e}");
    }
    // ohne Heimat-Box geht ein Empfänger ohne @ nicht
    assert!(smtp_address("OE1ABC", "").is_err());
    assert_eq!(
        smtp_address("OE1ABC @ OE1XAB", "").unwrap(),
        "oe1abc@oe1xab"
    );
}

#[test]
fn verbindung_pruefen() {
    let b = bx();
    b.add_mail("AAA1", &mail("AAA1", Some(1), "eins"));
    b.add_mail("AAA2", &mail("AAA2", Some(1), "zwei"));
    assert_eq!(check_login(&acc(&b), "geheim").unwrap(), 2);
    assert!(!b.mail_read("AAA1"));
    let e = check_login(&acc(&b), "falsch").unwrap_err();
    assert!(matches!(e, MailError::Auth(_)));
    assert!(!e.to_string().contains("falsch"));
}

// ------------------------------------------------------------ POP3

#[test]
fn erster_abgleich_holt_alle_ungelesen_mit_fortschritt() {
    let b = bx();
    b.add_mail("NEU1", &mail("NEU1", Some(2), "neu"));
    b.add_mail("ALT1", &mail("ALT1", Some(20), "alt"));
    b.add_mail("OHNE", &mail("OHNE", None, "ohne Datum"));
    let s = Store::open_memory().unwrap();
    let seen = std::cell::RefCell::new(Vec::new());
    let r = run_sync_progress(&acc(&b), "geheim", &s, now(), &|p| {
        // Jede gemeldete Mail ist schon gespeichert.
        let n = s
            .mail_of("OE2WAO")
            .list(MailFolder::Inbox, "", "", 100)
            .unwrap()
            .len() as u32;
        seen.borrow_mut().push((p, n));
    });
    assert!(r.errors.is_empty(), "{:?}", r.errors);
    assert_eq!(r.new_personal, 3);
    assert!(r.finished_ms > 0);
    let pop: Vec<(u32, u32, u32)> = seen
        .borrow()
        .iter()
        .filter(|(p, _)| p.phase == SyncPhase::Pop3)
        .map(|(p, n)| (p.done, p.total, *n))
        .collect();
    assert_eq!(pop, vec![(0, 3, 0), (1, 3, 1), (2, 3, 2), (3, 3, 3)]);
    // Ohne abonnierte Rubriken und leeren Postausgang: nur POP3.
    assert!(seen
        .borrow()
        .iter()
        .all(|(p, _)| p.phase == SyncPhase::Pop3));
    let list = inbox(&s);
    let get = |rid: &str| list.iter().find(|m| m.remote_id == rid).unwrap().clone();
    // lokal alle ungelesen, egal wie alt
    assert!(get("NEU1").unread);
    assert!(get("ALT1").unread);
    assert!(get("OHNE").unread);
    let m = s.mail_get(get("NEU1").id).unwrap().unwrap();
    assert_eq!(m.subject, "neu");
    assert_eq!(m.from_addr, "<oe1abc@oe1xab>");
    assert_eq!(m.body.as_deref(), Some("Text von NEU1\n.Punkt am Anfang\n"));
    // die Box hat alle als gelesen markiert, nichts gelöscht
    assert!(b.mail_read("ALT1"));
    assert_eq!(b.mails().len(), 3);
}

#[test]
fn zweiter_abgleich_holt_nur_neues() {
    let b = bx();
    b.add_mail("AAA1", &mail("AAA1", Some(30), "eins"));
    let s = Store::open_memory().unwrap();
    assert_eq!(sync(&b, &s).new_personal, 1);
    assert!(inbox(&s)[0].unread);
    s.mail_mark_read(inbox(&s)[0].id, true).unwrap();

    b.add_mail("AAA2", &mail("AAA2", Some(30), "zwei"));
    let r = sync(&b, &s);
    assert!(r.errors.is_empty(), "{:?}", r.errors);
    assert_eq!(r.new_personal, 1);
    // nach dem ersten Abgleich ist jede neue Mail ungelesen, egal wie alt
    assert!(s.mail_get(id_of(&s, "AAA2")).unwrap().unwrap().unread);
    assert_eq!(inbox(&s).len(), 2);
    assert_eq!(sync(&b, &s).new_personal, 0);
}

#[test]
fn lokal_geloescht_trifft_nach_umnummerierung_die_richtige() {
    let b = bx();
    for bid in ["AAA1", "BBB2", "CCC3"] {
        b.add_mail(bid, &mail(bid, Some(1), bid));
    }
    let s = Store::open_memory().unwrap();
    sync(&b, &s);
    s.mail_delete_local(id_of(&s, "CCC3")).unwrap();
    // In der Box wird inzwischen AAA1 gelöscht: CCC3 ist jetzt Nummer 2.
    b.remove_mail("AAA1");
    let r = sync(&b, &s);
    assert!(r.errors.is_empty(), "{:?}", r.errors);
    assert_eq!(r.deleted, 1);
    assert_eq!(b.mails(), vec!["BBB2".to_string()]);
    assert!(s.mail_of("OE2WAO").pending_deletes().unwrap().is_empty());
    // AAA1 bleibt lokal, ist aber als „in der Box nicht mehr vorhanden“ markiert
    let a = s.mail_get(id_of(&s, "AAA1")).unwrap().unwrap();
    assert!(a.gone);
    assert!(!s.mail_get(id_of(&s, "BBB2")).unwrap().unwrap().gone);
    // die gelöschte kommt nicht wieder
    assert_eq!(sync(&b, &s).new_personal, 0);
    assert_eq!(inbox(&s).len(), 2);
}

#[test]
fn fehlende_kennung_kein_dele_und_erledigt() {
    let b = bx();
    for bid in ["AAA1", "BBB2", "CCC3"] {
        b.add_mail(bid, &mail(bid, Some(1), bid));
    }
    let s = Store::open_memory().unwrap();
    sync(&b, &s);
    s.mail_delete_local(id_of(&s, "BBB2")).unwrap();
    b.remove_mail("BBB2");
    let r = sync(&b, &s);
    assert!(r.errors.is_empty(), "{:?}", r.errors);
    assert_eq!(r.deleted, 0);
    assert_eq!(b.mails(), vec!["AAA1".to_string(), "CCC3".to_string()]);
    assert!(s.mail_of("OE2WAO").pending_deletes().unwrap().is_empty());
}

#[test]
fn gesperrt_fehler_im_bericht_rubriken_laufen() {
    let b = bx();
    b.add_mail("AAA1", &mail("AAA1", Some(1), "eins"));
    b.add_article(
        GROUP,
        "ART1",
        "oe1abc@oe1xab",
        "Treffen",
        &date(1),
        "Text\n",
    );
    b.set_locked(true);
    let s = Store::open_memory().unwrap();
    s.mail_of("OE2WAO")
        .subscribe(GROUP, true, 30, now())
        .unwrap();
    s.mail_of("OE2WAO")
        .queue("OE1ABC", "Hallo", "Text")
        .unwrap();
    let r = sync(&b, &s);
    assert_eq!(r.new_personal, 0);
    assert_eq!(r.new_board, 1);
    assert_eq!(r.sent, 0);
    assert!(
        r.errors
            .iter()
            .any(|e| e.starts_with("POP3") && e.contains("gesperrt")),
        "{:?}",
        r.errors
    );
    assert!(
        r.errors.iter().any(|e| e.starts_with("SMTP")),
        "{:?}",
        r.errors
    );
    assert!(r.errors.iter().all(|e| !e.contains("geheim")));
    // Postausgang unverändert, nichts gesendet
    assert!(b.received().is_empty());
    let out = s.mail_of("OE2WAO").outbox().unwrap();
    assert_eq!(out.len(), 1);
    assert_eq!(out[0].error, None);
}

#[test]
fn falsches_passwort_steht_nicht_im_bericht() {
    let b = bx();
    let s = Store::open_memory().unwrap();
    let r = run_sync(&acc(&b), "falschesPW", &s, now());
    assert_eq!(r.errors.len(), 1, "{:?}", r.errors);
    assert!(r.errors[0].starts_with("POP3"));
    assert!(!r.errors[0].contains("falschesPW"));
}

// ------------------------------------------------------------ Postausgang

#[test]
fn postausgang_erfolg_fehler_keine_doppelsendung() {
    let b = bx();
    b.set_reject_rcpt(Some("oe9xxx@oe2xzr"));
    let s = Store::open_memory().unwrap();
    let ok = s
        .mail_of("OE2WAO")
        .queue("OE1ABC", "Grüße", "Hallo Österreich\n.Punkt\n")
        .unwrap();
    let rej = s
        .mail_of("OE2WAO")
        .queue("oe9xxx", "Abgelehnt", "x")
        .unwrap();
    let bad = s
        .mail_of("OE2WAO")
        .queue("OE 1ABC", "Ungültig", "x")
        .unwrap();
    let r = sync(&b, &s);
    assert_eq!(r.sent, 1);
    assert_eq!(r.errors.len(), 2, "{:?}", r.errors);
    assert!(r.errors.iter().all(|e| e.starts_with("SMTP")));

    let rec = b.received();
    assert_eq!(rec.len(), 1);
    assert_eq!(rec[0].0, "oe2wao@oe2xzr");
    assert_eq!(rec[0].1, "oe1abc@oe2xzr");
    assert!(rec[0].2.contains("Subject: Grüße"));
    assert!(rec[0].2.contains("Hallo Österreich\n.Punkt\n"));

    let sent = s.mail_get(ok).unwrap().unwrap();
    assert_eq!(sent.folder, MailFolder::Sent);
    let rej_m = s.mail_get(rej).unwrap().unwrap();
    assert_eq!(rej_m.folder, MailFolder::Outbox);
    assert!(rej_m.error.as_deref().unwrap().contains("550"));
    let bad_m = s.mail_get(bad).unwrap().unwrap();
    assert_eq!(bad_m.folder, MailFolder::Outbox);
    assert!(bad_m.error.as_deref().unwrap().contains("Empfänger"));

    // zweiter Durchgang: nichts doppelt gesendet, Fehler bleiben
    let r2 = sync(&b, &s);
    assert_eq!(r2.sent, 0);
    assert_eq!(b.received().len(), 1);
    assert_eq!(s.mail_of("OE2WAO").outbox().unwrap().len(), 2);

    // nach Korrektur des Empfängers geht sie raus
    assert!(s
        .mail_update_outbox(bad, "OE1ABC @ OE1XAB", "Ungültig", "x")
        .unwrap());
    let r3 = sync(&b, &s);
    assert_eq!(r3.sent, 1);
    assert_eq!(b.received()[1].1, "oe1abc@oe1xab");
}

/// Mail mit Anhang: MIME-Kopfzeilen im Kopf der gesendeten Mail, der Rumpf
/// zerlegt sich wieder in Text und Anhang; Gesendet zeigt beides.
#[test]
fn postausgang_mit_anhang_sendet_mime() {
    use crate::mail::mime::{self, OutFile};
    let b = bx();
    let s = Store::open_memory().unwrap();
    let data: Vec<u8> = (0..=255u8).collect();
    let files = [OutFile {
        name: "test.bin",
        data: &data,
    }];
    let (h, body) = mime::build_mixed("Grüße\n", "iso-8859-1", &files, "XYZ");
    let id = s
        .mail_of("OE2WAO")
        .queue_mime("OE1ABC", "Anhang", &body, &h)
        .unwrap();
    assert!(s.mail_of("OE2WAO").outbox().unwrap()[0].has_attachment);
    let r = sync(&b, &s);
    assert_eq!(r.sent, 1, "{:?}", r.errors);
    let raw = b.received_raw();
    let text = String::from_utf8_lossy(&raw[0]).into_owned();
    let (head, rest) = text.split_once("\n\n").unwrap();
    assert!(head.contains("MIME-Version: 1.0"), "{head}");
    assert!(head.contains("boundary=\"XYZ\""), "{head}");
    // Text im Zeichensatz der Box (Latin-1), Anhang unverändert.
    assert!(raw[0].windows(6).any(|w| w == b"Gr\xfc\xdfe\n"));
    assert_eq!(mime::attachment(head, rest, 0).unwrap().1, data);
    let v = s.mail_view(id).unwrap().unwrap();
    assert_eq!(v.folder, MailFolder::Sent);
    assert_eq!(v.body.as_deref(), Some("Grüße\n"));
    assert_eq!(v.attachments.len(), 1);
    // Nur über den Text änderbar wäre der Anhang weg: abgelehnt.
    let q = s
        .mail_of("OE2WAO")
        .queue_mime("OE1ABC", "x", &body, &h)
        .unwrap();
    assert_eq!(
        s.mail_update_outbox(q, "OE1ABC", "x", "y").unwrap_err(),
        crate::store::mail::MSG_MIME_TEXT_ONLY
    );
    assert!(s
        .mail_update_outbox_mime(q, "OE1ABC", "y", &body, &h)
        .unwrap());
}

#[test]
fn unbestaetigte_zustellung_wird_angehalten_nicht_wiederholt() {
    let b = bx();
    b.set_drop_after_data(true);
    let s = Store::open_memory().unwrap();
    let id = s
        .mail_of("OE2WAO")
        .queue("OE1ABC", "Unklar", "Text\n")
        .unwrap();
    let later = s
        .mail_of("OE2WAO")
        .queue("OE1ABD", "Danach", "Text\n")
        .unwrap();
    let r = sync(&b, &s);
    assert_eq!(r.sent, 0);
    assert!(
        r.errors.iter().any(|e| e.contains("Zustellung unklar")),
        "{:?}",
        r.errors
    );
    assert_eq!(b.received().len(), 1, "Box hat die erste Mail angenommen");
    let m = s.mail_get(id).unwrap().unwrap();
    assert_eq!(m.folder, MailFolder::Outbox);
    assert!(m.held);
    assert!(m.error.as_deref().unwrap().contains("Zustellung unklar"));

    // Nächster Durchgang: die angehaltene Mail geht nicht noch einmal raus,
    // die übrigen schon.
    b.set_drop_after_data(false);
    let r2 = sync(&b, &s);
    assert_eq!(r2.sent, 1, "{:?}", r2.errors);
    assert_eq!(b.received().len(), 2);
    assert_eq!(b.received()[1].1, "oe1abd@oe2xzr");
    assert_eq!(s.mail_get(later).unwrap().unwrap().folder, MailFolder::Sent);
    assert!(s.mail_get(id).unwrap().unwrap().held);

    // Ausdrücklich erneut senden hebt die Sperre auf.
    assert!(s.mail_release(id).unwrap());
    let r3 = sync(&b, &s);
    assert_eq!(r3.sent, 1, "{:?}", r3.errors);
    assert_eq!(b.received().len(), 3);
    assert_eq!(s.mail_get(id).unwrap().unwrap().folder, MailFolder::Sent);
}

// ------------------------------------------------------------ Rubriken

fn articles(b: &TestBox, ages: &[i64], prefix: &str) {
    for (i, d) in ages.iter().enumerate() {
        b.add_article(
            GROUP,
            &format!("{prefix}{i}"),
            "oe1abc@oe1xab",
            &format!("Betreff {prefix}{i}"),
            &date(*d),
            &format!("Text {prefix}{i}\n"),
        );
    }
}

fn boards(s: &Store) -> Vec<crate::store::mail::MailMessage> {
    s.mail_of("OE2WAO")
        .list(MailFolder::Board, GROUP, "", 10_000)
        .unwrap()
}

#[test]
fn rubriken_abo_folgeabgleich_artikel_aeltere() {
    let b = bx();
    articles(&b, &[60, 40, 10, 5, 1], "A");
    let s = Store::open_memory().unwrap();
    let groups = list_groups(&acc(&b), &s).unwrap();
    let g = groups.iter().find(|g| g.name == GROUP).unwrap();
    assert_eq!((g.subscribed, g.article_count), (false, 5));

    // nicht abonniert: nichts geholt
    assert_eq!(sync(&b, &s).new_board, 0);

    s.mail_of("OE2WAO")
        .subscribe(GROUP, true, 30, now())
        .unwrap();
    let r = sync(&b, &s);
    assert!(r.errors.is_empty(), "{:?}", r.errors);
    assert_eq!(r.new_board, 3);
    let list = boards(&s);
    assert!(list.iter().all(|m| m.unread && m.body.is_none()));
    let a4 = list.iter().find(|m| m.remote_id == "A4").unwrap();
    assert_eq!(a4.article_no, Some(5));
    assert_eq!(a4.subject, "Betreff A4");
    assert_eq!(a4.from_addr, "oe1abc@oe1xab");
    assert_eq!(s.mail_of("OE2WAO").groups().unwrap()[0].last_article, 5);

    // Folge-Abgleich holt nur Neues
    assert_eq!(sync(&b, &s).new_board, 0);
    articles(&b, &[0], "B");
    assert_eq!(sync(&b, &s).new_board, 1);
    assert_eq!(s.mail_of("OE2WAO").groups().unwrap()[0].last_article, 6);

    // Artikeltext nach Bedarf
    let m = fetch_article(&acc(&b), &s, a4.id).unwrap();
    assert_eq!(m.body.as_deref(), Some("Text A4\n"));
    // Kopf wird mit dem Text gespeichert
    let h = s.mail_raw_headers(a4.id).unwrap().unwrap();
    assert!(h.contains("Subject: Betreff A4"), "{h}");
    assert_eq!(article_headers(&acc(&b), &s, a4.id).unwrap(), h);
    assert_eq!(
        s.mail_get(a4.id).unwrap().unwrap().body.as_deref(),
        Some("Text A4\n")
    );
    // schon vorhanden: ohne Verbindung
    let dead = MailAccount {
        nntp: Endpoint::new("127.0.0.1", 1),
        ..acc(&b)
    };
    assert_eq!(
        fetch_article(&dead, &s, a4.id).unwrap().body.as_deref(),
        Some("Text A4\n")
    );
    assert!(fetch_article(&acc(&b), &s, 999_999).is_err());

    // Ältere laden: die zwei alten, gelesen
    assert_eq!(load_older(&acc(&b), &s, GROUP).unwrap(), 2);
    let list = boards(&s);
    assert_eq!(list.len(), 6);
    let a0 = list.iter().find(|m| m.remote_id == "A0").unwrap();
    assert!(!a0.unread);
    assert_eq!(load_older(&acc(&b), &s, GROUP).unwrap(), 0);
}

#[test]
fn rubrik_erstes_holen_in_200er_bloecken() {
    let b = bx();
    // 450 Artikel: die ersten 120 zu alt, der Rest frisch
    let ages: Vec<i64> = (0..450).map(|i| if i < 120 { 50 } else { 2 }).collect();
    articles(&b, &ages, "X");
    let s = Store::open_memory().unwrap();
    s.mail_of("OE2WAO")
        .subscribe(GROUP, true, 30, now())
        .unwrap();
    let r = sync(&b, &s);
    assert!(r.errors.is_empty(), "{:?}", r.errors);
    assert_eq!(r.new_board, 330);
    assert_eq!(s.mail_of("OE2WAO").groups().unwrap()[0].last_article, 450);
    assert_eq!(load_older(&acc(&b), &s, GROUP).unwrap(), 120);
}

#[test]
fn rubrik_umnummeriert_holt_neue_und_richtigen_text() {
    let b = bx();
    articles(&b, &[5, 4, 3, 2, 1], "A");
    let s = Store::open_memory().unwrap();
    s.mail_of("OE2WAO")
        .subscribe(GROUP, true, 30, now())
        .unwrap();
    assert_eq!(sync(&b, &s).new_board, 5);
    // In der Box laufen A0 und A1 ab, ein neuer Artikel kommt: höchste Nummer 4 < 5.
    b.remove_article(GROUP, "A0");
    b.remove_article(GROUP, "A1");
    articles(&b, &[0], "N");
    let r = sync(&b, &s);
    assert!(r.errors.is_empty(), "{:?}", r.errors);
    assert_eq!(r.new_board, 1);
    // A4 hat gespeichert Nummer 5, in der Box jetzt Nummer 3
    let a4 = boards(&s)
        .into_iter()
        .find(|m| m.remote_id == "A4")
        .unwrap();
    assert_eq!(a4.article_no, Some(5));
    let m = fetch_article(&acc(&b), &s, a4.id).unwrap();
    assert_eq!(m.body.as_deref(), Some("Text A4\n"));

    // Umnummerierung bei gleicher Höchstzahl: zwei ab, zwei neu
    b.remove_article(GROUP, "A2");
    b.remove_article(GROUP, "A3");
    articles(&b, &[0, 0], "M");
    let r = sync(&b, &s);
    assert_eq!(r.new_board, 2, "{:?}", r.errors);
}

// ------------------------------------------------------------ Störungen

/// Server, der nach `script` (Antwort je empfangener Zeile) die Verbindung
/// schließt oder schweigt.
fn fake(greeting: &'static str, script: Vec<&'static str>, then_silent: bool) -> Endpoint {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let ep = Endpoint::new("127.0.0.1", l.local_addr().unwrap().port());
    std::thread::spawn(move || {
        let Ok((s, _)) = l.accept() else { return };
        let mut w = s.try_clone().unwrap();
        let mut r = BufReader::new(s);
        let _ = w.write_all(greeting.as_bytes());
        for answer in script {
            let mut line = String::new();
            if r.read_line(&mut line).unwrap_or(0) == 0 {
                return;
            }
            let _ = w.write_all(answer.as_bytes());
        }
        if then_silent {
            std::thread::sleep(Duration::from_secs(5));
        }
    });
    ep
}

fn short() -> Timeouts {
    Timeouts {
        connect: Duration::from_millis(500),
        read: Duration::from_millis(300),
    }
}

#[test]
fn abbruch_mitten_im_retr_behaelt_gespeicherte() {
    let b = bx();
    b.add_article(
        GROUP,
        "ART1",
        "oe1abc@oe1xab",
        "Treffen",
        &date(1),
        "Text\n",
    );
    let pop3 = fake(
        "+OK fake POP3\r\n",
        vec![
            "+OK\r\n",
            "+OK\r\n",
            "+OK\r\n1 $AAA1\r\n2 $BBB2\r\n.\r\n",
            "+OK\r\nSubject: eins\r\n\r\nText\r\n.\r\n",
            "+OK\r\nSubject: zwei\r\n\r\nabgebroch",
        ],
        false,
    );
    let a = MailAccount { pop3, ..acc(&b) };
    let s = Store::open_memory().unwrap();
    s.mail_of("OE2WAO")
        .subscribe(GROUP, true, 30, now())
        .unwrap();
    let t0 = Instant::now();
    let r = run_sync_with(&a, "geheim", &s, now(), short());
    assert!(t0.elapsed() < Duration::from_secs(5));
    assert_eq!(r.new_personal, 1);
    assert_eq!(r.new_board, 1);
    assert!(
        r.errors.iter().any(|e| e.starts_with("POP3")),
        "{:?}",
        r.errors
    );
    assert_eq!(inbox(&s).len(), 1);
    assert_eq!(inbox(&s)[0].remote_id, "AAA1");
}

#[test]
fn schweigende_box_haengt_nicht() {
    let b = bx();
    let pop3 = fake("+OK fake\r\n", vec!["+OK\r\n", "+OK\r\n"], true);
    let a = MailAccount { pop3, ..acc(&b) };
    let s = Store::open_memory().unwrap();
    let t0 = Instant::now();
    let r = run_sync_with(&a, "geheim", &s, now(), short());
    assert!(t0.elapsed() < Duration::from_secs(4));
    assert!(
        r.errors
            .iter()
            .any(|e| e.starts_with("POP3") && e.contains("Zeitüberschreitung")),
        "{:?}",
        r.errors
    );
}

// ------------------------------------------------------------ Nachbesserungen

#[test]
fn umnummeriert_holt_auch_zu_alte_artikel_in_der_luecke() {
    let b = bx();
    articles(&b, &[5, 4, 3], "A");
    let s = Store::open_memory().unwrap();
    s.mail_of("OE2WAO")
        .subscribe(GROUP, true, 30, now())
        .unwrap();
    assert_eq!(sync(&b, &s).new_board, 3);
    // A0 läuft ab; danach ein spät eingespielter Artikel mit altem Datum und ein
    // neuer. Unter Nummer 3 (bisher A2) steht jetzt der alte Nachzügler.
    b.remove_article(GROUP, "A0");
    articles(&b, &[100], "L");
    articles(&b, &[0], "N");
    let r = sync(&b, &s);
    assert!(r.errors.is_empty(), "{:?}", r.errors);
    assert_eq!(r.new_board, 2);
    let list = boards(&s);
    let late = list.iter().find(|m| m.remote_id == "L0").unwrap();
    assert!(late.unread);
    assert_eq!(s.mail_of("OE2WAO").groups().unwrap()[0].last_article, 4);
}

#[test]
fn pop_vor_smtp_abgelehnt_bleibt_im_postausgang() {
    let b = bx();
    b.set_pop_window_expired(true);
    let s = Store::open_memory().unwrap();
    let id = s
        .mail_of("OE2WAO")
        .queue("OE1ABC", "Hallo", "Text\n")
        .unwrap();
    let r = sync(&b, &s);
    assert_eq!(r.sent, 0);
    assert!(
        r.errors
            .iter()
            .any(|e| e.starts_with("SMTP") && e.contains("POP before SMTP")),
        "{:?}",
        r.errors
    );
    let m = s.mail_get(id).unwrap().unwrap();
    assert_eq!(m.folder, MailFolder::Outbox);
    assert!(m
        .error
        .as_deref()
        .unwrap()
        .contains("has to POP before SMTP"));
    assert!(b.received().is_empty());
    // zweiter Durchgang: weiterhin nichts gesendet
    assert_eq!(sync(&b, &s).sent, 0);
    assert!(b.received().is_empty());
    // Fenster wieder offen: genau einmal gesendet, danach nichts doppelt
    b.set_pop_window_expired(false);
    assert_eq!(sync(&b, &s).sent, 1);
    assert_eq!(sync(&b, &s).sent, 0);
    assert_eq!(b.received().len(), 1);
    assert_eq!(s.mail_get(id).unwrap().unwrap().folder, MailFolder::Sent);
}

fn contains(hay: &[u8], needle: &[u8]) -> bool {
    hay.windows(needle.len()).any(|w| w == needle)
}

#[test]
fn senden_im_eingestellten_zeichensatz_rohbytes() {
    let b = bx();
    let s = Store::open_memory().unwrap();
    s.mail_of("OE2WAO")
        .queue("OE1ABC", "Grüße", "Österreich\n")
        .unwrap();
    assert_eq!(sync(&b, &s).sent, 1);
    let raw = &b.received_raw()[0];
    // Latin-1: Ö = 0xD6, ü = 0xFC; keine UTF-8-Folgen
    assert!(contains(raw, b"\xD6sterreich\n"));
    assert!(contains(raw, b"Subject: Gr\xFC\xDFe\n"));
    assert!(!contains(raw, "Ö".as_bytes()));

    let s2 = Store::open_memory().unwrap();
    s2.mail_of("OE2WAO")
        .queue("OE1ABC", "Grüße", "Österreich\n")
        .unwrap();
    let a = MailAccount {
        charset: MailCharset::Utf8,
        ..acc(&b)
    };
    assert_eq!(run_sync(&a, "geheim", &s2, now()).sent, 1);
    let raw = &b.received_raw()[1];
    assert!(contains(raw, "Österreich\n".as_bytes()));
    assert!(contains(raw, "Subject: Grüße\n".as_bytes()));
    assert!(!contains(raw, b"\xD6sterreich"));
}

#[test]
fn artikel_ohne_message_id_gilt_als_abweichung() {
    let nntp = fake(
        "200 fake NNTP\r\n",
        vec![
            "211 1 1 1 ampr.bbs.test\r\n",
            "220 1 article\r\nFrom: x\r\nSubject: anders\r\n\r\nFalscher Text\r\n.\r\n",
            "224 data\r\n1\tanders\tx\tTue, 24 Nov 2026 10:00:00\t<OTHER@BOX>\t\t10\t1\r\n.\r\n",
            "205 bye\r\n",
        ],
        false,
    );
    let b = bx();
    let a = MailAccount { nntp, ..acc(&b) };
    let s = Store::open_memory().unwrap();
    let id = s
        .mail_of("OE2WAO")
        .insert(&crate::store::mail::NewMail {
            folder: MailFolder::Board,
            board: "ampr.bbs.test".into(),
            remote_id: "X1".into(),
            article_no: Some(1),
            radio_no: None,
            from_addr: "x".into(),
            to_addr: String::new(),
            subject: "richtig".into(),
            date_ms: None,
            size: 10,
            lines: 1,
            body: None,
            raw_headers: String::new(),
            unread: true,
            raw: None,
        })
        .unwrap()
        .unwrap();
    let e = fetch_article(&a, &s, id).unwrap_err();
    assert!(
        e.starts_with("NNTP") && e.contains("nicht mehr vorhanden"),
        "{e}"
    );
    assert_eq!(s.mail_get(id).unwrap().unwrap().body, None);
}

#[test]
fn kopf_eines_frueher_geholten_artikels_wird_nachgeholt() {
    let b = bx();
    articles(&b, &[1], "K");
    let s = Store::open_memory().unwrap();
    list_groups(&acc(&b), &s).unwrap();
    s.mail_of("OE2WAO")
        .subscribe(GROUP, true, 30, now())
        .unwrap();
    sync(&b, &s);
    let id = boards(&s)[0].id;
    // Stand vor dieser Version: Text ohne Kopf gespeichert
    s.mail_set_body(id, "Text K0\n").unwrap();
    assert_eq!(s.mail_raw_headers(id).unwrap().as_deref(), Some(""));
    let h = article_headers(&acc(&b), &s, id).unwrap();
    assert!(h.contains("Subject: Betreff K0"), "{h}");
    assert_eq!(s.mail_raw_headers(id).unwrap(), Some(h));
    // Mail ohne Kopf außerhalb der Rubriken: leer, ohne Verbindung
    let dead = MailAccount {
        nntp: Endpoint::new("127.0.0.1", 1),
        ..acc(&b)
    };
    let q = s.mail_of("OE2WAO").queue("OE1ABC", "x", "y").unwrap();
    assert_eq!(article_headers(&dead, &s, q).unwrap(), "");
    assert!(article_headers(&dead, &s, 99_999).is_err());
}

#[test]
fn rubrik_beitrag_geht_als_rubrik_at_verteiler() {
    let b = bx();
    let s = Store::open_memory().unwrap();
    s.mail_of("OE2WAO")
        .queue("OEVSV @ OE", "Treffen", "Hallo zusammen\n")
        .unwrap();
    let r = sync(&b, &s);
    assert!(r.errors.is_empty(), "{:?}", r.errors);
    assert_eq!(r.sent, 1);
    let got = b.received();
    assert_eq!(got.len(), 1);
    assert_eq!(got[0].1, "oevsv@oe");
    assert_eq!(
        s.mail_of("OE2WAO").last_dist("OEVSV").unwrap().as_deref(),
        Some("OE")
    );
}

// ------------------------------------------------------------ 7plus-Rohbytes

const HALLO_7PL: &[u8] = include_bytes!("../../tests/fixtures/7plus/hallo.7pl");

/// Mail mit 7plus-Text: Kopf ASCII, Text = Fixture-Bytes roh (kein UTF-8).
fn mail_7plus(bid: &str) -> Vec<u8> {
    let mut v = format!(
        "From: <oe1abc@oe1xab>\nTo: <oe2wao@oe2xzr>\nMessage-ID: <{bid}@OE1XAB>\n\
         Subject: HALLO.TXT 01/01 7+\n\n"
    )
    .into_bytes();
    v.extend_from_slice(HALLO_7PL);
    v
}

#[test]
fn pop3_7plus_mail_behaelt_rohbytes() {
    assert!(
        HALLO_7PL.iter().any(|&c| c >= 0x80),
        "Fixture mit Bytes ab 0x80"
    );
    for charset in [MailCharset::Latin1, MailCharset::Utf8] {
        let b = bx();
        b.add_mail_bytes("S1", mail_7plus("S1"));
        b.add_mail("T1", &mail("T1", Some(0), "Normal"));
        let s = Store::open_memory().unwrap();
        let a = MailAccount { charset, ..acc(&b) };
        let r = run_sync(&a, "geheim", &s, now());
        assert!(r.errors.is_empty(), "{:?}", r.errors);
        assert_eq!(r.new_personal, 2);

        let id = id_of(&s, "S1");
        let m = s.mail_get(id).unwrap().unwrap();
        assert!(m.has_raw, "{charset:?}");
        // Rohbytes unverändert, auch bei Zeichensatz Utf8
        assert_eq!(s.mail_raw(id).unwrap().as_deref(), Some(HALLO_7PL));
        // Kopf und Text wie bisher
        assert_eq!(m.subject, "HALLO.TXT 01/01 7+");
        let h = s.mail_raw_headers(id).unwrap().unwrap();
        assert!(h.contains("Subject: HALLO.TXT 01/01 7+"), "{h}");
        assert!(!h.contains("go_7+"), "{h}");
        assert!(m.body.unwrap().starts_with(" go_7+. "));

        // Mail ohne 7plus: keine Rohbytes
        let t = id_of(&s, "T1");
        assert!(!s.mail_get(t).unwrap().unwrap().has_raw);
        assert_eq!(s.mail_raw(t).unwrap(), None);
    }
}

/// 7plus-Teil (ref7plus), dessen erste Datenzeile mit `.` beginnt.
const PUNKT_7PL: &[u8] = include_bytes!("../../tests/fixtures/7plus/punkt.7pl");

#[test]
fn pop3_7plus_line_with_leading_dot_is_unstuffed() {
    let data_line = PUNKT_7PL.split(|&c| c == b'\n').nth(2).unwrap();
    assert_eq!(
        data_line.first(),
        Some(&b'.'),
        "Fixture: Datenzeile mit Punkt"
    );
    let mut raw = b"From: <oe1abc@oe1xab>\nTo: <oe2wao@oe2xzr>\nMessage-ID: <D1@OE1XAB>\n\
         Subject: PUNKT.TXT 01/01 7+\n\n"
        .to_vec();
    raw.extend_from_slice(PUNKT_7PL);
    let b = bx();
    // Die Testbox verdoppelt den führenden Punkt auf der Leitung (RFC 1939).
    b.add_mail_bytes("D1", raw);
    let s = Store::open_memory().unwrap();
    let a = MailAccount {
        charset: MailCharset::Utf8,
        ..acc(&b)
    };
    let r = run_sync(&a, "geheim", &s, now());
    assert!(r.errors.is_empty(), "{:?}", r.errors);
    let id = id_of(&s, "D1");
    // Rohbytes byte-genau, Punkt wieder einfach.
    assert_eq!(s.mail_raw(id).unwrap().as_deref(), Some(PUNKT_7PL));
    let (parts, from_raw) = super::sevenplus::mail_parts(&s, MailCharset::Utf8, id).unwrap();
    assert!(from_raw);
    assert_eq!(parts.len(), 1);
    let d = crate::transfer::sevenplus::decode_part(&parts[0]).unwrap();
    assert_eq!(d.bad_lines, 0, "CRC aller Zeilen gültig");
    assert!(d.complete_stop);
    assert_eq!(d.lines.len(), 1);
    let size = d.header.size as usize;
    assert_eq!(&d.lines[0].1[..size], b"Puhh! Punkt am Zeilenanfang.\n");
}

#[test]
fn nntp_7plus_artikel_speichert_rohbytes() {
    let b = bx();
    let latin1: String = HALLO_7PL.iter().map(|&c| char::from(c)).collect();
    b.add_article(
        GROUP,
        "P0",
        "oe1abc@oe1xab",
        "HALLO.TXT 01/01 7+",
        &date(1),
        &latin1,
    );
    articles(&b, &[1], "Q");
    let s = Store::open_memory().unwrap();
    list_groups(&acc(&b), &s).unwrap();
    s.mail_of("OE2WAO")
        .subscribe(GROUP, true, 30, now())
        .unwrap();
    sync(&b, &s);
    let list = boards(&s);
    let p = list.iter().find(|m| m.remote_id == "P0").unwrap();
    let q = list.iter().find(|m| m.remote_id == "Q0").unwrap();
    assert!(!p.has_raw, "erst mit dem Text");
    let a = MailAccount {
        charset: MailCharset::Utf8,
        ..acc(&b)
    };
    let m = fetch_article(&a, &s, p.id).unwrap();
    assert!(m.has_raw);
    let raw = s.mail_raw(p.id).unwrap().unwrap();
    assert!(raw.starts_with(HALLO_7PL), "Rohbytes unverändert");
    let (parts, from_raw) = super::sevenplus::mail_parts(&s, MailCharset::Utf8, p.id).unwrap();
    assert!(from_raw);
    assert_eq!(parts, vec![HALLO_7PL.strip_suffix(b"\n").unwrap().to_vec()]);
    // normaler Artikel: keine Rohbytes
    let m = fetch_article(&a, &s, q.id).unwrap();
    assert!(!m.has_raw);
    assert_eq!(s.mail_raw(q.id).unwrap(), None);
}

// ------------------------------------------------------- 7plus senden (SMTP)

/// Rohtext einer ausgehenden 7plus-Mail: Fixture-Zeilen und eine Zeile mit
/// führendem Punkt und allen Bytes 0x80..=0xFC.
fn raw_outgoing() -> Vec<u8> {
    let mut v = HALLO_7PL.to_vec();
    v.push(b'.');
    v.extend(0x80..=0xFCu8);
    v.push(b'\n');
    v
}

#[test]
fn smtp_sends_raw_bytes_0x80_to_0xfc_unchanged() {
    let raw = raw_outgoing();
    assert!(
        HALLO_7PL.iter().any(|&c| c >= 0x80),
        "Fixture mit Bytes ab 0x80"
    );
    for charset in [MailCharset::Utf8, MailCharset::Latin1] {
        let b = bx();
        let s = Store::open_memory().unwrap();
        let id = s
            .mail_of("OE2WAO")
            .queue_raw("OE1ABC", "HALLO.TXT 01/01 7+", "Vorschau ä", &raw)
            .unwrap();
        let a = MailAccount { charset, ..acc(&b) };
        let r = run_sync(&a, "geheim", &s, now());
        assert!(r.errors.is_empty(), "{charset:?}: {:?}", r.errors);
        assert_eq!(r.sent, 1);
        assert_eq!(s.mail_get(id).unwrap().unwrap().folder, MailFolder::Sent);

        // Von der Testbox zurückgenommen: Text ab der Leerzeile == Rohbytes
        let got = &b.received_raw()[0];
        let body_at = got.windows(2).position(|w| w == b"\n\n").unwrap() + 2;
        assert_eq!(&got[body_at..], &raw[..], "{charset:?}");
        assert!(contains(got, b"Subject: HALLO.TXT 01/01 7+\n"));
        assert!(!contains(got, "Vorschau".as_bytes()), "nie die Vorschau");

        // Auf der Leitung: jede Fixture-Zeile mit CRLF, Punkt verdoppelt
        let wire = &b.received_wire()[0];
        for line in HALLO_7PL.split(|&c| c == b'\n').filter(|l| !l.is_empty()) {
            let want = [line, b"\r\n"].concat();
            assert!(contains(wire, &want), "{charset:?} Zeile {line:?}");
        }
        let dot = [
            &b"\r\n.."[..],
            &(0x80..=0xFCu8).collect::<Vec<_>>(),
            b"\r\n",
        ]
        .concat();
        assert!(contains(wire, &dot), "{charset:?}: Punkt gestuffed");
        assert!(wire.ends_with(b"\r\n.\r\n"));
        assert!(
            !wire.windows(2).any(|w| w[1] == b'\n' && w[0] != b'\r'),
            "nur CRLF"
        );
        // Text auf der Leitung genau: Rohzeilen + CRLF, Punkt verdoppelt
        let mut want = HALLO_7PL
            .split(|&c| c == b'\n')
            .filter(|l| !l.is_empty())
            .flat_map(|l| [l, b"\r\n"].concat())
            .collect::<Vec<u8>>();
        want.extend_from_slice(&dot[2..]);
        want.extend_from_slice(b".\r\n");
        let at = wire.windows(4).position(|w| w == b"\r\n\r\n").unwrap() + 4;
        assert_eq!(&wire[at..], &want[..], "{charset:?}");
    }
}

#[test]
fn smtp_text_mail_unchanged() {
    let b = bx();
    let s = Store::open_memory().unwrap();
    s.mail_of("OE2WAO")
        .queue("OE1ABC", "Grüße", "Österreich\n.Punkt\n")
        .unwrap();
    assert_eq!(sync(&b, &s).sent, 1);
    let got = &b.received_raw()[0];
    assert!(contains(got, b"\n\n\xD6sterreich\n.Punkt\n"));
    assert!(contains(got, b"Subject: Gr\xFC\xDFe\n"));
    let wire = &b.received_wire()[0];
    assert!(contains(wire, b"\r\n\xD6sterreich\r\n..Punkt\r\n.\r\n"));
    let (_, to, text) = &b.received()[0];
    assert_eq!(to, "oe1abc@oe2xzr");
    assert!(text.ends_with("\n\nÖsterreich\n.Punkt\n"), "{text}");
}

#[test]
fn smtp_encrypted_mail_sends_envelope_and_outer_subject() {
    // Verschlüsselte Mail (9.11): gesendet werden der Umschlag unverändert
    // und der neutrale Betreff; Betreff und Text im Klartext nie.
    let b = bx();
    let s = Store::open_memory().unwrap();
    let env = b"Kopf\n\n-----BEGIN HAMTERM-----\nAEAQ\n-----END HAMTERM-----\n";
    let id = s
        .mail_of("OE2WAO")
        .queue_encrypted("OE1ABC", "Geheime Lage", "Geheimer Text", env)
        .unwrap();
    assert_eq!(sync(&b, &s).sent, 1);
    let got = &b.received_raw()[0];
    let body_at = got.windows(2).position(|w| w == b"\n\n").unwrap() + 2;
    assert_eq!(&got[body_at..], &env[..]);
    // „Secure Message“ mit Mail-ID aus dem Umschlag (hier: AEAQ).
    let subject = format!(
        "Subject: {}\n",
        super::crypt::outer_subject(std::str::from_utf8(env).unwrap())
    );
    assert!(subject.starts_with("Subject: Secure Message ") && subject.len() > 30);
    assert!(contains(got, subject.as_bytes()));
    assert!(!contains(got, b"Geheim"), "nie der Klartext");
    let m = s.mail_get(id).unwrap().unwrap();
    assert_eq!(m.folder, MailFolder::Sent);
    assert_eq!(m.subject, "Geheime Lage", "lokal bleibt der echte Betreff");
}

#[test]
fn smtp_encrypted_mail_without_envelope_never_sends_body() {
    // Verschlüsselt markiert, aber der Umschlag (Rohfassung) fehlt: Fehler
    // statt Senden, nie der eigene Klartext auf die Leitung.
    let b = bx();
    let s = Store::open_memory().unwrap();
    let env = b"Kopf\n\n-----BEGIN HAMTERM-----\nAEAQ\n-----END HAMTERM-----\n";
    let id = s
        .mail_of("OE2WAO")
        .queue_encrypted("OE1ABC", "Geheime Lage", "Geheimer Text", env)
        .unwrap();
    s.conn
        .execute(
            "UPDATE mail_messages SET raw_body = NULL WHERE id = ?1",
            [id],
        )
        .unwrap();
    let m = s.mail_get(id).unwrap().unwrap();
    assert!(m.encrypted && !m.has_raw);
    let rep = sync(&b, &s);
    assert_eq!(rep.sent, 0);
    assert!(b.received_raw().is_empty(), "nichts gesendet");
    assert!(
        rep.errors
            .iter()
            .any(|e| e.contains("Umschlag der verschlüsselten Mail fehlt")),
        "{:?}",
        rep.errors
    );
    let m = s.mail_get(id).unwrap().unwrap();
    assert_eq!(m.folder, MailFolder::Outbox);
    assert_eq!(
        m.error.as_deref(),
        Some("Umschlag der verschlüsselten Mail fehlt")
    );
}

// ------------------------------------------------------------ TCP-Weg (Phase 7a)

fn board_row(rid: &str, n: i64) -> crate::store::mail::NewMail {
    crate::store::mail::NewMail {
        folder: MailFolder::Board,
        board: GROUP.into(),
        remote_id: rid.into(),
        article_no: Some(n),
        radio_no: None,
        from_addr: "oe1abc@oe1xab".into(),
        to_addr: String::new(),
        subject: format!("Betreff {rid}"),
        date_ms: Some(now() - DAY),
        size: 10,
        lines: 1,
        body: None,
        raw_headers: String::new(),
        unread: false,
        raw: None,
    }
}

#[test]
fn unreachable_host_sets_flag() {
    // Port ohne Server: Verbindungsaufbau scheitert sofort.
    let port = {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        l.local_addr().unwrap().port()
    };
    let b = bx();
    let a = MailAccount {
        pop3: Endpoint::new("127.0.0.1", port),
        ..acc(&b)
    };
    let s = Store::open_memory().unwrap();
    let r = run_sync_with(&a, "geheim", &s, now(), short());
    assert!(r.tcp_unreachable, "{:?}", r.errors);
    assert_eq!(r.route, SyncRoute::Tcp);
    assert!(
        r.errors.iter().any(|e| e.starts_with("POP3")),
        "{:?}",
        r.errors
    );
}

#[test]
fn wrong_password_is_not_unreachable() {
    let b = bx();
    let s = Store::open_memory().unwrap();
    let r = run_sync(&acc(&b), "falschesPW", &s, now());
    assert!(!r.tcp_unreachable);
    assert_eq!(r.route, SyncRoute::Tcp);
    assert!(r.errors[0].starts_with("POP3"), "{:?}", r.errors);
    // Erfolgreicher Durchgang: ebenfalls erreichbar, Dauer gemessen
    let r = sync(&b, &s);
    assert!(!r.tcp_unreachable && r.errors.is_empty(), "{:?}", r.errors);
    assert!(r.duration_ms >= 0);
    assert!(r.finished_ms > 0);
}

#[test]
fn nntp_closes_gaps() {
    let b = bx();
    let ages: Vec<i64> = vec![1; 100];
    articles(&b, &ages, "G");
    let s = Store::open_memory().unwrap();
    s.mail_of("OE2WAO")
        .subscribe(GROUP, true, 30, now())
        .unwrap();
    // Über Funk bekannt: 1..10 mit BID (Text gelesen), 65..100 nur als Titel
    // (Ersatzkennung); Lücke 11..70 (65..70 liegen als Titel darin).
    for n in 1..=10 {
        s.mail_of("OE2WAO")
            .insert(&board_row(&format!("G{}", n - 1), n))
            .unwrap()
            .unwrap();
    }
    for n in 65..=100 {
        radio_title(&s, n, &format!("Betreff G{}", n - 1));
    }
    s.mail_of("OE2WAO").group_set_last(GROUP, 100).unwrap();
    s.mail_of("OE2WAO").gap_add(GROUP, 11, 70).unwrap();
    let r = sync(&b, &s);
    assert!(r.errors.is_empty(), "{:?}", r.errors);
    assert_eq!(r.new_board, 54);
    let list = boards(&s);
    assert_eq!(list.len(), 100, "keine Doppelten");
    for n in 11..=70 {
        let m = list
            .iter()
            .find(|m| m.article_no == Some(n))
            .unwrap_or_else(|| panic!("Artikel {n} fehlt"));
        assert_eq!(m.remote_id, format!("G{}", n - 1));
        assert_eq!(m.subject, format!("Betreff G{}", n - 1));
    }
    // Titel unter `last` hat die BID übernommen (Probe), keine Umnummerierung
    let top = list.iter().find(|m| m.article_no == Some(100)).unwrap();
    assert_eq!(top.remote_id, "G99");
    assert!(s.mail_of("OE2WAO").gaps(GROUP).unwrap().is_empty());
    // Zweiter Durchgang: nichts Neues
    assert_eq!(sync(&b, &s).new_board, 0);
    assert_eq!(boards(&s).len(), 100);
}

/// Über Funk abgelegter Rubrik-Titel (Ersatzkennung `Rubrik#n`, ohne Text).
fn radio_title(s: &Store, n: i64, subject: &str) -> i64 {
    s.mail_of("OE2WAO")
        .insert(&crate::store::mail::NewMail {
            folder: MailFolder::Board,
            board: GROUP.into(),
            remote_id: format!("{GROUP}#{n}"),
            article_no: Some(n),
            radio_no: None,
            from_addr: "OE1ABC".into(),
            to_addr: String::new(),
            subject: subject.into(),
            date_ms: Some(now() - DAY),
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
fn tcp_after_radio_titles_adopts_bids_no_duplicates() {
    // a) gleiche Nummern: Probe unter `last` übernimmt die BID
    let b = bx();
    articles(&b, &[1; 20], "T");
    let s = Store::open_memory().unwrap();
    s.mail_of("OE2WAO")
        .subscribe(GROUP, true, 30, now())
        .unwrap();
    for n in 11..=20 {
        radio_title(&s, n, &format!("Betreff T{}", n - 1));
    }
    s.mail_of("OE2WAO").group_set_last(GROUP, 20).unwrap();
    let r = sync(&b, &s);
    assert!(r.errors.is_empty(), "{:?}", r.errors);
    assert_eq!(r.new_board, 0);
    let list = boards(&s);
    assert_eq!(list.len(), 10, "keine Doppelten");
    assert!(list.iter().any(|m| m.remote_id == "T19"));
    // ein neuer Artikel kommt dazu: nur der ist neu
    articles(&b, &[0], "N");
    assert_eq!(sync(&b, &s).new_board, 1);
    assert_eq!(boards(&s).len(), 11);

    // b) Box hat inzwischen umnummeriert (zwei abgelaufen): unter den
    // Nummern stehen andere Artikel. Nicht raten – die Titel bleiben Titel,
    // die Artikel kommen als eigene Zeilen, keine Zeile wird verschmolzen.
    let b = bx();
    articles(&b, &[1; 20], "T");
    b.remove_article(GROUP, "T0");
    b.remove_article(GROUP, "T1");
    let s = Store::open_memory().unwrap();
    s.mail_of("OE2WAO")
        .subscribe(GROUP, true, 30, now())
        .unwrap();
    for n in 11..=20 {
        radio_title(&s, n, &format!("Betreff T{}", n - 1));
    }
    s.mail_of("OE2WAO").group_set_last(GROUP, 20).unwrap();
    let r = sync(&b, &s);
    assert!(r.errors.is_empty(), "{:?}", r.errors);
    assert_eq!(r.new_board, 18);
    let list = boards(&s);
    assert_eq!(list.len(), 28);
    let fallback = list
        .iter()
        .filter(|m| m.remote_id.starts_with(&format!("{GROUP}#")))
        .count();
    assert_eq!(fallback, 10, "Titel unverändert");
    // Text eines Titels: unter seiner Nummer steht ein anderer Artikel
    let t = list
        .iter()
        .find(|m| m.remote_id == format!("{GROUP}#18"))
        .unwrap();
    let e = fetch_article(&acc(&b), &s, t.id).unwrap_err();
    assert!(e.contains("passt nicht mehr zum Titel"), "{e}");
    assert_eq!(s.mail_get(t.id).unwrap().unwrap().body, None);
    // Ein Titel, dessen Nummer stimmt (Nummer 3 ist jetzt T4), wird geholt.
    let id = radio_title(&s, 3, "Betreff T4");
    let m = fetch_article(&acc(&b), &s, id).unwrap();
    assert_eq!(m.body.as_deref(), Some("Text T4\n"));
}

#[test]
fn probe_error_is_not_renumbering() {
    let nntp = fake(
        "200 fake NNTP\r\n",
        vec![
            "211 5 1 5 ampr.bbs.test\r\n",
            "500 Interner Fehler\r\n",
            "205 bye\r\n",
        ],
        false,
    );
    let b = bx();
    let a = MailAccount { nntp, ..acc(&b) };
    let s = Store::open_memory().unwrap();
    s.mail_of("OE2WAO")
        .subscribe("ampr.bbs.test", true, 30, now())
        .unwrap();
    s.mail_of("OE2WAO")
        .group_set_last("ampr.bbs.test", 5)
        .unwrap();
    s.mail_of("OE2WAO").gap_add("ampr.bbs.test", 1, 3).unwrap();
    let r = run_sync(&a, "geheim", &s, now());
    assert!(
        r.errors
            .iter()
            .any(|e| e.starts_with("NNTP: Rubrik ampr.bbs.test")),
        "{:?}",
        r.errors
    );
    assert_eq!(r.new_board, 0);
    assert_eq!(
        s.mail_of("OE2WAO").gaps("ampr.bbs.test").unwrap().len(),
        1,
        "Lücke bleibt"
    );
    assert!(s
        .mail_of("OE2WAO")
        .list(MailFolder::Board, "ampr.bbs.test", "", 10)
        .unwrap()
        .is_empty());
}

#[test]
fn renumbering_drops_gaps() {
    let b = bx();
    articles(&b, &[50, 50, 50, 1, 1], "A");
    let s = Store::open_memory().unwrap();
    s.mail_of("OE2WAO")
        .subscribe(GROUP, true, 30, now())
        .unwrap();
    assert_eq!(sync(&b, &s).new_board, 2);
    s.mail_of("OE2WAO").gap_add(GROUP, 1, 3).unwrap();
    // A3 läuft ab: Nummern rücken vor, die Lücke passt nicht mehr
    b.remove_article(GROUP, "A3");
    let r = sync(&b, &s);
    assert!(r.errors.is_empty(), "{:?}", r.errors);
    assert_eq!(r.new_board, 0, "nichts auf verschobenen Nummern geholt");
    assert_eq!(boards(&s).len(), 2);
    assert!(s.mail_of("OE2WAO").gaps(GROUP).unwrap().is_empty());
}

#[test]
fn unreachable_pop3_skips_nntp_on_same_host() {
    let port = {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        l.local_addr().unwrap().port()
    };
    let nntp = TcpListener::bind("127.0.0.1:0").unwrap();
    nntp.set_nonblocking(true).unwrap();
    let b = bx();
    let a = MailAccount {
        pop3: Endpoint::new("127.0.0.1", port),
        nntp: Endpoint::new("127.0.0.1", nntp.local_addr().unwrap().port()),
        ..acc(&b)
    };
    let s = Store::open_memory().unwrap();
    s.mail_of("OE2WAO")
        .subscribe(GROUP, true, 30, now())
        .unwrap();
    let r = run_sync_with(&a, "geheim", &s, now(), short());
    assert!(r.tcp_unreachable);
    assert_eq!(
        nntp.accept().unwrap_err().kind(),
        std::io::ErrorKind::WouldBlock,
        "keine NNTP-Verbindung"
    );
    assert!(
        r.errors.iter().any(|e| e.starts_with("NNTP")),
        "{:?}",
        r.errors
    );
}

#[test]
fn nntp_rid_is_bare_bid() {
    let b = bx();
    articles(&b, &[2, 1], "R");
    let s = Store::open_memory().unwrap();
    s.mail_of("OE2WAO")
        .subscribe(GROUP, true, 30, now())
        .unwrap();
    assert_eq!(sync(&b, &s).new_board, 2);
    let list = boards(&s);
    let mut rids: Vec<&str> = list.iter().map(|m| m.remote_id.as_str()).collect();
    rids.sort();
    assert_eq!(rids, ["R0", "R1"]);
    // Folge-Abgleich erkennt den bekannten Artikel (keine Umnummerierung)
    assert_eq!(sync(&b, &s).new_board, 0);
    assert_eq!(boards(&s).len(), 2);
    // Text holen vergleicht die Message-ID mit der BID
    let r0 = list.iter().find(|m| m.remote_id == "R0").unwrap();
    let m = fetch_article(&acc(&b), &s, r0.id).unwrap();
    assert_eq!(m.body.as_deref(), Some("Text R0\n"));
    let r1 = list.iter().find(|m| m.remote_id == "R1").unwrap().id;
    b.remove_article(GROUP, "R0");
    articles(&b, &[0, 0], "S");
    let r = sync(&b, &s);
    assert!(r.errors.is_empty(), "{:?}", r.errors);
    assert_eq!(r.new_board, 2);
    assert_eq!(boards(&s).len(), 4);
    // R1 steht jetzt unter Nummer 1 statt 2: per XOVER über die BID gefunden
    let m = fetch_article(&acc(&b), &s, r1).unwrap();
    assert_eq!(m.body.as_deref(), Some("Text R1\n"));
}

#[test]
fn pop3_does_not_duplicate_radio_mail() {
    let b = bx();
    b.add_mail("TB1", &mail("TB1", Some(1), "Hallo"));
    let s = Store::open_memory().unwrap();
    // Über Funk gelesen: Kennung = MID
    s.mail_of("OE2WAO")
        .insert(&crate::store::mail::NewMail {
            folder: MailFolder::Inbox,
            board: String::new(),
            remote_id: "TB1".into(),
            article_no: Some(1),
            radio_no: None,
            from_addr: "OE1ABC".into(),
            to_addr: "OE2WAO".into(),
            subject: "Hallo".into(),
            date_ms: Some(now() - DAY),
            size: 10,
            lines: 2,
            body: Some("Text über Funk\n".into()),
            raw_headers: String::new(),
            unread: false,
            raw: None,
        })
        .unwrap()
        .unwrap();
    let r = sync(&b, &s);
    assert!(r.errors.is_empty(), "{:?}", r.errors);
    assert_eq!(r.new_personal, 0);
    let list = inbox(&s);
    assert_eq!(list.len(), 1);
    assert!(!list[0].gone);
}

#[test]
fn pop3_fills_radio_title_only() {
    let b = bx();
    b.add_mail(
        "TB2",
        &mail("TB2", Some(1), "Treffen am Samstag im Klubheim"),
    );
    b.add_mail("TB3", &mail("TB3", Some(1), "Etwas anderes"));
    let s = Store::open_memory().unwrap();
    // Über Funk nur als Titel abgelegt (gekürzter Listentitel, Ersatzkennung)
    let title = s
        .mail_of("OE2WAO")
        .insert(&crate::store::mail::NewMail {
            folder: MailFolder::Inbox,
            board: String::new(),
            remote_id: "OE2WAO#3".into(),
            article_no: Some(3),
            radio_no: None,
            from_addr: "OE1ABC".into(),
            to_addr: "OE2WAO".into(),
            subject: "Treffen am Samstag".into(),
            date_ms: Some(now() - DAY),
            size: 0,
            lines: 2,
            body: None,
            raw_headers: String::new(),
            unread: false,
            raw: None,
        })
        .unwrap()
        .unwrap();
    let r = sync(&b, &s);
    assert!(r.errors.is_empty(), "{:?}", r.errors);
    assert_eq!(r.new_personal, 1, "nur TB3 ist neu");
    let list = inbox(&s);
    assert_eq!(list.len(), 2);
    let m = s.mail_get(title).unwrap().unwrap();
    assert_eq!(m.remote_id, "TB2");
    assert_eq!(m.subject, "Treffen am Samstag im Klubheim");
    assert!(m.body.as_deref().unwrap().starts_with("Text von TB2"));
    assert_eq!(m.article_no, Some(3));
    assert!(!m.unread, "Lesestand des Titels bleibt");
    assert!(!m.gone);
    assert!(!s.mail_raw_headers(title).unwrap().unwrap().is_empty());
    // zweiter Durchgang: nichts doppelt
    assert_eq!(sync(&b, &s).new_personal, 0);
    assert_eq!(inbox(&s).len(), 2);
}

/// Persönlicher Titel über Funk (Ersatzkennung `OE2WAO#n`), passend zu
/// `mail(bid, Some(1), subject)`.
fn radio_inbox_title(s: &Store, n: i64, subject: &str) -> i64 {
    s.mail_of("OE2WAO")
        .insert(&crate::store::mail::NewMail {
            folder: MailFolder::Inbox,
            board: String::new(),
            remote_id: format!("OE2WAO#{n}"),
            article_no: Some(n),
            radio_no: None,
            from_addr: "OE1ABC".into(),
            to_addr: "OE2WAO".into(),
            subject: subject.into(),
            date_ms: Some(now() - DAY),
            size: 0,
            lines: 2,
            body: None,
            raw_headers: String::new(),
            unread: false,
            raw: None,
        })
        .unwrap()
        .unwrap()
}

#[test]
fn pending_delete_of_radio_title_deletes_in_box_via_pop3() {
    let b = bx();
    b.add_mail("TB5", &mail("TB5", Some(1), "Weg damit"));
    let s = Store::open_memory().unwrap();
    let title = radio_inbox_title(&s, 2, "Weg damit");
    s.mail_delete_local(title).unwrap();
    let r = sync(&b, &s);
    assert!(r.errors.is_empty(), "{:?}", r.errors);
    assert_eq!(r.deleted, 1);
    assert_eq!(r.new_personal, 0);
    assert!(b.mails().is_empty(), "in der Box gelöscht");
    let m = s.mail_get(title).unwrap().unwrap();
    assert_eq!(m.remote_id, "TB5");
    assert!(!m.delete_pending);
    assert!(
        s.mail_get_visible(title).unwrap().is_none(),
        "bleibt gelöscht"
    );
    assert!(inbox(&s).is_empty());

    // Ohne passende Mail in der Box bleibt das Löschen vorgemerkt.
    let b = bx();
    let s = Store::open_memory().unwrap();
    let title = radio_inbox_title(&s, 3, "Gibt es nicht");
    s.mail_delete_local(title).unwrap();
    sync(&b, &s);
    assert!(s.mail_get(title).unwrap().unwrap().delete_pending);
}

#[test]
fn deleted_radio_title_is_not_refilled() {
    // Lokal gelöscht und erledigt: der Titel wird nie wieder belebt.
    let b = bx();
    b.add_mail("TB6", &mail("TB6", Some(1), "Alte Sache"));
    let s = Store::open_memory().unwrap();
    let title = radio_inbox_title(&s, 4, "Alte Sache");
    s.mail_delete_local(title).unwrap();
    s.mail_delete_done(title).unwrap();
    let r = sync(&b, &s);
    assert!(r.errors.is_empty(), "{:?}", r.errors);
    let m = s.mail_get(title).unwrap().unwrap();
    assert_eq!(m.remote_id, "OE2WAO#4");
    assert_eq!(m.body, None);
    assert!(s.mail_get_visible(title).unwrap().is_none());
    assert!(
        b.mails().contains(&"TB6".to_string()),
        "nicht in der Box gelöscht"
    );
}

#[test]
fn ambiguous_title_match_does_not_dele() {
    // Zwei Mails passen zum lokal gelöschten Titel: nichts löschen.
    let b = bx();
    b.add_mail("TB7", &mail("TB7", Some(1), "Treffen am Samstag"));
    b.add_mail("TB8", &mail("TB8", Some(1), "Treffen am Sonntag"));
    let s = Store::open_memory().unwrap();
    let title = radio_inbox_title(&s, 5, "Treffen am");
    s.mail_delete_local(title).unwrap();
    let r = sync(&b, &s);
    assert!(r.errors.is_empty(), "{:?}", r.errors);
    assert_eq!(r.deleted, 0);
    assert_eq!(b.mails().len(), 2, "nichts in der Box gelöscht");
    let m = s.mail_get(title).unwrap().unwrap();
    assert_eq!(m.remote_id, "OE2WAO#5");
    assert!(m.delete_pending, "Löschen bleibt vorgemerkt");
    assert_eq!(m.body, None);

    // Titel ohne Uhrzeit (00:00): auch bei nur einer passenden Mail nicht.
    let b = bx();
    let d = chrono::DateTime::from_timestamp_millis(now() - DAY)
        .unwrap()
        .date_naive()
        .and_hms_opt(0, 0, 0)
        .unwrap()
        .and_utc()
        .timestamp_millis();
    b.add_mail("TB9", &mail("TB9", Some(1), "Einzeln"));
    let s = Store::open_memory().unwrap();
    let title = radio_inbox_title(&s, 6, "Einzeln");
    s.conn
        .execute(
            "UPDATE mail_messages SET date_ms = ?2 WHERE id = ?1",
            rusqlite::params![title, d],
        )
        .unwrap();
    s.mail_delete_local(title).unwrap();
    let r = sync(&b, &s);
    assert_eq!(r.deleted, 0, "{:?}", r.errors);
    assert_eq!(b.mails(), ["TB9"]);
    assert!(s.mail_get(title).unwrap().unwrap().delete_pending);
}

#[test]
fn deleted_board_title_does_not_absorb_article() {
    let b = bx();
    articles(&b, &[1; 5], "D");
    let s = Store::open_memory().unwrap();
    s.mail_of("OE2WAO")
        .subscribe(GROUP, true, 30, now())
        .unwrap();
    let title = radio_title(&s, 5, "Betreff D4");
    s.mail_delete_local(title).unwrap();
    s.mail_of("OE2WAO").group_set_last(GROUP, 5).unwrap();
    let r = sync(&b, &s);
    assert!(r.errors.is_empty(), "{:?}", r.errors);
    let t = s.mail_get(title).unwrap().unwrap();
    assert_eq!(t.remote_id, format!("{GROUP}#5"), "gelöschter Titel bleibt");
    assert!(s.mail_get_visible(title).unwrap().is_none());
    assert!(s
        .mail_of("OE2WAO")
        .find_rid(MailFolder::Board, GROUP, "D4")
        .unwrap()
        .is_some());
}

/// Entwürfe beider Konten: Weder der PR-Box-Abgleich (TCP) noch der
/// Winlink-Abgleich senden, ändern oder löschen sie.
#[test]
fn drafts_never_in_outbox_or_sync() {
    use crate::mail::winlink::b2f::Credentials;
    use crate::mail::winlink::cmssim::CmsSim;
    use crate::mail::winlink::telnet::connect_cms;
    use crate::store::drafts::DraftData;

    let b = bx();
    let s = Store::open_memory().unwrap();
    let d = DraftData {
        to: "OE1ABC".into(),
        subject: "Nur lokal".into(),
        body: "Entwurf\n".into(),
        ..Default::default()
    };
    let pd = s.mail_of("OE2WAO").save_draft(None, &d).unwrap();
    let wd = s.winlink_of("OE2WAO").save_draft(None, &d).unwrap();
    let before = (s.mail_get(pd).unwrap(), s.mail_get(wd).unwrap());

    // PR-Box: nichts gesendet.
    let r = sync(&b, &s);
    assert_eq!(r.sent, 0, "{r:?}");
    assert!(b.received().is_empty());

    // Winlink gegen den Simulator (nur 127.0.0.1): nichts gesendet.
    let (sim, port) = CmsSim::start();
    sim.add_account("OE2WAO", "Geheim-1");
    let creds = Credentials {
        call: "OE2WAO".into(),
        password: zeroize::Zeroizing::new("Geheim-1".into()),
    };
    let mut link = connect_cms(
        "127.0.0.1",
        port,
        "OE2WAO",
        std::time::Duration::from_secs(5),
    )
    .unwrap();
    let rep = crate::mail::winlink::sync::sync(&s, "OE2WAO", &creds, &mut link);
    assert_eq!(rep.error, None, "{rep:?}");
    assert_eq!(rep.sent, 0);
    assert!(sim.received("OE2WAO").is_empty());

    // Beide Entwürfe unverändert da.
    assert_eq!((s.mail_get(pd).unwrap(), s.mail_get(wd).unwrap()), before);
    assert_eq!(s.mail_of("OE2WAO").draft(pd).unwrap(), Some(d.clone()));
    assert_eq!(s.winlink_of("OE2WAO").draft(wd).unwrap(), Some(d));
}
