//! Clients gegen die nachgebaute Box (nur 127.0.0.1).

use std::net::TcpListener;
use std::time::{Duration, Instant};

use super::conn::Timeouts;
use super::nntp::Nntp;
use super::pop3::Pop3;
use super::smtp::send_mail;
use super::testbox::TestBox;
use super::{Endpoint, MailError};
use crate::settings::MailCharset;

fn bx() -> TestBox {
    TestBox::start("OE2WAO", "geheim")
}

fn logged_in(b: &TestBox) -> Pop3 {
    let mut p = Pop3::connect(&b.pop3).expect("connect");
    p.login("oe2wao", "GEHEIM").expect("login");
    p
}

#[test]
fn pop3_login_ok_und_falsch() {
    let b = bx();
    let mut p = Pop3::connect(&b.pop3).unwrap();
    p.login("OE2WAO", "geheim").unwrap();
    p.quit().unwrap();

    let mut p = Pop3::connect(&b.pop3).unwrap();
    let e = p.login("OE2WAO", "falsch").unwrap_err();
    assert!(matches!(e, MailError::Auth(ref l) if l.contains("Authorization failed")));
    assert!(!e.to_string().contains("falsch"));
}

#[test]
fn pop3_gesperrt() {
    let b = bx();
    b.set_locked(true);
    let mut p = Pop3::connect(&b.pop3).unwrap();
    assert_eq!(p.login("OE2WAO", "geheim"), Err(MailError::Locked));
}

#[test]
fn pop3_zweite_sitzung_gesperrt() {
    let b = bx();
    let _p1 = logged_in(&b);
    let mut p2 = Pop3::connect(&b.pop3).unwrap();
    assert_eq!(p2.login("OE2WAO", "geheim"), Err(MailError::Locked));
}

#[test]
fn pop3_uidl_retr_punkt_verdopplung() {
    let b = bx();
    b.add_mail("AAA", "From: a@b\nSubject: eins\n\n.Punkt\nText ä\n");
    b.add_mail("BBB", "From: c@d\nSubject: zwei\n\nx\n");
    let mut p = logged_in(&b);
    assert_eq!(
        p.uidl().unwrap(),
        vec![(1, "AAA".to_string()), (2, "BBB".to_string())]
    );
    let raw = p.retr(1).unwrap();
    assert_eq!(
        raw,
        b"From: a@b\nSubject: eins\n\n.Punkt\nText \xe4\n".to_vec()
    );
    assert!(b.mail_read("AAA"));
    assert!(!b.mail_read("BBB"));
}

#[test]
fn pop3_dele_loescht_sofort_und_nummeriert_neu() {
    let b = bx();
    for id in ["AAA", "BBB", "CCC"] {
        b.add_mail(id, "Subject: s\n\nx\n");
    }
    let mut p = logged_in(&b);
    p.dele(1).unwrap();
    assert_eq!(b.mails(), vec!["BBB", "CCC"]); // sofort, nicht erst bei QUIT
                                               // innerhalb der Sitzung bleibt die Nummerierung
    assert_eq!(
        p.uidl().unwrap(),
        vec![(2, "BBB".to_string()), (3, "CCC".to_string())]
    );
    assert!(matches!(p.retr(1), Err(MailError::Protocol(l)) if l.contains("no such message")));
    assert!(matches!(p.dele(1), Err(MailError::Protocol(_))));
    p.quit().unwrap();

    // neue Sitzung: neu nummeriert
    let mut p = logged_in(&b);
    assert_eq!(
        p.uidl().unwrap(),
        vec![(1, "BBB".to_string()), (2, "CCC".to_string())]
    );
}

