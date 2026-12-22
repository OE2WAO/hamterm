//! Verteiler nach Boxtyp (`run_radio_sync_hooked` mit `opts.box_type`):
//! Erkennung an der ersten Box-Ausgabe, MBL- bzw. OpenBCM-Ablauf, Fehler
//! bei falschem oder unbekanntem Boxtyp.

use std::collections::VecDeque;
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use super::bcmsim::BcmSim;
use super::link::{BoxLink, RadioError};
use super::mbl::run::StationAnswers;
use super::mbl::{FbbLang, MblKind};
use super::mblsim::MblSim;
use super::run::*;
use crate::mail::sync::{SyncReport, SyncRoute};
use crate::settings::{BoxType, MailCharset};
use crate::store::mail::MailFolder;
use crate::store::Store;

const OWN: &str = "OE2WAO";
const BOX: &str = "OE0BOX";

fn timing() -> Timing {
    Timing {
        login: Duration::from_millis(400),
        command: Duration::from_secs(2),
        quit: Duration::from_millis(300),
        quiet: Duration::from_millis(30),
    }
}

fn opts(box_type: BoxType) -> RadioOptions {
    RadioOptions {
        own_call: OWN.into(),
        board_titles: 30,
        scope: RadioScope::Full,
        box_call: BOX.into(),
        box_type,
        station: StationAnswers {
            name: "Mike".into(),
            qth: "Salzburg".into(),
            home_bbs: BOX.into(),
        },
    }
}

fn now() -> i64 {
    chrono::Utc::now().timestamp_millis()
}

fn run_link(link: &mut dyn BoxLink, s: &Store, o: &RadioOptions) -> SyncReport {
    let abort = AtomicBool::new(false);
    run_radio_sync_hooked(link, s, o, now(), &abort, &|_| {}, &|_| {}, timing())
}

/// Leitung mit festen Stücken; danach Ruhe. Merkt gesendete Zeilen.
struct ScriptLink {
    chunks: VecDeque<String>,
    sent: Arc<Mutex<Vec<String>>>,
    closed: bool,
}

impl ScriptLink {
    fn new(chunks: &[&str]) -> (Self, Arc<Mutex<Vec<String>>>) {
        let sent = Arc::new(Mutex::new(Vec::new()));
        (
            ScriptLink {
                chunks: chunks.iter().map(|c| c.to_string()).collect(),
                sent: sent.clone(),
                closed: false,
            },
            sent,
        )
    }
}

impl BoxLink for ScriptLink {
    fn send_line(&mut self, line: &str) -> Result<(), RadioError> {
        self.sent.lock().unwrap().push(line.to_string());
        Ok(())
    }
    fn send_raw(&mut self, _: &[u8]) -> Result<(), RadioError> {
        Ok(())
    }
    fn recv(&mut self, wait: Duration) -> Result<Option<String>, RadioError> {
        if self.closed {
            return Err(RadioError::Disconnected("zu".into()));
        }
        match self.chunks.pop_front() {
            Some(c) => Ok(Some(c)),
            None => {
                std::thread::sleep(wait.min(Duration::from_millis(50)));
                Ok(None)
            }
        }
    }
    fn close(&mut self) {
        self.closed = true;
    }
    fn bytes(&self) -> (u64, u64) {
        (0, 0)
    }
    fn charset(&self) -> MailCharset {
        MailCharset::Latin1
    }
}

fn inbox(s: &Store) -> Vec<String> {
    s.mail_of(OWN)
        .list(MailFolder::Inbox, "", "", 100)
        .unwrap()
        .into_iter()
        .map(|m| m.subject)
        .collect()
}

