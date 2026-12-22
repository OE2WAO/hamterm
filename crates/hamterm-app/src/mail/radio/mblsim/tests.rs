//! Selbsttests der simulierten MBL-Box: ihre Ausgaben müssen die Zerleger der
//! Profile (`mbl/bpq.rs`, `mbl/fbb.rs`) verstehen.

use std::sync::atomic::AtomicBool;
use std::time::Duration;

use super::super::link::{BoxLink, Dialog, RadioError};
use super::super::mbl::{
    fbb::{lc_filter, prompt_key},
    parse_sid, Bpq, Fbb, FbbLang, KillResult, MblKind, Profile, Question, SendResult,
};
use super::*;

const QUIET: Duration = Duration::from_millis(30);
const IDLE: Duration = Duration::from_millis(500);

fn profile(kind: MblKind, lang: FbbLang) -> Box<dyn Profile> {
    match kind {
        MblKind::Bpq => Box::new(Bpq),
        MblKind::Fbb => Box::new(Fbb { lang }),
    }
}

/// Die drei Box-Varianten: BPQ, FBB englisch, FBB deutsch.
fn variants() -> [(MblKind, FbbLang); 3] {
    [
        (MblKind::Bpq, FbbLang::En),
        (MblKind::Fbb, FbbLang::En),
        (MblKind::Fbb, FbbLang::De),
    ]
}

fn sim(kind: MblKind, lang: FbbLang) -> MblSim {
    MblSim::new(kind, "OE2WAO", "OE0BOX")
        .lang(lang)
        .personal(
            10,
            "DL1ABC",
            "Test mail",
            "Hallo Mike,\nzweite Zeile.\n\n73 de DL1ABC",
        )
        .bulletin(11, "ALL", "F6ABC", "Test bulletin", "Bulletin-Text")
        .other(12, "DL9XYZ", "DL1ABC", "Fremde Mail", "Geheim")
        .bulletin(13, "DX", "N1ABC", "DX news", "Neuigkeiten")
}

/// Letzte nicht leere Zeile ist ein Prompt des Profils.
fn at_prompt(p: &dyn Profile) -> impl Fn(&str) -> bool + '_ {
    move |b: &str| {
        b.lines()
            .rev()
            .find(|l| !l.trim().is_empty())
            .is_some_and(|l| p.is_prompt(l))
    }
}

/// Hält Leitung, Abbruch-Flag und Profil; je Schritt ein neuer `Dialog`
/// (Seitenumbruch des Profils, Antwort leere Zeile).
struct Box_ {
    link: MblSimLink,
    abort: AtomicBool,
    kind: MblKind,
    lang: FbbLang,
    p: Box<dyn Profile>,
}

impl Box_ {
    fn open(s: MblSim, kind: MblKind, lang: FbbLang) -> Self {
        Box_ {
            link: s.link(),
            abort: AtomicBool::new(false),
            kind,
            lang,
            p: profile(kind, lang),
        }
    }

    /// Sendet `cmd` (wenn angegeben) und wartet mit Ruhe auf `pred`.
    fn step(&mut self, cmd: Option<&str>, pred: &dyn Fn(&str) -> bool) -> String {
        let mut d = Dialog::new(&mut self.link, &self.abort);
        d.set_pager(pager_of(self.kind));
        d.set_pager_answer("");
        if let Some(c) = cmd {
            d.send(c).unwrap();
        }
        d.wait_quiet(pred, QUIET, IDLE).unwrap()
    }

    /// Wartet auf den Prompt, ohne vorher zu senden.
    fn greeting(&mut self) -> String {
        let p = profile(self.kind, self.lang);
        let pred = at_prompt(&*p);
        self.step(None, &pred)
    }

    fn cmd_until(&mut self, cmd: &str, pred: &dyn Fn(&str) -> bool) -> String {
        self.step(Some(cmd), pred)
    }

    /// Sendet `cmd` und wartet auf den Prompt.
    fn cmd(&mut self, cmd: &str) -> String {
        let p = profile(self.kind, self.lang);
        let pred = at_prompt(&*p);
        self.step(Some(cmd), &pred)
    }
}

fn pager_of(kind: MblKind) -> fn(&str) -> Option<usize> {
    match kind {
        MblKind::Bpq => |b| Bpq.paging(b),
        MblKind::Fbb => |b| Fbb { lang: FbbLang::En }.paging(b),
    }
}

