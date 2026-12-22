use super::parse::*;
use crate::settings::MailCharset;

const SAMPLE: &[u8] = b"X-Path: oe2xzr\nMessage-ID: <15ZOE2XZR001@oe2xzr>\nFrom: oe2xzr@oe2xzr\nTo: oe2wao@oe2xzr\nDate: Fri, 1 May 2025 00:00:00\nSubject: Monthly sysinfo from OE2XZR\n\nHallo Mike\n.Punkt am Anfang\nGr\xfc\xdfe \xe4\n";

#[test]
fn beispielmail_aus_dem_mitschnitt() {
    let p = parse_message(SAMPLE, MailCharset::Latin1);
    assert_eq!(p.from, "oe2xzr@oe2xzr");
    assert_eq!(p.to, "oe2wao@oe2xzr");
    assert_eq!(p.subject, "Monthly sysinfo from OE2XZR");
    assert_eq!(p.msgid, "15ZOE2XZR001@oe2xzr");
    assert_eq!(p.date_ms, Some(1_746_057_600_000));
    assert!(p.headers.contains("X-Path: oe2xzr"));
    assert!(!p.headers.contains("Hallo"));
    assert_eq!(p.body, "Hallo Mike\n.Punkt am Anfang\nGrüße ä\n");
}

#[test]
fn fehlende_leerzeile_text_ab_erster_nichtkopfzeile() {
    let raw = b"From: a@b\nSubject: Test\nHallo zusammen\nzweite Zeile\n";
    let p = parse_message(raw, MailCharset::Latin1);
    assert_eq!(p.subject, "Test");
    assert_eq!(p.body, "Hallo zusammen\nzweite Zeile\n");
}

#[test]
fn ohne_date_kein_zeitstempel() {
    let p = parse_message(b"From: a@b\nSubject: x\n\ntext\n", MailCharset::Latin1);
    assert_eq!(p.date_ms, None);
    assert_eq!(p.msgid, "");
}

#[test]
fn kopf_fortsetzungszeilen_und_crlf() {
    let raw = b"Subject: erste\r\n zweite\r\nFrom: a@b\r\n\r\nBody\r\n";
    let p = parse_message(raw, MailCharset::Latin1);
    assert_eq!(p.subject, "erste zweite");
    assert_eq!(p.body, "Body\n");
}

#[test]
fn subject_rfc2047() {
    let p = parse_message(
        b"Subject: =?ISO-8859-1?Q?M=E4rz_Treffen?=\n\nx\n",
        MailCharset::Latin1,
    );
    assert_eq!(p.subject, "März Treffen");
    let p = parse_message(
        b"Subject: =?UTF-8?B?w6RiYw==?= rest\n\nx\n",
        MailCharset::Latin1,
    );
    assert_eq!(p.subject, "äbc rest");
}

#[test]
fn decode_bevorzugt_utf8() {
    assert_eq!(
        decode_text("Grüße".as_bytes(), MailCharset::Latin1),
        "Grüße"
    );
    assert_eq!(decode_text(b"Gr\xfc\xdfe", MailCharset::Latin1), "Grüße");
    assert_eq!(decode_text(b"\x84", MailCharset::Cp437), "ä");
    assert_eq!(decode_text(b"Gr\xfc", MailCharset::Utf8), "Gr\u{fffd}");
}

#[test]
fn encode_zeichensaetze() {
    assert_eq!(encode_text("ä€", MailCharset::Latin1), vec![0xE4, b'?']);
    assert_eq!(encode_text("äß", MailCharset::Cp437), vec![0x84, 0xE1]);
    assert_eq!(encode_text("😀x", MailCharset::Cp437), vec![b'?', b'x']);
    assert_eq!(encode_text("ä", MailCharset::Utf8), "ä".as_bytes().to_vec());
}

#[test]
fn datumsformate() {
    assert_eq!(
        parse_date("Fri, 1 May 2025 00:00:00"),
        Some(1_746_057_600_000)
    );
    assert_eq!(
        parse_date("Sun, 2 Jan 2022 20:09:00 +0100"),
        Some(1_641_150_540_000)
    );
    assert_eq!(
        parse_date("Sun, 2 Jan 2022 19:09:00 GMT"),
        Some(1_641_150_540_000)
    );
    assert_eq!(parse_date("2 Jan 2022 19:09"), Some(1_641_150_540_000));
    assert_eq!(
        parse_date("Sun, 2 Jan 2022 19:09:00"),
        Some(1_641_150_540_000)
    );
    assert_eq!(parse_date("kein Datum"), None);
    assert_eq!(parse_date(""), None);
    assert_eq!(parse_date("Fri, 32 May 2025 00:00:00"), None);
}