#[test]
fn auto_with_bpq_runs_mbl_sync() {
    let s = Store::open_memory().unwrap();
    s.mail_of(OWN).queue("DL1ABC", "Hallo", "Text").unwrap();
    let sim = MblSim::new(MblKind::Bpq, OWN, BOX).personal(5, "DL1ABC", "Neu", "Hallo Mike");
    let st = sim.state();
    let mut link = sim.link();
    let rep = run_link(&mut link, &s, &opts(BoxType::Auto));
    assert_eq!(rep.errors, Vec::<String>::new());
    assert_eq!(rep.route, SyncRoute::Radio);
    assert_eq!(rep.box_info.as_deref(), Some("BPQMail 6.0.24.1"));
    assert_eq!(rep.new_personal, 1);
    assert_eq!(rep.sent, 1);
    assert_eq!(inbox(&s), vec!["Neu".to_string()]);
    let st = st.lock().unwrap();
    assert_eq!(st.sent.len(), 1);
    assert_eq!(st.commands.last().map(String::as_str), Some("B"));
    assert!(rep.finished_ms > 0);
}

#[test]
fn auto_with_fbb_in_both_languages() {
    for lang in [FbbLang::En, FbbLang::De] {
        let s = Store::open_memory().unwrap();
        let sim = MblSim::new(MblKind::Fbb, OWN, BOX).lang(lang).personal(
            5,
            "DL1ABC",
            "Neu",
            "Hallo Mike",
        );
        let mut link = sim.link();
        let rep = run_link(&mut link, &s, &opts(BoxType::Auto));
        assert_eq!(rep.errors, Vec::<String>::new(), "{lang:?}");
        assert_eq!(rep.box_info.as_deref(), Some("FBB 7.05f"));
        assert_eq!(rep.new_personal, 1, "{lang:?}");
    }
}

#[test]
fn fixed_fbb_runs_with_fbb() {
    let s = Store::open_memory().unwrap();
    let sim = MblSim::new(MblKind::Fbb, OWN, BOX).personal(5, "DL1ABC", "Neu", "Hallo");
    let mut link = sim.link();
    let rep = run_link(&mut link, &s, &opts(BoxType::Fbb));
    assert_eq!(rep.errors, Vec::<String>::new());
    assert_eq!(rep.new_personal, 1);
}

fn bcm_sim() -> BcmSim {
    BcmSim::new(OWN, BOX).personal(
        3,
        ')',
        "OE5ZYX",
        "29.11.26",
        "16:38",
        "Testnachricht",
        "Dies ist ein Test.",
        "TB[OE0BOX01Z",
    )
}

/// Automatisch mit einer OpenBCM-Box: derselbe Ablauf wie fest OpenBCM.
#[test]
fn auto_with_openbcm_matches_fixed_openbcm() {
    let mut results = Vec::new();
    for bt in [BoxType::OpenBcm, BoxType::Auto] {
        let s = Store::open_memory().unwrap();
        s.mail_of(OWN).queue("DL1ABC", "Hallo", "Text").unwrap();
        let sim = bcm_sim();
        let st = sim.state();
        let mut link = sim.link();
        let mut o = opts(bt);
        o.box_call = String::new();
        let rep = run_link(&mut link, &s, &o);
        assert_eq!(rep.errors, Vec::<String>::new(), "{bt:?}");
        assert_eq!(rep.box_info, None);
        let cmds = st.lock().unwrap().commands.clone();
        results.push((
            rep.new_personal,
            rep.sent,
            rep.new_board,
            rep.deleted,
            cmds,
            inbox(&s),
        ));
    }
    assert_eq!(results[0], results[1]);
    assert_eq!(results[0].0, 1);
    assert_eq!(results[0].1, 1);
}

#[test]
fn fixed_bpq_with_fbb_box_stops_with_bye() {
    let s = Store::open_memory().unwrap();
    s.mail_of(OWN).queue("DL1ABC", "Hallo", "Text").unwrap();
    let sim = MblSim::new(MblKind::Fbb, OWN, BOX).personal(5, "DL1ABC", "Neu", "Hallo");
    let st = sim.state();
    let mut link = sim.link();
    let rep = run_link(&mut link, &s, &opts(BoxType::Bpq));
    assert_eq!(
        rep.errors,
        vec!["Funk: Box meldet sich als FBB, eingestellt ist BPQMail".to_string()]
    );
    assert_eq!(st.lock().unwrap().commands, vec!["B".to_string()]);
    assert!(st.lock().unwrap().sent.is_empty());
    assert_eq!(rep.sent, 0);
    assert_eq!(
        s.mail_of(OWN)
            .list(MailFolder::Outbox, "", "", 10)
            .unwrap()
            .len(),
        1
    );
}