/// Ausgabe ohne die Prompt-Zeile am Ende (wie `Dialog::wait_prompt`).
fn strip_prompt(out: &str) -> &str {
    let t = out.trim_end_matches('\n');
    &t[..t.rfind('\n').map_or(0, |i| i + 1)]
}

/// Liest alles bis zur Trennung.
fn drain(link: &mut MblSimLink) -> String {
    let mut out = String::new();
    while let Ok(Some(t)) = link.recv(Duration::ZERO) {
        out.push_str(&t);
    }
    out
}

fn today() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_millis() as i64
}

#[test]
fn login_sends_sid_and_prompt() {
    for (kind, lang) in variants() {
        let mut b = Box_::open(sim(kind, lang), kind, lang);
        let g = b.greeting();
        let sid = g.lines().find_map(parse_sid).expect("SID");
        let name = if kind == MblKind::Bpq { "BPQ" } else { "FBB" };
        assert_eq!(sid.name, name, "{g}");
        assert!(b.p.question(&g).is_none(), "{g}");
    }
}

#[test]
fn list_shows_own_personal_and_all_bulletins() {
    for (kind, lang) in variants() {
        let mut b = Box_::open(sim(kind, lang), kind, lang);
        b.greeting();
        let out = b.cmd(&super::super::mbl::cmd_list_from(1));
        let list = b.p.parse_list(strip_prompt(&out), today()).unwrap();
        let nums: Vec<i64> = list.iter().map(|e| e.number).collect();
        assert_eq!(nums, vec![13, 11, 10], "{kind:?} {lang:?}\n{out}");
        let own = &list[2];
        assert_eq!((own.kind, own.status), ('P', 'N'));
        assert_eq!(own.to, "OE2WAO");
        assert_eq!(own.from, "DL1ABC");
        assert_eq!(own.subject, "Test mail");
        assert_eq!(list[1].to, "ALL");
        assert!(list.iter().all(|e| e.date_ms.is_some()));
        // `LL 1` = neueste sichtbare Nummer; `L n` einzeln.
        let out = b.cmd(&super::super::mbl::cmd_last(1));
        let list = b.p.parse_list(strip_prompt(&out), today()).unwrap();
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].number, 13);
        let out = b.cmd(&super::super::mbl::cmd_list_one(12));
        assert!(
            b.p.parse_list(strip_prompt(&out), today())
                .unwrap()
                .is_empty(),
            "{out}"
        );
        let out = b.cmd(&super::super::mbl::cmd_list_from(14));
        assert!(
            b.p.parse_list(strip_prompt(&out), today())
                .unwrap()
                .is_empty(),
            "{out}"
        );
    }
}

#[test]
fn read_own_and_foreign() {
    for (kind, lang) in variants() {
        let s = sim(kind, lang);
        let mut b = Box_::open(s, kind, lang);
        b.greeting();
        let out = b.cmd("R 10");
        assert!(b.p.read_done(&out, 10), "{out}");
        let m = b.p.parse_read(&out, 10).expect(&out);
        assert_eq!(m.from, "DL1ABC");
        assert_eq!(m.to, "OE2WAO");
        assert_eq!(m.subject, "Test mail");
        assert_eq!(m.bid, "10_OE0BOX");
        assert_eq!(m.body, "Hallo Mike,\nzweite Zeile.\n\n73 de DL1ABC");
        // Gelesen: Status Y.
        let out = b.cmd("L 10");
        assert_eq!(
            b.p.parse_list(strip_prompt(&out), today()).unwrap()[0].status,
            'Y'
        );
        // Fremde P-Mail: nicht lesbar.
        let out = b.cmd("R 12");
        assert!(!b.p.read_done(&out, 12), "{out}");
        let expect = match (kind, lang) {
            (MblKind::Bpq, _) => "Message 12 not for you",
            (_, FbbLang::En) => "*** Error : Message #12 does not exist.",
            (_, FbbLang::De) => "*** Fehler : Nachricht #12 existiert nicht.",
        };
        assert!(out.contains(expect), "{out}");
    }
}