#[test]
fn smtp_mit_pop_vorher() {
    let b = bx();
    logged_in(&b).quit().unwrap();
    assert!(b.pop_login_ok());
    send_mail(
        &b.smtp,
        "hamterm",
        "oe2wao@oe2xzr",
        "dl1abc@db0xyz",
        "Grüße ✓",
        b"Hallo\n.Punkt\nEnde\n",
        MailCharset::Latin1,
    )
    .unwrap();
    let r = b.received();
    assert_eq!(r.len(), 1);
    assert_eq!(r[0].0, "oe2wao@oe2xzr");
    assert_eq!(r[0].1, "dl1abc@db0xyz");
    let data = &r[0].2;
    assert!(data.contains("Subject: Grüße ?\n"), "{data}");
    assert!(data.contains("From: <oe2wao@oe2xzr>\n"));
    assert!(data.contains("To: <dl1abc@db0xyz>\n"));
    assert!(data.contains("Date: "));
    assert!(data.ends_with("\n\nHallo\n.Punkt\nEnde\n"), "{data}");
}

#[test]
fn smtp_ohne_pop_ist_protokollfehler_500() {
    let b = bx();
    let e = send_mail(
        &b.smtp,
        "hamterm",
        "oe2wao",
        "x@y",
        "s",
        b"t\n",
        MailCharset::Latin1,
    )
    .unwrap_err();
    match e {
        MailError::Protocol(l) => {
            assert!(l.starts_with("500 OE2WAO has to POP before SMTP"), "{l}")
        }
        o => panic!("{o:?}"),
    }
    assert!(b.received().is_empty());
}

#[test]
fn nntp_list_group_xover_article() {
    let b = bx();
    b.add_article(
        "VEREINE/OEVSV",
        "1AAA",
        "oe1xyz@oe1xyz",
        "Erster",
        "Sun, 2 Jan 2022 20:09:00 +0100",
        "Zeile 1\n.Zeile 2\n",
    );
    b.add_article(
        "VEREINE/OEVSV",
        "2BBB",
        "oe3abc@oe3abc",
        "Zweiter Grüße",
        "Mon, 3 Jan 2022 10:00:00",
        "Text ä\n",
    );
    let mut n = Nntp::connect(&b.nntp).unwrap();
    b.add_article(
        "VEREINE/OEVSV",
        "3CCC",
        "oe5abc@oe5abc",
        "=?UTF-8?Q?Gr=C3=BC=C3=9Fe?= aus Linz",
        "Mon, 3 Jan 2022 11:00:00",
        "Text\n",
    );
    assert_eq!(
        n.list().unwrap(),
        vec![("ampr.bbs.vereine.oevsv".to_string(), 3)]
    );
    assert!(matches!(n.group("nix"), Err(MailError::Protocol(l)) if l.starts_with("411")));
    assert_eq!(n.group("ampr.bbs.vereine.oevsv").unwrap(), (3, 1, 3));

    let ov = n.xover(1, 2, MailCharset::Latin1).unwrap();
    assert_eq!(ov.len(), 2);
    assert_eq!(ov[0].num, 1);
    assert_eq!(ov[0].subject, "Erster");
    assert_eq!(ov[0].from, "oe1xyz@oe1xyz");
    assert_eq!(ov[0].date_ms, Some(1_641_150_540_000));
    assert_eq!(ov[0].msgid, "1AAA@BpiM2U-WAO");
    assert_eq!(ov[1].subject, "Zweiter Grüße");
    assert_eq!(ov[0].bytes, 17);
    assert_eq!(ov[0].lines, 2);
    assert_eq!(ov[1].date_ms, Some(1_641_204_000_000));
    // nur Teilbereich
    assert_eq!(n.xover(2, 2, MailCharset::Latin1).unwrap().len(), 1);
    // RFC-2047-Betreff wird wie bei POP3 aufgelöst.
    let ov3 = n.xover(3, 3, MailCharset::Latin1).unwrap();
    assert_eq!(ov3[0].subject, "Grüße aus Linz");

    let a = n.article(1).unwrap();
    let text = String::from_utf8(a).unwrap();
    assert!(text.contains("Subject: Erster\n"));
    assert!(text.ends_with("\n\nZeile 1\n.Zeile 2\n"), "{text:?}");
    let a2 = n.article(2).unwrap();
    assert!(a2.ends_with(b"Text \xe4\n"));
    assert!(matches!(n.article(9), Err(MailError::Protocol(_))));
    n.quit().unwrap();
}