#[test]
fn fixed_fbb_with_bpq_box_stops_with_bye() {
    let s = Store::open_memory().unwrap();
    let sim = MblSim::new(MblKind::Bpq, OWN, BOX);
    let st = sim.state();
    let mut link = sim.link();
    let rep = run_link(&mut link, &s, &opts(BoxType::Fbb));
    assert_eq!(
        rep.errors,
        vec!["Funk: Box meldet sich als BPQMail, eingestellt ist FBB".to_string()]
    );
    assert_eq!(st.lock().unwrap().commands, vec!["B".to_string()]);
}

#[test]
fn fixed_bpq_with_openbcm_box_stops() {
    let s = Store::open_memory().unwrap();
    let sim = bcm_sim();
    let mut link = sim.link();
    let rep = run_link(&mut link, &s, &opts(BoxType::Bpq));
    assert_eq!(
        rep.errors,
        vec!["Funk: Box meldet sich als OpenBCM, eingestellt ist BPQMail".to_string()]
    );
    assert!(inbox(&s).is_empty());
}

#[test]
fn fixed_bpq_without_sid_stops() {
    let s = Store::open_memory().unwrap();
    let (mut link, sent) = ScriptLink::new(&["Willkommen am Knoten\n"]);
    let rep = run_link(&mut link, &s, &opts(BoxType::Bpq));
    assert_eq!(
        rep.errors,
        vec![
            "Funk: Box meldet sich ohne Kennung („Willkommen am Knoten“), eingestellt ist BPQMail"
                .to_string()
        ]
    );
    assert_eq!(*sent.lock().unwrap(), vec!["B".to_string()]);
}

#[test]
fn auto_with_unknown_box_is_reported() {
    let s = Store::open_memory().unwrap();
    let (mut link, sent) = ScriptLink::new(&["\nWelcome to XYZ mail\nPlease wait"]);
    let rep = run_link(&mut link, &s, &opts(BoxType::Auto));
    assert_eq!(
        rep.errors,
        vec!["Funk: Boxtyp nicht erkannt: Welcome to XYZ mail".to_string()]
    );
    assert_eq!(*sent.lock().unwrap(), vec!["B".to_string()]);
    assert_eq!(rep.route, SyncRoute::Radio);
}

#[test]
fn auto_with_silent_box_is_reported() {
    let s = Store::open_memory().unwrap();
    let (mut link, sent) = ScriptLink::new(&[]);
    let rep = run_link(&mut link, &s, &opts(BoxType::Auto));
    assert_eq!(
        rep.errors,
        vec!["Funk: Boxtyp nicht erkannt: keine Antwort".to_string()]
    );
    assert_eq!(*sent.lock().unwrap(), vec!["B".to_string()]);
}

#[test]
fn auto_with_foreign_sid_is_reported() {
    let s = Store::open_memory().unwrap();
    let (mut link, sent) = ScriptLink::new(&["[JNOS-2.0m-B$]\nJNOS mailbox\n>\n"]);
    let rep = run_link(&mut link, &s, &opts(BoxType::Auto));
    assert_eq!(
        rep.errors,
        vec!["Funk: Boxtyp nicht erkannt: [JNOS-2.0m-B$]".to_string()]
    );
    assert_eq!(*sent.lock().unwrap(), vec!["B".to_string()]);
}