#[test]
fn kill_answers() {
    for (kind, lang) in variants() {
        let s = sim(kind, lang);
        let state = s.state();
        let mut b = Box_::open(s, kind, lang);
        b.greeting();
        let out = b.cmd("K 12");
        match b.p.parse_kill(&out) {
            Some(KillResult::Denied(l)) => {
                if kind == MblKind::Bpq {
                    assert_eq!(l, "Not your message");
                }
            }
            r => panic!("{r:?}\n{out}"),
        }
        // Fremdes Bulletin auch nicht.
        let out = b.cmd("K 11");
        assert!(
            matches!(b.p.parse_kill(&out), Some(KillResult::Denied(_))),
            "{out}"
        );
        let out = b.cmd("K 10");
        assert_eq!(b.p.parse_kill(&out), Some(KillResult::Killed), "{out}");
        let out = b.cmd("K 10");
        assert_eq!(b.p.parse_kill(&out), Some(KillResult::NotFound), "{out}");
        let out = b.cmd("K 99");
        assert_eq!(b.p.parse_kill(&out), Some(KillResult::NotFound), "{out}");
        assert_eq!(state.lock().unwrap().killed, vec![10]);
        let out = b.cmd("L 1-");
        let nums: Vec<i64> =
            b.p.parse_list(strip_prompt(&out), today())
                .unwrap()
                .iter()
                .map(|e| e.number)
                .collect();
        assert_eq!(nums, vec![13, 11]);
    }
}

/// `SP`/`SB`, Titel, Text, `/EX`: Box legt ab und bestätigt.
fn send(b: &mut Box_, cmd: &str, title: &str, lines: &[&str]) -> String {
    let p = profile(b.kind, b.lang);
    let tp = |t: &str| p.title_prompt(t);
    let out = b.cmd_until(cmd, &tp);
    assert!(p.title_prompt(&out), "{out}");
    let xp = |t: &str| p.text_prompt(t);
    let out = b.cmd_until(title, &xp);
    assert!(p.text_prompt(&out), "{out}");
    for l in lines {
        b.link.send_line(l).unwrap();
    }
    b.cmd(super::super::mbl::END_TEXT)
}

#[test]
fn send_stores_and_confirms() {
    for (kind, lang) in variants() {
        let s = sim(kind, lang);
        let state = s.state();
        let mut b = Box_::open(s, kind, lang);
        b.greeting();
        let to = super::super::mbl::cmd_send_personal("DL1ABC", Some("OE0BOX.#OE2.AUT.EU"));
        let out = send(&mut b, &to, "Hallo", &["Zeile 1", " /EX", "Zeile 3"]);
        match b.p.parse_sent(&out) {
            SendResult::Stored { number, bid } => {
                // FBB deutsch nennt keine Nummer.
                if (kind, lang) == (MblKind::Fbb, FbbLang::De) {
                    assert_eq!(number, None);
                } else {
                    assert_eq!(number, Some(14), "{out}");
                }
                assert_eq!(bid.as_deref(), Some("14_OE0BOX"));
            }
            r => panic!("{r:?}\n{out}"),
        }
        // Bulletin ohne Route.
        let out = send(&mut b, "SB ALL", "Rundspruch", &["Text"]);
        assert!(
            matches!(b.p.parse_sent(&out), SendResult::Stored { .. }),
            "{out}"
        );
        let st = state.lock().unwrap();
        assert_eq!(st.sent.len(), 2);
        assert_eq!(st.sent[0].number, 14);
        assert_eq!(st.sent[0].kind, 'P');
        assert_eq!(st.sent[0].to, "DL1ABC");
        assert_eq!(st.sent[0].at.as_deref(), Some("OE0BOX.#OE2.AUT.EU"));
        assert_eq!(st.sent[0].subject, "Hallo");
        assert_eq!(st.sent[0].body, "Zeile 1\n /EX\nZeile 3");
        assert_eq!(st.sent[1].kind, 'B');
        assert_eq!(st.sent[1].at, None);
        drop(st);
        // Eigene gesendete Mail ist sichtbar (von mir).
        let out = b.cmd("L 14");
        assert_eq!(
            b.p.parse_list(strip_prompt(&out), today()).unwrap().len(),
            1,
            "{out}"
        );
    }
}