#[test]
fn nntp_ohne_gruppe_article_fehlschlag() {
    let b = bx();
    let mut n = Nntp::connect(&b.nntp).unwrap();
    assert!(matches!(n.article(1), Err(MailError::Protocol(_))));
}

#[test]
fn verbindung_fehlgeschlagen_ist_connect() {
    // Port ermitteln, der gerade frei ist, dann schließen
    let port = TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    let e = Pop3::connect(&Endpoint::new("127.0.0.1", port))
        .err()
        .unwrap();
    assert!(matches!(e, MailError::Connect(_)), "{e:?}");
}

#[test]
fn zeitlimit_wenn_server_schweigt() {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let ep = Endpoint::new("127.0.0.1", l.local_addr().unwrap().port());
    let t = Timeouts {
        connect: Duration::from_secs(2),
        read: Duration::from_millis(200),
    };
    let start = Instant::now();
    let e = Pop3::connect_with(&ep, t).err().unwrap();
    assert_eq!(e, MailError::Timeout);
    assert!(start.elapsed() < Duration::from_secs(5));
    drop(l);
}

#[test]
fn abbruch_mitten_im_retr_ist_io_fehler() {
    // Server schickt Teil einer Mail und schließt
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let ep = Endpoint::new("127.0.0.1", l.local_addr().unwrap().port());
    std::thread::spawn(move || {
        use std::io::{BufRead, BufReader, Write};
        let (s, _) = l.accept().unwrap();
        let mut w = s.try_clone().unwrap();
        let mut r = BufReader::new(s);
        w.write_all(b"+OK hi\n").unwrap();
        let mut line = String::new();
        for reply in ["+OK pw\n", "+OK in\n", "+OK message follows\nSubject: x\n"] {
            line.clear();
            r.read_line(&mut line).unwrap();
            w.write_all(reply.as_bytes()).unwrap();
        }
    });
    let mut p = Pop3::connect(&ep).unwrap();
    p.login("u", "p").unwrap();
    assert!(matches!(p.retr(1), Err(MailError::Io(_))));
}

#[test]
fn smtp_utf8_betreff_und_text() {
    let b = bx();
    logged_in(&b).quit().unwrap();
    send_mail(
        &b.smtp,
        "hamterm",
        "oe2wao",
        "x@y",
        "Grüße",
        "Text ä
"
        .as_bytes(),
        MailCharset::Utf8,
    )
    .unwrap();
    let data = &b.received()[0].2;
    assert!(
        data.contains(
            "Subject: Grüße
"
        ),
        "{data}"
    );
    assert!(data.ends_with(
        "Text ä
"
    ));
}

#[test]
fn smtp_empfaenger_abgelehnt_550() {
    let b = bx();
    logged_in(&b).quit().unwrap();
    b.set_reject_rcpt(Some("bad@box"));
    let e = send_mail(
        &b.smtp,
        "h",
        "oe2wao",
        "BAD@box",
        "s",
        b"t
",
        MailCharset::Latin1,
    )
    .unwrap_err();
    assert!(matches!(e, MailError::Protocol(l) if l.starts_with("550")));
    assert!(b.received().is_empty());
    b.set_reject_rcpt(None);
    send_mail(
        &b.smtp,
        "h",
        "oe2wao",
        "BAD@box",
        "s",
        b"t
",
        MailCharset::Latin1,
    )
    .unwrap();
    assert_eq!(b.received().len(), 1);
}

#[test]
fn befehlsargumente_mit_zeilenumbruch_abgelehnt() {
    let b = bx();
    let mut p = Pop3::connect(&b.pop3).unwrap();
    let e = p
        .login(
            "oe2wao
DELE 1",
            "geheim",
        )
        .unwrap_err();
    assert!(!e.to_string().contains("DELE"));
    let mut n = Nntp::connect(&b.nntp).unwrap();
    let e = n
        .group(
            "a
LIST",
        )
        .unwrap_err();
    assert!(!e.to_string().contains("LIST"));
    // Verbindung bleibt benutzbar, nichts wurde gesendet
    assert!(n.list().unwrap().is_empty());
}