#[test]
fn fbb_in_french_is_refused() {
    for bt in [BoxType::Auto, BoxType::Fbb] {
        let s = Store::open_memory().unwrap();
        let (mut link, sent) = ScriptLink::new(&[
            "[FBB-7.05f-AB1FHMR$]\n\nBonjour Mike, Bienvenue a Salzburg.\n",
            "Tapez ? <CR> pour avoir de l'aide.\n\n1:OE0BOX (A,B,C,D,F,?) >\n",
        ]);
        let rep = run_link(&mut link, &s, &opts(bt));
        assert_eq!(
            rep.errors,
            vec![
                "Funk: FBB antwortet in einer nicht unterstützten Sprache; in der Box mit OL \
                 Englisch oder Deutsch wählen"
                    .to_string()
            ],
            "{bt:?}"
        );
        assert_eq!(*sent.lock().unwrap(), vec!["B".to_string()], "{bt:?}");
    }
}

#[test]
fn mbl_needs_box_call() {
    let s = Store::open_memory().unwrap();
    let sim = MblSim::new(MblKind::Bpq, OWN, BOX);
    let st = sim.state();
    let mut link = sim.link();
    let mut o = opts(BoxType::Auto);
    o.box_call = " ".into();
    let rep = run_link(&mut link, &s, &o);
    assert_eq!(rep.errors, vec!["Funk: Box-Rufzeichen fehlt".to_string()]);
    assert_eq!(st.lock().unwrap().commands, vec!["B".to_string()]);
}

/// Die Box liegt hinter einem Knoten (`OE0NOD, !BBS`): Knotenmeldung vor
/// der SID stört die Erkennung nicht.
#[test]
fn auto_detects_sid_after_node_line() {
    let s = Store::open_memory().unwrap();
    let sim = MblSim::new(MblKind::Bpq, OWN, BOX).personal(5, "DL1ABC", "Neu", "Hallo");
    let mut link = sim.link();
    // Knotenmeldung vor der Begrüßung der Box.
    let mut wrapped =
        super::detect::ReplayLink::new(&mut link, "OE0NOD} Connected to BBS\n".into());
    let rep = run_link(&mut wrapped, &s, &opts(BoxType::Auto));
    assert_eq!(rep.errors, Vec::<String>::new());
    assert_eq!(rep.new_personal, 1);
}

// ------------------------------------------------------------ Nachbesserung

#[test]
fn detection_failure_is_flagged() {
    let s = Store::open_memory().unwrap();
    let (mut link, _) = ScriptLink::new(&["Welcome\n"]);
    let rep = run_link(&mut link, &s, &opts(BoxType::Auto));
    assert!(rep.radio_detect_failed);
    let sim = MblSim::new(MblKind::Fbb, OWN, BOX);
    let mut link = sim.link();
    let rep = run_link(&mut link, &s, &opts(BoxType::Bpq));
    assert!(rep.radio_detect_failed);
    // Erfolgreicher Lauf: kein Erkennungsfehler.
    let sim = MblSim::new(MblKind::Bpq, OWN, BOX);
    let mut link = sim.link();
    let rep = run_link(
        &mut link,
        &Store::open_memory().unwrap(),
        &opts(BoxType::Auto),
    );
    assert!(!rep.radio_detect_failed);
}

#[test]
fn fixed_type_with_silent_box() {
    for (bt, name) in [(BoxType::Bpq, "BPQMail"), (BoxType::Fbb, "FBB")] {
        let s = Store::open_memory().unwrap();
        let (mut link, sent) = ScriptLink::new(&[]);
        let rep = run_link(&mut link, &s, &opts(bt));
        assert_eq!(
            rep.errors,
            vec![format!(
                "Funk: Box antwortet nicht (eingestellt ist {name})"
            )]
        );
        assert_eq!(*sent.lock().unwrap(), vec!["B".to_string()]);
    }
}