#[test]
fn empty_title_cancels() {
    for (kind, lang) in variants() {
        let s = sim(kind, lang);
        let state = s.state();
        let mut b = Box_::open(s, kind, lang);
        b.greeting();
        let p = profile(kind, lang);
        let tp = |t: &str| p.title_prompt(t);
        b.cmd_until("SP DL1ABC", &tp);
        let out = b.cmd("");
        assert!(!p.text_prompt(&out), "{out}");
        assert!(state.lock().unwrap().sent.is_empty());
    }
}

#[test]
fn bpq_held_mail_is_invisible() {
    let s = sim(MblKind::Bpq, FbbLang::En).hold_new();
    let state = s.state();
    let mut b = Box_::open(s, MblKind::Bpq, FbbLang::En);
    b.greeting();
    let out = send(&mut b, "SP DL1ABC", "Hallo", &["Text"]);
    assert!(
        matches!(
            b.p.parse_sent(&out),
            SendResult::Stored {
                number: Some(14),
                ..
            }
        ),
        "{out}"
    );
    assert!(state.lock().unwrap().sent[0].held);
    let out = b.cmd("L 14");
    assert!(
        b.p.parse_list(strip_prompt(&out), today())
            .unwrap()
            .is_empty(),
        "{out}"
    );
}

#[test]
fn bpq_closes_after_five_invalid_commands() {
    let s = sim(MblKind::Bpq, FbbLang::En);
    let state = s.state();
    let mut b = Box_::open(s, MblKind::Bpq, FbbLang::En);
    b.greeting();
    for i in 1..=4 {
        let out = b.cmd("XYZ");
        assert_eq!(
            b.p.box_error(&out).as_deref(),
            Some("Invalid Command"),
            "{i}"
        );
    }
    b.link.send_line("XYZ").unwrap();
    assert_eq!(
        drain(&mut b.link),
        "Invalid Command\nToo many errors - closing\n"
    );
    assert!(matches!(
        b.link.recv(Duration::ZERO),
        Err(RadioError::Disconnected(_))
    ));
    // Der sechste Befehl kommt nicht mehr an.
    assert!(b.link.send_line("XYZ").is_err());
    let st = state.lock().unwrap();
    assert_eq!(st.errors, 5);
    assert!(st.closed);
}

#[test]
fn fbb_closes_after_twenty_invalid_commands() {
    for lang in [FbbLang::En, FbbLang::De] {
        let s = sim(MblKind::Fbb, lang);
        let state = s.state();
        let mut b = Box_::open(s, MblKind::Fbb, lang);
        b.greeting();
        for _ in 1..=19 {
            let out = b.cmd("XYZ");
            let err = b.p.box_error(&out).unwrap();
            let expect = match lang {
                FbbLang::En => "*** Error : [XYZ] is not a valid command.",
                FbbLang::De => "*** Fehler : Befehl XYZ unbekannt oder Argument fehlt.",
            };
            assert_eq!(err, expect);
        }
        assert!(!state.lock().unwrap().closed);
        b.link.send_line("XYZ").unwrap();
        assert!(b.link.send_line("XYZ").is_err());
        assert_eq!(state.lock().unwrap().errors, 20);
    }
}

#[test]
fn new_user_questions() {
    // BPQ: nur der Name.
    let s = sim(MblKind::Bpq, FbbLang::En).new_user();
    let state = s.state();
    let mut b = Box_::open(s, MblKind::Bpq, FbbLang::En);
    let g = b.greeting();
    assert_eq!(parse_sid(g.lines().next().unwrap()).unwrap().name, "BPQ");
    assert_eq!(b.p.question(&g), Some(Question::Name), "{g}");
    let out = b.cmd("Mike");
    assert!(out.contains("Hello Mike."), "{out}");
    assert!(b.p.question(&out).is_none());
    assert_eq!(state.lock().unwrap().answers, vec!["Mike"]);

    // FBB (askinfo): vier Fragen in der Sprache der Box.
    for lang in [FbbLang::En, FbbLang::De] {
        let s = sim(MblKind::Fbb, lang).new_user();
        let state = s.state();
        let mut b = Box_::open(s, MblKind::Fbb, lang);
        let p = profile(MblKind::Fbb, lang);
        let q = |t: &str| p.question(t).is_some();
        let abort = AtomicBool::new(false);
        let mut d = Dialog::new(&mut b.link, &abort);
        let g = d.wait_quiet(&q, QUIET, IDLE).unwrap();
        assert_eq!(p.question(&g), Some(Question::Name), "{g}");
        // Leere Antwort: dieselbe Frage noch einmal.
        d.send("").unwrap();
        let t = d.wait_quiet(&q, QUIET, IDLE).unwrap();
        assert_eq!(p.question(&t), Some(Question::Name), "{t}");
        let mut asked = vec![];
        for answer in ["Mike", "Salzburg", "OE0BOX"] {
            d.send(answer).unwrap();
            let t = d.wait_quiet(&q, QUIET, IDLE).unwrap();
            asked.push(p.question(&t).unwrap());
        }
        assert_eq!(asked, vec![Question::Qth, Question::HomeBbs, Question::Zip]);
        d.send("-").unwrap();
        let out = d.wait_quiet(&at_prompt(&*p), QUIET, IDLE).unwrap();
        assert!(p.question(&out).is_none(), "{out}");
        assert_eq!(
            state.lock().unwrap().answers,
            vec!["Mike", "Salzburg", "OE0BOX", "-"]
        );
    }
}

#[test]
fn paging_waits_for_empty_line() {
    for (kind, lang) in variants() {
        let s = sim(kind, lang).paging(2);
        let state = s.state();
        let mut b = Box_::open(s, kind, lang);
        b.greeting();
        let out = b.cmd("L 1-");
        let nums: Vec<i64> =
            b.p.parse_list(strip_prompt(&out), today())
                .unwrap_or_else(|l| panic!("{l}\n{out}"))
                .iter()
                .map(|e| e.number)
                .collect();
        assert_eq!(nums, vec![13, 11, 10], "{out}");
        let out = b.cmd("R 10");
        let m = b.p.parse_read(&out, 10).expect(&out);
        assert_eq!(m.body, "Hallo Mike,\nzweite Zeile.\n\n73 de DL1ABC");
        let st = state.lock().unwrap();
        assert!(
            st.commands.iter().any(|c| c.is_empty()),
            "{:?}",
            st.commands
        );
    }
}

#[test]
fn paging_abort_returns_to_prompt() {
    let s = sim(MblKind::Bpq, FbbLang::En).paging(1);
    let mut b = Box_::open(s, MblKind::Bpq, FbbLang::En);
    b.greeting();
    // Ohne Dialog: die Pause bleibt unbeantwortet stehen.
    b.link.send_line("L 1-").unwrap();
    let out = drain(&mut b.link);
    assert!(
        out.ends_with("<A>bort, <R Msg(s)>, <CR> = Continue..>"),
        "{out}"
    );
    assert_eq!(
        b.p.paging(&out),
        Some("<A>bort, <R Msg(s)>, <CR> = Continue..>".len())
    );
    b.link.send_line("A").unwrap();
    let out = drain(&mut b.link);
    assert_eq!(out, "\nOutput aborted\nde OE0BOX>\n");
}

#[test]
fn fbb_lc_filter_shows_only_category() {
    for lang in [FbbLang::En, FbbLang::De] {
        let s = sim(MblKind::Fbb, lang).lc_filter("DX");
        let mut b = Box_::open(s, MblKind::Fbb, lang);
        b.greeting();
        let out = b.cmd("L 1-");
        assert_eq!(lc_filter(&out).as_deref(), Some("DX"), "{out}");
        let nums: Vec<i64> =
            b.p.parse_list(strip_prompt(&out), today())
                .unwrap()
                .iter()
                .map(|e| e.number)
                .collect();
        assert_eq!(nums, vec![13, 10], "{out}");
        let out = b.cmd("L 14-");
        assert_eq!(lc_filter(&out).as_deref(), Some("DX"), "{out}");
    }
}

#[test]
fn fbb_prompt_counts_channels() {
    let s = sim(MblKind::Fbb, FbbLang::En);
    let mut b = Box_::open(s, MblKind::Fbb, FbbLang::En);
    let last = |t: &str| {
        t.lines()
            .rev()
            .find(|l| !l.trim().is_empty())
            .unwrap()
            .to_string()
    };
    let first = last(&b.greeting());
    let mut prompts = vec![first.clone()];
    for _ in 0..4 {
        prompts.push(last(&b.cmd("")));
    }
    assert!(prompts.iter().any(|p| *p != first), "{prompts:?}");
    assert!(prompts.iter().all(|p| prompt_key(p) == prompt_key(&first)));
    assert_eq!(prompt_key(&first), "OE0BOX BBS (H for help) >");
}