/// Offene Frage beim ersten Besuch: kein `B` (wäre die Antwort und
/// änderte das Konto), die Leitung wird nur getrennt.
#[test]
fn no_bye_into_open_first_visit_question() {
    let s = Store::open_memory().unwrap();
    let sim = MblSim::new(MblKind::Fbb, OWN, BOX).new_user();
    let st = sim.state();
    let mut link = sim.link();
    let rep = run_link(&mut link, &s, &opts(BoxType::Bpq));
    assert_eq!(
        rep.errors,
        vec!["Funk: Box meldet sich als FBB, eingestellt ist BPQMail".to_string()]
    );
    let st = st.lock().unwrap();
    assert!(st.commands.is_empty(), "{:?}", st.commands);
    assert!(st.answers.is_empty(), "{:?}", st.answers);
    assert!(st.closed);
    drop(st);
    // BPQ fragt nach dem Namen (Prompt `>` in eigener Zeile).
    let sim = MblSim::new(MblKind::Bpq, OWN, BOX).new_user();
    let st = sim.state();
    let mut link = sim.link();
    let rep = run_link(&mut link, &s, &opts(BoxType::Fbb));
    assert_eq!(rep.errors.len(), 1, "{:?}", rep.errors);
    let st = st.lock().unwrap();
    assert!(st.commands.is_empty() && st.answers.is_empty(), "{st:?}");
    assert!(st.closed);
}

#[test]
fn no_bye_after_french_first_visit_question() {
    let s = Store::open_memory().unwrap();
    let (mut link, sent) = ScriptLink::new(&[
        "[FBB-7.05f-AB1FHMR$]\n\nBonjour, ceci est votre premiere connexion sur cette messagerie.\n",
        "Quel est votre prenom ?",
    ]);
    let rep = run_link(&mut link, &s, &opts(BoxType::Auto));
    assert_eq!(rep.errors.len(), 1, "{:?}", rep.errors);
    assert!(rep.errors[0].contains("nicht unterstützten Sprache"));
    assert!(
        sent.lock().unwrap().is_empty(),
        "{:?}",
        sent.lock().unwrap()
    );
    assert!(link.closed);
}

/// Gibt zuerst `first`, danach bei jedem Abruf (nach 20 ms) eine Bakenzeile;
/// ab dem `abort_at`-ten Abruf setzt sie `abort`.
struct ChattyLink {
    first: Option<String>,
    calls: usize,
    abort_at: usize,
    abort: Arc<AtomicBool>,
    sent: Arc<Mutex<Vec<String>>>,
}

impl BoxLink for ChattyLink {
    fn send_line(&mut self, line: &str) -> Result<(), RadioError> {
        self.sent.lock().unwrap().push(line.to_string());
        Ok(())
    }
    fn send_raw(&mut self, _: &[u8]) -> Result<(), RadioError> {
        Ok(())
    }
    fn recv(&mut self, _: Duration) -> Result<Option<String>, RadioError> {
        if let Some(f) = self.first.take() {
            return Ok(Some(f));
        }
        self.calls += 1;
        if self.calls >= self.abort_at {
            self.abort.store(true, std::sync::atomic::Ordering::Relaxed);
        }
        std::thread::sleep(Duration::from_millis(20));
        Ok(Some("OE0NOD Bake\n".into()))
    }
    fn close(&mut self) {}
    fn bytes(&self) -> (u64, u64) {
        (0, 0)
    }
    fn charset(&self) -> MailCharset {
        MailCharset::Latin1
    }
}

/// Abbruch beim Weiterlesen nach einem Erkennungsfehler: kein `B`.
#[test]
fn abort_during_settle_sends_no_bye() {
    let s = Store::open_memory().unwrap();
    let abort = Arc::new(AtomicBool::new(false));
    let sent = Arc::new(Mutex::new(Vec::new()));
    let mut link = ChattyLink {
        first: Some("[FBB-7.05f-AB1FHMR$]\n".into()),
        calls: 0,
        abort_at: 3,
        abort: abort.clone(),
        sent: sent.clone(),
    };
    let rep = run_radio_sync_hooked(
        &mut link,
        &s,
        &opts(BoxType::Bpq),
        now(),
        &abort,
        &|_| {},
        &|_| {},
        timing(),
    );
    assert!(
        sent.lock().unwrap().is_empty(),
        "{:?}",
        sent.lock().unwrap()
    );
    assert_eq!(
        rep.errors,
        vec![
            "Funk: Box meldet sich als FBB, eingestellt ist BPQMail".to_string(),
            "Funk: Abgebrochen".to_string()
        ]
    );
}

/// Ständig sendende Gegenstelle nach einem Erkennungsfehler: der Lauf endet
/// trotzdem (Frist `login`), mit `B`.
#[test]
fn chatty_link_after_detection_failure_ends() {
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let s = Store::open_memory().unwrap();
        let sent = Arc::new(Mutex::new(Vec::new()));
        let mut link = ChattyLink {
            first: Some("[FBB-7.05f-AB1FHMR$]\n".into()),
            calls: 0,
            abort_at: usize::MAX,
            abort: Arc::new(AtomicBool::new(false)),
            sent: sent.clone(),
        };
        let rep = run_link(&mut link, &s, &opts(BoxType::Bpq));
        let _ = tx.send((rep, sent.lock().unwrap().clone()));
    });
    let (rep, sent) = rx
        .recv_timeout(Duration::from_secs(5))
        .expect("Lauf endet nicht");
    assert_eq!(rep.errors.len(), 1, "{:?}", rep.errors);
    assert_eq!(sent, vec!["B".to_string()]);
}

/// Fest OpenBCM, aber die Box meldet sich mit BPQ- bzw. FBB-SID (z. B.
/// alte Einstellung nach dem Update): sofort aufhören, nichts senden –
/// `Q` ginge sonst als Name in die Frage des ersten Besuchs.
#[test]
fn fixed_openbcm_with_mbl_box_stops_silently() {
    for (kind, name) in [(MblKind::Bpq, "BPQMail"), (MblKind::Fbb, "FBB")] {
        let s = Store::open_memory().unwrap();
        s.mail_of(OWN).queue("DL1ABC", "Hallo", "Text").unwrap();
        let sim = MblSim::new(kind, OWN, BOX).new_user();
        let st = sim.state();
        let mut link = sim.link();
        let abort = AtomicBool::new(false);
        let t = Timing {
            login: Duration::from_secs(20),
            ..timing()
        };
        let t0 = std::time::Instant::now();
        let rep = run_radio_sync_hooked(
            &mut link,
            &s,
            &opts(BoxType::OpenBcm),
            now(),
            &abort,
            &|_| {},
            &|_| {},
            t,
        );
        assert!(t0.elapsed() < Duration::from_secs(5), "{:?}", t0.elapsed());
        assert_eq!(
            rep.errors,
            vec![format!(
                "Funk: Box meldet sich als {name}, eingestellt ist OpenBCM"
            )]
        );
        assert!(rep.radio_detect_failed);
        assert_eq!(rep.sent, 0);
        let st = st.lock().unwrap();
        assert!(st.commands.is_empty(), "{:?}", st.commands);
        assert!(st.answers.is_empty(), "{:?}", st.answers);
        assert!(st.closed);
    }
}

/// FBB mit Umbruch-Aufforderung schon bei der Anmeldung (viele neue
/// Mails): die Erkennung wartet nicht bis zur Anmeldefrist, der Lauf
/// beantwortet den Umbruch danach.
#[test]
fn fbb_paging_at_login_does_not_stall_detection() {
    for lang in [FbbLang::En, FbbLang::De] {
        let s = Store::open_memory().unwrap();
        let sim = MblSim::new(MblKind::Fbb, OWN, BOX)
            .lang(lang)
            .paging_at_login()
            .personal(5, "DL1ABC", "Neu", "Hallo Mike");
        let mut link = sim.link();
        let abort = AtomicBool::new(false);
        let t = Timing {
            login: Duration::from_secs(5),
            ..timing()
        };
        let t0 = std::time::Instant::now();
        let rep = run_radio_sync_hooked(
            &mut link,
            &s,
            &opts(BoxType::Auto),
            now(),
            &abort,
            &|_| {},
            &|_| {},
            t,
        );
        assert!(
            t0.elapsed() < Duration::from_secs(3),
            "{lang:?} {:?}",
            t0.elapsed()
        );
        assert_eq!(rep.errors, Vec::<String>::new(), "{lang:?}");
        assert_eq!(rep.new_personal, 1, "{lang:?}");
    }
}