#[test]
fn custom_prompt_replaces_default() {
    for (kind, lang) in variants() {
        let s = sim(kind, lang).custom_prompt("OE0BOX BBS>");
        let mut b = Box_::open(s, kind, lang);
        let g = b.greeting();
        assert!(g.trim_end().ends_with("\nOE0BOX BBS>"), "{g}");
        let out = b.cmd("L 13");
        assert!(out.trim_end().ends_with("\nOE0BOX BBS>"), "{out}");
    }
}

#[test]
fn bye_closes() {
    for (kind, lang) in variants() {
        let s = sim(kind, lang);
        let state = s.state();
        let mut b = Box_::open(s, kind, lang);
        b.greeting();
        b.link.send_line(super::super::mbl::CMD_BYE).unwrap();
        assert!(state.lock().unwrap().closed);
        let out = drain(&mut b.link);
        if kind == MblKind::Bpq {
            assert_eq!(out, "73 de OE0BOX\n");
        }
    }
}

#[test]
fn behind_node_needs_app_command() {
    let s = sim(MblKind::Bpq, FbbLang::En).behind_node("OE0NOD", "BBS");
    let state = s.state();
    let mut b = Box_::open(s, MblKind::Bpq, FbbLang::En);
    assert_eq!(b.link.recv(Duration::ZERO).unwrap(), None);
    let out = b.cmd_until("XX", &|t: &str| t.contains('}'));
    assert!(
        out.to_ascii_lowercase().contains("invalid command"),
        "{out}"
    );
    let out = b.cmd("bbs");
    let first = out.lines().next().unwrap();
    assert!(first.contains("Connected to BBS"), "{out}");
    assert!(out.lines().nth(1).and_then(parse_sid).is_some(), "{out}");
    assert_eq!(state.lock().unwrap().commands, vec!["XX", "bbs"]);
}

#[test]
fn bpq_drops_on_protocol_lines() {
    // BPQ trennt bei solchen Zeilen auch im Mailtext (Recherche §11).
    let s = sim(MblKind::Bpq, FbbLang::En);
    let state = s.state();
    let mut b = Box_::open(s, MblKind::Bpq, FbbLang::En);
    b.greeting();
    let p = profile(MblKind::Bpq, FbbLang::En);
    let tp = |t: &str| p.title_prompt(t);
    b.cmd_until("SP DL1ABC", &tp);
    let xp = |t: &str| p.text_prompt(t);
    b.cmd_until("Titel", &xp);
    b.link.send_line(" Invalid Command").unwrap();
    assert!(!state.lock().unwrap().closed);
    b.link.send_line("Invalid Command").unwrap();
    assert!(state.lock().unwrap().closed);
}

#[test]
fn silent_after_and_drop_after_bytes() {
    let s = sim(MblKind::Bpq, FbbLang::En).silent_after("R ");
    let state = s.state();
    let mut b = Box_::open(s, MblKind::Bpq, FbbLang::En);
    b.greeting();
    let abort = AtomicBool::new(false);
    let mut d = Dialog::new(&mut b.link, &abort);
    d.send("R 10").unwrap();
    let err = d
        .wait_quiet(&|_| false, QUIET, Duration::from_millis(100))
        .unwrap_err();
    assert!(matches!(err, RadioError::Timeout(_)), "{err:?}");
    assert_eq!(state.lock().unwrap().commands, vec!["R 10"]);

    let s = sim(MblKind::Fbb, FbbLang::En).drop_after_bytes(40);
    let mut b = Box_::open(s, MblKind::Fbb, FbbLang::En);
    let abort = AtomicBool::new(false);
    let mut d = Dialog::new(&mut b.link, &abort);
    let err = d.wait_quiet(&|_| false, QUIET, IDLE).unwrap_err();
    assert!(matches!(err, RadioError::Disconnected(_)), "{err:?}");
    assert_eq!(b.link.bytes().1, 40);
}

#[test]
fn output_arrives_in_small_chunks() {
    let mut l = sim(MblKind::Fbb, FbbLang::En).link();
    let mut n = 0;
    while let Ok(Some(t)) = l.recv(Duration::ZERO) {
        assert!(t.len() <= CHUNK, "{}", t.len());
        n += 1;
    }
    assert!(n > 1);
}
