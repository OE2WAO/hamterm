//! Dateiübertragung je Sitzung: gemeinsamer Rahmen für alle Verfahren.
//!
//! Höchstens eine Übertragung je Sitzung (`Session::xfer`). AutoBIN
//! (`autobin.rs`) läuft wie bisher über eigene Varianten `Xfer::Rx`/`Tx`;
//! weitere Verfahren (DIDADIT, YAPP) sind je ein Zustandsautomat
//! (`Machine`) in `Xfer::Proto`. Die Engine verdrahtet die Automaten an
//! genau einer Stelle: Empfangsstrom (`rx_stream`), Zustellungen
//! (`xfer_delivered`), Fristen (`tick_xfer`), Abbruch, Verbindungsende und
//! Sendesperre. Ein Automat sagt mit `Step`, was zu senden ist und ob die
//! Übertragung endet; danach schluckt `Xfer::Skip` bei Bedarf nachlaufende
//! Binärdaten (`Drain`), damit davon nichts im Terminal erscheint.
//!
//! Binärdaten laufen nie durch die Zeilenerkennung oder die //COMP-Erkennung.

use std::collections::VecDeque;
use std::path::{Path, PathBuf};

use hamterm_ax25::LinkState;
use hamterm_transport::PortId;
use serde::{Deserialize, Serialize};

use super::state::Engine;
use super::{CommandReply, Event, SessionId};
use crate::transfer::didadit::{BlockReader, BlockType, FEND};
use crate::transfer::files;

mod autobin;
mod didadit;
mod tap7;
mod yapp;

pub(super) use autobin::LineScan;
use autobin::{RxXfer, TxXfer};
pub(super) use tap7::Tap7;

/// Größte Datei in beide Richtungen (10 MB).
pub const MAX_FILE_BYTES: u64 = 10 * 1024 * 1024;
/// Größte Sendedatei (bei ZIP: Original und gepackte Datei).
pub const MAX_SEND_BYTES: u64 = MAX_FILE_BYTES;
/// Höchste angekündigte Länge beim Empfang; größer → Ablehnung (auch Schutz
/// vor vollgeschriebener Platte durch eine falsche Ankündigung).
pub const MAX_RECEIVE_BYTES: u64 = MAX_FILE_BYTES;
/// Wartezeit auf eine Antwort bzw. auf weitere Daten beim Empfang (ms).
pub const TRANSFER_TIMEOUT_MS: u64 = 120_000;
/// Fortschritt höchstens so oft (ms); Anfang und Ende immer.
const PROGRESS_MS: u64 = 500;
/// Ab dieser Größe meldet der Monitor das Lesen/Packen vor dem Senden.
const SLOW_READ_BYTES: u64 = 1024 * 1024;
/// Unbestätigte Bytes beim Senden (Fenster aller Verfahren).
pub(super) const WINDOW_BYTES: usize = 4096;

/// Meldung bei `Send` während einer Übertragung, die das Senden sperrt.
pub(super) const MSG_TX_BUSY: &str = "Dateiübertragung läuft";

/// Grund beim Zurücksetzen des 7plus-Abzweigs, wenn eine Übertragung beginnt.
pub(super) const MSG_TAP_XFER: &str = "Dateiübertragung beginnt";

/// YAPP-Sendeanfrage (SI): als eigener Frame Auslöser für den Empfang.
const YAPP_SI: [u8; 2] = [0x05, 0x01];

/// Frame, der den YAPP-Empfang auslöst: genau SI, davor höchstens
/// Zeilenenden (OpenBCM-Fileserver schickt bei `YGET` ein LF mit).
fn is_yapp_si_frame(data: &[u8]) -> bool {
    data.strip_suffix(&YAPP_SI)
        .is_some_and(|prefix| prefix.iter().all(|&b| b == b'\r' || b == b'\n'))
}

/// Kompression beim Senden (Spec 2.9). JSON: `"none"`, `"zip"`, `"huffman"`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TxCompression {
    #[default]
    None,
    /// Datei vorher als `<Name>.zip` packen.
    Zip,
    /// //COMP für die Dauer der Übertragung einschalten.
    Huffman,
}

/// Übertragungsverfahren. JSON: `"autobin"`, `"didadit"`, `"yapp"`, `"7plus"`,
/// `"hamterm"`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum TransferProtocol {
    #[default]
    #[serde(rename = "autobin")]
    AutoBin,
    #[serde(rename = "didadit")]
    Didadit,
    #[serde(rename = "yapp")]
    Yapp,
    /// Nur Etikett: 7plus ist keine Sitzungsübertragung (eigenes Ereignis).
    #[serde(rename = "7plus")]
    SevenPlus,
    /// Datei-Kanal im hamterm-Modus (lebt im Modus, nicht in `Session::xfer`).
    #[serde(rename = "hamterm")]
    Hamterm,
}

impl TransferProtocol {
    /// Name in Meldungen und im Monitor.
    pub fn label(self) -> &'static str {
        match self {
            TransferProtocol::AutoBin => "AutoBIN",
            TransferProtocol::Didadit => "DIDADIT",
            TransferProtocol::Yapp => "YAPP",
            TransferProtocol::SevenPlus => "7plus",
            TransferProtocol::Hamterm => "hamterm",
        }
    }
}

/// Richtung einer Übertragung. JSON: `"rx"`, `"tx"`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TransferDirection {
    Rx,
    Tx,
}

/// Zustand einer Übertragung. JSON: `"waiting"`, `"running"`, `"done"`,
/// `"failed"`, `"aborted"`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TransferState {
    /// Senden: Anfrage gesendet, Warten auf die Zusage. Empfang: Zusage
    /// gesendet, Warten auf die ersten Daten.
    Waiting,
    Running,
    /// Fertig; beim Empfang mit `crc_ok` (bei falscher Prüfsumme bleibt die Datei).
    Done,
    Failed,
    /// Durch `AbortTransfer` abgebrochen.
    Aborted,
}

/// Stand einer Übertragung (`Event::Transfer`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TransferInfo {
    #[serde(default)]
    pub protocol: TransferProtocol,
    pub direction: TransferDirection,
    /// Empfang: gespeicherter Dateiname; Senden: Name in der Kopfzeile.
    pub name: String,
    /// Empfang: Zielpfad (ohne `.part`); Senden: gewählte Datei.
    pub path: String,
    /// Angekündigte bzw. gesendete Länge in Bytes.
    pub size: u64,
    /// Empfangene bzw. bestätigte Bytes.
    pub done: u64,
    pub state: TransferState,
    /// Empfang: Prüfsumme geprüft (`None` = keine Prüfsumme bzw. Senden).
    pub crc_ok: Option<bool>,
    /// Hinweis bzw. Fehlergrund (Deutsch).
    pub message: Option<String>,
    /// Teildatei bleibt liegen und kann fortgesetzt werden (DIDADIT, YAPP).
    #[serde(default)]
    pub resumable: bool,
    /// Empfang ohne Erfolg (hamterm, JPEG): Pfad des abgelegten
    /// unvollständigen Bildes (fehlt im JSON ohne Wert).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub incomplete: Option<String>,
}

// --- Rahmen für Zustandsautomaten ---

/// Ausgabe eines Automaten.
pub(super) enum Out {
    /// Textzeile (Zeichensatz des Ports), Zustellung wird nicht gemeldet.
    Text(String),
    /// Rohbytes über `link_send` (eigener Aufruf je `Out`); die Sende-Id
    /// bekommt der Automat über `Machine::bound`.
    Raw(Vec<u8>),
}

/// Nach dem Ende nachlaufende Binärdaten schlucken: höchstens `budget`
/// Bytes, bis `quiet_ms` lang nichts mehr kam. `block_end`: Endet das
/// Budget mitten in einem DIDADIT-Block (`C0 … C0`), wird noch bis zu
/// dessen schließendem FEND geschluckt (höchstens `BLOCK_TAIL_MAX` Bytes).
/// `until_end`: Ein gültiger DIDADIT-Block ERR oder ABORT der Gegenstelle
/// beendet das Schlucken sofort, was danach kommt, ist wieder Text
/// (OpenBCM sendet nach einem ABORT erst die ganze Datei, dann FIN, ERR
/// und den Prompt).
pub(super) struct Drain {
    pub budget: u64,
    pub quiet_ms: u64,
    pub block_end: bool,
    pub until_end: bool,
}

/// Höchstens so viele Bytes nach dem Budget bis zum Blockende (Blockgrenze
/// beim Lesen).
const BLOCK_TAIL_MAX: u64 = 16 * 1024;

/// Schluckt den Anfang von `data` (`Xfer::Skip`): erst `remaining` Bytes,
/// danach mit `tail` noch bis zum FEND, das einen offenen Block schließt.
/// Liefert (verbrauchte Bytes, Schlucken beendet).
pub(super) fn skip_bytes(
    remaining: &mut u64,
    tail: &mut Option<BlockTail>,
    data: &[u8],
) -> (usize, bool) {
    let mut n = 0;
    for &b in data {
        if *remaining > 0 {
            *remaining -= 1;
        } else if let Some(t) = tail.as_mut().filter(|t| t.open && t.left > 0) {
            t.left -= 1;
        } else {
            break;
        }
        n += 1;
        if let Some(t) = tail.as_mut() {
            if b == FEND {
                t.open = !t.open;
            }
        }
    }
    let more_tail = tail.is_some_and(|t| t.open && t.left > 0);
    (n, *remaining == 0 && !more_tail)
}

/// Länge des Anfangs von `data` bis einschließlich eines gültigen ERR- oder
/// ABORT-Blocks (`Drain::until_end`); `None` = keiner darin.
pub(super) fn end_block_len(reader: &mut BlockReader, data: &[u8]) -> Option<usize> {
    let mut at = 0;
    while at < data.len() {
        let (n, block) = reader.feed_one(&data[at..]);
        at += n;
        if block.is_some_and(|b| b.typ == BlockType::Err as u16 || b.typ == BlockType::Abort as u16)
        {
            return Some(at);
        }
    }
    None
}

/// Blockende-Verfolgung beim Schlucken (`Drain::block_end`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct BlockTail {
    /// Ein FEND hat einen Block geöffnet, der noch nicht geschlossen ist.
    pub open: bool,
    /// Noch erlaubte Bytes nach dem Budget.
    pub left: u64,
}

/// Ergebnis eines Automaten-Aufrufs.
#[derive(Default)]
pub(super) struct Step {
    /// In dieser Reihenfolge senden.
    pub out: Vec<Out>,
    /// `Event::Transfer` mit dem aktuellen Stand melden.
    pub emit: bool,
    /// Übertragung endet mit Zustand und Meldung (wird immer gemeldet).
    pub end: Option<(TransferState, Option<String>)>,
    /// Nach `end`: nachlaufende Bytes schlucken.
    pub drain: Option<Drain>,
    /// Mit `end`: Die Übertragung kam nie zustande (z. B. `#DIDADIT#` ohne
    /// INFO-Block). Still enden (kein `Event::Transfer`, nur Debug-Zeile)
    /// und diese zurückgehaltenen Bytes als Text ausgeben.
    pub release: Option<Vec<u8>>,
}

/// Zustandsautomat eines Übertragungsverfahrens. Zeit (`now`, ms der
/// Engine) kommt als Parameter, damit er ohne Engine testbar ist.
///
/// Jede über `bound` gemeldete Sende-Id muss der Automat in `on_delivered`
/// mit `Some` beanspruchen oder beim Ende in `pending_ids` liefern, sonst
/// erhielte die Oberfläche eine fremde Zustellmeldung.
pub(super) trait Machine: Send {
    fn info(&self) -> &TransferInfo;
    /// Nächste Frist (`on_tick`), `None` = keine.
    fn deadline(&self) -> Option<u64>;
    /// Empfangsbytes gehören dem Automaten (nicht dem Text).
    fn binary_rx(&self) -> bool;
    /// Text-Senden ist gesperrt (Senden und aktive Empfänge).
    fn blocks_send(&self) -> bool;
    /// Textmodus (`binary_rx` falsch): `Some((n, step))` = die ersten `n`
    /// Bytes bleiben Text, der Rest geht an `on_bytes`; `None` = alles Text.
    fn on_text(&mut self, _now: u64, _data: &[u8]) -> Option<(usize, Step)> {
        None
    }
    /// Empfangsbytes; liefert die Zahl verbrauchter Bytes (der Rest ist
    /// wieder Text, wenn der Automat endet bzw. `binary_rx` falsch wird).
    fn on_bytes(&mut self, now: u64, data: &[u8]) -> (usize, Step);
    /// Sende-Id des zuletzt ausgeführten `Out::Raw`.
    fn bound(&mut self, sid: u64);
    /// Zustellung `sid`; `None` = Id gehört nicht zu diesem Automaten.
    fn on_delivered(&mut self, now: u64, sid: u64) -> Option<Step>;
    /// Frist abgelaufen. Liefert der Automat einen Schritt ohne `end`, muss
    /// er `deadline()` weiterschieben (sonst feuert die Frist bei jedem Takt).
    fn on_tick(&mut self, now: u64) -> Step;
    /// `Command::AbortTransfer`.
    fn on_abort(&mut self, now: u64) -> Step;
    /// Verbindung weg bzw. Programmende: Teildatei bleibt oder geht je
    /// nach Verfahren. Ausgaben werden nicht mehr gesendet.
    fn on_close(&mut self, why: &str) -> Step;
    /// Unbestätigte Sende-Ids (beim Ende; deren Zustellung wird verschluckt).
    fn pending_ids(&mut self) -> Vec<u64>;
    /// //COMP wurde für die Übertragung eingeschaltet (liefert und löscht
    /// die Angabe): nach dem Ende `//COMP 0` senden.
    fn comp_by_us(&mut self) -> bool;
}

/// Sendefenster: höchstens `max_bytes` unbestätigte Bytes. Erst übergebene
/// Stücke (`queue`) bekommen mit `bind` ihre Sende-Id; Zustellungen kommen
/// in Reihenfolge, ältere gelten mit.
pub(super) struct Window {
    unbound: VecDeque<usize>,
    inflight: VecDeque<(u64, usize)>,
    max_bytes: usize,
}

impl Window {
    pub fn new(max_bytes: usize) -> Self {
        Window {
            unbound: VecDeque::new(),
            inflight: VecDeque::new(),
            max_bytes,
        }
    }

    fn used(&self) -> usize {
        self.unbound.iter().sum::<usize>() + self.inflight.iter().map(|(_, l)| l).sum::<usize>()
    }

    /// Noch Platz für ein weiteres Stück.
    pub fn has_room(&self) -> bool {
        self.used() < self.max_bytes
    }

    /// Stück mit `len` Bytes übergeben (Id folgt mit `bind`).
    pub fn queue(&mut self, len: usize) {
        self.unbound.push_back(len);
    }

    /// Sende-Id des ältesten Stücks ohne Id.
    pub fn bind(&mut self, sid: u64) {
        if let Some(len) = self.unbound.pop_front() {
            self.inflight.push_back((sid, len));
        }
    }

    /// Zustellung `sid`: bestätigte Bytes (samt älterer Stücke), `None` =
    /// unbekannte Id.
    pub fn ack(&mut self, sid: u64) -> Option<usize> {
        let i = self.inflight.iter().position(|(s, _)| *s == sid)?;
        Some(self.inflight.drain(..=i).map(|(_, l)| l).sum())
    }

    /// Alle unbestätigten Ids (Fenster danach leer).
    pub fn drain_ids(&mut self) -> Vec<u64> {
        self.unbound.clear();
        self.inflight.drain(..).map(|(s, _)| s).collect()
    }
}

/// Taktgeber für Fortschrittsmeldungen: erster Aufruf ja, danach
/// höchstens alle 500 ms.
#[derive(Default)]
pub(super) struct Progress {
    last_ms: Option<u64>,
}

impl Progress {
    pub fn due(&mut self, now: u64) -> bool {
        match self.last_ms {
            Some(t) if now.saturating_sub(t) < PROGRESS_MS => false,
            _ => {
                self.last_ms = Some(now);
                true
            }
        }
    }
}

/// Gemeinsam vorbereitete Sendedatei (`Engine::prepare_tx`).
pub(super) struct TxPrep {
    /// Gewählte Datei (Meldungen).
    pub path: PathBuf,
    /// Name für die Gegenstelle (ohne Pfad, sicher; bei ZIP `x.zip`).
    pub name: String,
    pub data: Vec<u8>,
    /// Angaben zur gewählten Datei (Änderungszeit).
    pub meta: std::fs::Metadata,
    pub compression: TxCompression,
    /// //COMP wurde für die Übertragung eingeschaltet.
    pub comp_by_us: bool,
    /// Eigener Temp-Ordner mit dem ZIP (beim Freigeben gelöscht).
    pub temp: Option<tempfile::TempDir>,
    pub port: PortId,
}

/// Übertragung einer Sitzung (höchstens eine).
pub(super) enum Xfer {
    Rx(Box<RxXfer>),
    Tx(Box<TxXfer>),
    /// Empfang beendet, Binärdaten laufen nach: höchstens `remaining`
    /// Bytes still verschlucken; nach `quiet_ms` ohne Bytes (Frist
    /// `deadline`) ist wieder alles Text.
    Skip {
        remaining: u64,
        deadline: u64,
        quiet_ms: u64,
        /// Nach dem Budget noch bis zum Blockende (`Drain::block_end`).
        tail: Option<BlockTail>,
        /// Endblock-Erkennung (`Drain::until_end`).
        end: Option<Box<BlockReader>>,
        /// Mit `end` und nach AutoBIN: empfangene AX.25-Frames der Verbindung
        /// beim letzten Stand. Kam seitdem ein Frame (Abfrage, Wiederholung), läuft die
        /// Übertragung der Gegenstelle noch: die Frist beginnt neu.
        frames: Option<u32>,
    },
    /// Zustandsautomat (DIDADIT, YAPP).
    Proto(Box<dyn Machine>),
}

impl Xfer {
    /// Empfangene Bytes gehören (noch) nicht dem Text.
    pub(super) fn binary_rx(&self) -> bool {
        match self {
            Xfer::Rx(_) | Xfer::Skip { .. } => true,
            Xfer::Tx(_) => false,
            Xfer::Proto(m) => m.binary_rx(),
        }
    }

    pub(super) fn deadline(&self) -> Option<u64> {
        match self {
            Xfer::Rx(r) => Some(r.deadline()),
            Xfer::Skip { deadline, .. } => Some(*deadline),
            Xfer::Tx(t) => t.deadline(),
            Xfer::Proto(m) => m.deadline(),
        }
    }

    /// Text-Senden ist gesperrt (AutoBIN: nur beim Senden).
    pub(super) fn blocks_send(&self) -> bool {
        match self {
            Xfer::Tx(_) => true,
            Xfer::Rx(_) | Xfer::Skip { .. } => false,
            Xfer::Proto(m) => m.blocks_send(),
        }
    }
}

/// Art einer Übertragung (ohne Inhalt, für Verzweigungen ohne Leihe).
#[derive(Clone, Copy)]
enum Kind {
    Rx,
    Tx,
    Skip,
    Proto,
}

impl Kind {
    fn of(x: &Xfer) -> Kind {
        match x {
            Xfer::Rx(_) => Kind::Rx,
            Xfer::Tx(_) => Kind::Tx,
            Xfer::Skip { .. } => Kind::Skip,
            Xfer::Proto(_) => Kind::Proto,
        }
    }
}

/// Zeile `#DIDADIT#` (Leerraum außen und Groß/klein egal).
fn is_didadit_line(line: &[u8]) -> bool {
    line.trim_ascii().eq_ignore_ascii_case(b"#DIDADIT#")
}

impl Engine {
    pub(super) fn xfer_timeout(&self) -> u64 {
        self.transfer_timeout_ms.unwrap_or(TRANSFER_TIMEOUT_MS)
    }

    pub(super) fn emit_transfer(&self, id: SessionId, info: &TransferInfo) {
        self.emit(Event::Transfer {
            id,
            transfer: info.clone(),
        });
    }

    fn proto_mut(&mut self, id: SessionId) -> Option<&mut Box<dyn Machine>> {
        match self.sessions.get_mut(&id).and_then(|s| s.xfer.as_mut()) {
            Some(Xfer::Proto(m)) => Some(m),
            _ => None,
        }
    }

    // --- Empfangsstrom ---

    /// Verarbeitet entpackte Empfangsbytes eines Frames: Text an den
    /// Dekoder, Zeilen an die Erkennung (Kopfzeile, Antworten),
    /// Binärdaten an die laufende Übertragung.
    pub(super) fn rx_stream(&mut self, id: SessionId, data: &[u8]) {
        let receive = self.settings.transfer.autobin_receive;
        if receive
            && is_yapp_si_frame(data)
            && self.sessions.get(&id).is_some_and(|s| s.xfer.is_none())
        {
            // Zeilenenden davor (OpenBCM-Fileserver: LF vor SI im selben
            // Frame) sind noch Text.
            let prefix = &data[..data.len() - YAPP_SI.len()];
            if !prefix.is_empty() {
                self.rx_stream(id, prefix);
                if self.sessions.get(&id).is_none_or(|s| s.xfer.is_some()) {
                    return self.rx_stream(id, &YAPP_SI);
                }
            }
            self.start_yapp_rx(id);
            if self.sessions.get(&id).is_some_and(|s| s.xfer.is_some()) {
                // Die Anfrage selbst erscheint nicht im Terminal.
                return;
            }
        }
        let mut rest = data;
        while !rest.is_empty() {
            let Some(s) = self.sessions.get_mut(&id) else {
                return;
            };
            match s.xfer.as_ref().map(|x| (Kind::of(x), x.binary_rx())) {
                Some((Kind::Proto, true)) => {
                    let n = self.proto_bytes(id, rest);
                    rest = &rest[n..];
                    continue;
                }
                Some((_, true)) => {
                    let n = self.rx_binary(id, rest, rest.len() == data.len());
                    rest = &rest[n..];
                    continue;
                }
                Some((Kind::Proto, false)) => {
                    if let Some(n) = self.proto_text(id, rest) {
                        rest = &rest[n..];
                        continue;
                    }
                }
                _ => {}
            }
            // Textmodus: bis zum Ende einer angenommenen Kopfzeile.
            let Some(s) = self.sessions.get_mut(&id) else {
                return;
            };
            let mut pos = 0;
            let mut header = None;
            let mut didadit = false;
            let mut answers = Vec::new();
            while pos < rest.len() {
                let (n, line) = s.scan.feed(&rest[pos..]);
                pos += n;
                let Some((line, cr)) = line else {
                    continue;
                };
                if line.is_empty() {
                    continue;
                }
                if let Some(a) = autobin::parse_answer(&line) {
                    answers.push(a);
                    continue;
                }
                if receive && s.xfer.is_none() {
                    let h = autobin::parse_header(&line);
                    if h.is_some() || is_didadit_line(&line) {
                        // CR LF als Zeilenende im selben Frame: LF gehört zur Zeile.
                        if cr && rest.get(pos) == Some(&b'\n') {
                            pos += 1;
                        }
                        didadit = h.is_none();
                        header = h;
                        break;
                    }
                }
            }
            let (text, tail) = rest.split_at(pos);
            self.rx_text(id, text);
            for a in answers {
                self.tx_answer(id, a);
            }
            if let Some(h) = header {
                self.rx_start(id, h);
            }
            if didadit {
                self.start_didadit_rx(id);
            }
            rest = tail;
        }
    }

    /// Empfang einer Automatik-Sitzung mit erlaubtem Binärempfang: laufende
    /// Übertragung an den Automaten bzw. in die AutoBIN-Datei, sonst Text wie
    /// in der Automatik (ohne 7plus-Abzweig, //COMP, YAPP). Die Box sendet
    /// je nach `ALTER BINMODE` des Kontos DIDADIT (Zeile `#DIDADIT#`) oder
    /// AutoBIN (Kopfzeile `#BIN#…`, Antwort `#OK#`); beides startet den Empfang.
    pub(in crate::engine) fn automation_rx(&mut self, id: SessionId, data: &[u8]) {
        let mut rest = data;
        while !rest.is_empty() {
            let Some(s) = self.sessions.get_mut(&id) else {
                return;
            };
            match s.xfer.as_ref().map(|x| (Kind::of(x), x.binary_rx())) {
                Some((Kind::Proto, true)) => {
                    let n = self.proto_bytes(id, rest);
                    rest = &rest[n..];
                    continue;
                }
                Some((_, true)) => {
                    // AutoBIN-Daten (oder Rest nach Abbruch verschlucken).
                    // `#ABORT#` gilt hier nie: Boxen senden es nicht, und der
                    // Inhalt stammt von Dritten. Als Abbruch gelesen, würde
                    // der Rest der Datei als Text der Box ausgewertet.
                    let n = self.rx_binary(id, rest, false);
                    rest = &rest[n..];
                    continue;
                }
                Some((Kind::Proto, false)) => {
                    if let Some(n) = self.proto_text(id, rest) {
                        rest = &rest[n..];
                        continue;
                    }
                }
                _ => {}
            }
            let Some(s) = self.sessions.get_mut(&id) else {
                return;
            };
            let allow = s.automation_didadit && s.xfer.is_none();
            let mut pos = 0;
            let mut didadit = false;
            let mut header = None;
            while pos < rest.len() {
                let (n, line) = s.scan.feed(&rest[pos..]);
                pos += n;
                let Some((line, cr)) = line else {
                    continue;
                };
                if !allow {
                    continue;
                }
                // AutoBIN nur, wenn die Kopfzeile das Ende des Empfangenen
                // ist: Die Box wartet danach auf `#OK#`. Folgt im selben
                // Frame weiterer Text, steht die Zeile im Mailtext (ein
                // Absender könnte sie dort einfügen) und bleibt Text.
                let h = autobin::parse_header(&line)
                    .filter(|_| rest[pos..].iter().all(|b| b.is_ascii_whitespace()));
                if h.is_some() || is_didadit_line(&line) {
                    if cr && rest.get(pos) == Some(&b'\n') {
                        pos += 1;
                    }
                    didadit = h.is_none();
                    header = h;
                    break;
                }
            }
            let (text, tail) = rest.split_at(pos);
            if !text.is_empty() {
                let now = self.now_ms();
                let Some(s) = self.sessions.get_mut(&id) else {
                    return;
                };
                let t = s.rx.push(text);
                s.rx_flush_at = s.rx.has_pending().then_some(now + crate::text::RX_FLUSH_MS);
                self.emit_text(id, t);
            }
            if let Some(h) = header {
                self.rx_start(id, h);
            }
            if didadit {
                self.start_didadit_rx(id);
            }
            rest = tail;
        }
    }

    /// Textteil des Empfangsstroms: //COMP-Erkennung, Dekoder, Ausgabe.
    fn rx_text(&mut self, id: SessionId, data: &[u8]) {
        if data.is_empty() {
            return;
        }
        self.text_bytes(id, data);
    }

    /// Zeile `#DIDADIT#` erkannt (Textmodus, keine Übertragung, Empfang
    /// erlaubt): DIDADIT-Empfang beginnen; der Rest des Frames (INFO-Block)
    /// geht an den Automaten. Gemeldet wird erst ab dem INFO-Block.
    fn start_didadit_rx(&mut self, id: SessionId) {
        self.tap7_reset(id, MSG_TAP_XFER);
        let now = self.now_ms();
        let timeout = self.xfer_timeout();
        let dir = self.settings.transfer.effective_download_dir();
        let Some(s) = self.sessions.get_mut(&id) else {
            return;
        };
        let port = s.port;
        s.xfer = Some(Xfer::Proto(Box::new(didadit::DidaditRx::new(
            dir,
            now,
            timeout,
            self.open_parts.clone(),
        ))));
        self.debug(port, "DIDADIT erkannt – warte auf INFO-Block");
    }

    /// Frame genau `05 01` (YAPP SI) erkannt (Textmodus, keine Übertragung,
    /// Empfang erlaubt): YAPP-Empfang beginnen, Antwort RR. Gemeldet wird
    /// erst ab dem Header.
    fn start_yapp_rx(&mut self, id: SessionId) {
        self.tap7_reset(id, MSG_TAP_XFER);
        let now = self.now_ms();
        let timeout = self.xfer_timeout();
        let dir = self.settings.transfer.effective_download_dir();
        let Some(s) = self.sessions.get_mut(&id) else {
            return;
        };
        let port = s.port;
        let (m, step) = yapp::YappRx::new(dir, now, timeout, self.open_parts.clone());
        s.xfer = Some(Xfer::Proto(Box::new(m)));
        self.debug(port, "YAPP erkannt (SI) – sende RR, warte auf Header");
        self.proto_apply(id, step);
    }

    /// Binärbytes an den Automaten; liefert die verbrauchten Bytes.
    fn proto_bytes(&mut self, id: SessionId, data: &[u8]) -> usize {
        let now = self.now_ms();
        let Some(m) = self.proto_mut(id) else {
            return data.len();
        };
        let (n, step) = m.on_bytes(now, data);
        let n = n.min(data.len());
        self.proto_apply(id, step);
        if n == 0 && self.proto_mut(id).is_some_and(|m| m.binary_rx()) {
            // Nichts verbraucht, aber weiter binär: Bytes verwerfen statt
            // endlos zu warten (Binärdaten nie ins Terminal).
            if let Some(port) = self.sessions.get(&id).map(|s| s.port) {
                self.debug(
                    port,
                    format!(
                        "Übertragung: {} Bytes verworfen (nicht verarbeitet)",
                        data.len()
                    ),
                );
            }
            return data.len();
        }
        n
    }

    /// Textmodus mit Automat: Text davor ausgeben, Rest an `on_bytes`.
    /// `None` = alles bleibt Text (normale Zeilenerkennung).
    fn proto_text(&mut self, id: SessionId, data: &[u8]) -> Option<usize> {
        let now = self.now_ms();
        let (n, step) = self.proto_mut(id)?.on_text(now, data)?;
        let n = n.min(data.len());
        self.rx_text(id, &data[..n]);
        self.proto_apply(id, step);
        let tail = &data[n..];
        let more = if !tail.is_empty() && self.proto_mut(id).is_some() {
            self.proto_bytes(id, tail)
        } else {
            0
        };
        // Nichts verbraucht: als Text behandeln (keine Endlosschleife).
        (n + more > 0).then_some(n + more)
    }

    /// Führt einen Schritt des Automaten aus: Ausgaben senden, Stand
    /// melden, beim Ende aufräumen (Zustellungen verschlucken, //COMP aus,
    /// nachlaufende Bytes schlucken).
    fn proto_apply(&mut self, id: SessionId, mut step: Step) {
        let mut failed = None;
        for o in std::mem::take(&mut step.out) {
            let sent = match o {
                Out::Text(t) => self.send_text(id, &t, true).map(|sid| {
                    if let Some(s) = self.sessions.get_mut(&id) {
                        s.hidden_sends.insert(sid);
                    }
                    None
                }),
                Out::Raw(b) => self.link_send(id, &b).map(Some),
            };
            match sent {
                Ok(Some(sid)) => {
                    if let Some(m) = self.proto_mut(id) {
                        m.bound(sid);
                    }
                }
                Ok(None) => {}
                Err(e) => {
                    failed = Some(e);
                    break;
                }
            }
        }
        if let Some(e) = failed {
            if step.end.is_none() {
                if let Some(m) = self.proto_mut(id) {
                    let mut closed = m.on_close(&e);
                    closed.out.clear();
                    closed.end.get_or_insert((TransferState::Failed, Some(e)));
                    step = closed;
                }
            }
        }
        let Some(m) = self.proto_mut(id) else {
            return;
        };
        let Some((state, msg)) = step.end else {
            if step.emit {
                let info = m.info().clone();
                self.emit_transfer(id, &info);
            }
            return;
        };
        let now = self.now_ms();
        let Some(s) = self.sessions.get_mut(&id) else {
            return;
        };
        let Some(Xfer::Proto(mut m)) = s.xfer.take() else {
            return;
        };
        s.scan = LineScan::default();
        // Zustellungen noch unbestätigter Sendungen gehören niemandem mehr.
        s.hidden_sends.extend(m.pending_ids());
        if let Some(d) = step.drain.filter(|d| d.budget > 0) {
            s.xfer = Some(Xfer::Skip {
                remaining: d.budget,
                deadline: now + d.quiet_ms,
                quiet_ms: d.quiet_ms,
                tail: d.block_end.then_some(BlockTail {
                    open: false,
                    left: BLOCK_TAIL_MAX,
                }),
                end: d.until_end.then(Box::default),
                frames: d.until_end.then(|| s.link.stats().rx_frames),
            });
        }
        let port = s.port;
        if let Some(text) = step.release {
            let label = m.info().protocol.label();
            let why = msg.unwrap_or_default();
            self.debug(port, format!("{label}: {why} – weiter als Text"));
            self.rx_text(id, &text);
            return;
        }
        let connected = matches!(
            s.link.state(),
            LinkState::Connected | LinkState::TimerRecovery
        );
        let mut info = m.info().clone();
        info.state = state;
        info.message = msg;
        let dir = match info.direction {
            TransferDirection::Rx => "Empfang",
            TransferDirection::Tx => "Senden",
        };
        let what = match state {
            TransferState::Done => "fertig",
            TransferState::Aborted => "abgebrochen",
            _ => "fehlgeschlagen",
        };
        let why = info
            .message
            .as_deref()
            .map(|m| format!(": {m}"))
            .unwrap_or_default();
        self.debug(
            port,
            format!("{}-{dir} {what}: {}{why}", info.protocol.label(), info.name),
        );
        self.emit_transfer(id, &info);
        if m.comp_by_us() && connected && self.sessions.get(&id).is_some_and(|s| s.comp) {
            if let Err(e) = self.send_hidden_comp(id, false) {
                self.debug(port, format!("//COMP 0 nicht gesendet: {e}"));
            }
        }
    }

    // --- Senden ---

    /// `Command::SendFile`: gemeinsame Vorbereitung, dann das Verfahren.
    pub fn send_file(
        &mut self,
        id: SessionId,
        path: &Path,
        compression: TxCompression,
        protocol: TransferProtocol,
    ) -> Result<CommandReply, String> {
        // Nach dem Ende der Verschlüsselung erst nach Bestätigung (9.6).
        self.plain_lock_check(id)?;
        if !matches!(
            protocol,
            TransferProtocol::Hamterm | TransferProtocol::SevenPlus
        ) {
            // Im Modus bzw. während der Absprache liefen alte Verfahren durch
            // den Blockdekoder (bzw. ins Angebot hinein): nur hamterm.
            self.hm_classic_check(id)?;
        }
        match protocol {
            TransferProtocol::AutoBin => {}
            TransferProtocol::Hamterm => {
                self.hm_file_check(id, compression)?;
                let prep = self.prepare_tx(id, path, compression, protocol)?;
                return self.hm_send_file(id, prep);
            }
            TransferProtocol::Didadit if compression == TxCompression::Huffman => {
                return Err("DIDADIT kennt kein //COMP".into());
            }
            TransferProtocol::Didadit => {
                let prep = self.prepare_tx(id, path, compression, protocol)?;
                self.tap7_reset(id, MSG_TAP_XFER);
                return self.didadit_send(id, prep);
            }
            TransferProtocol::Yapp => {
                let prep = self.prepare_tx(id, path, compression, protocol)?;
                self.tap7_reset(id, MSG_TAP_XFER);
                return self.yapp_send(id, prep);
            }
            TransferProtocol::SevenPlus => {
                return Err("7plus wird über den Mail-Postausgang gesendet".into());
            }
        }
        let prep = self.prepare_tx(id, path, compression, protocol)?;
        self.tap7_reset(id, MSG_TAP_XFER);
        self.autobin_send(id, prep)
    }

    /// Senden per DIDADIT (nach `prepare_tx`): `#DIDADIT#` + INFO, dann
    /// Warten auf `#OK#`.
    fn didadit_send(&mut self, id: SessionId, prep: TxPrep) -> Result<CommandReply, String> {
        let now = self.now_ms();
        let timeout = self.xfer_timeout();
        let port = prep.port;
        let compression = prep.compression;
        let (m, step) = didadit::DidaditTx::new(prep, now, timeout);
        self.debug(
            port,
            format!(
                "DIDADIT-Senden: {} ({} Bytes, {compression:?}) – warte auf #OK#",
                m.info().name,
                m.info().size
            ),
        );
        if let Some(s) = self.sessions.get_mut(&id) {
            s.xfer = Some(Xfer::Proto(Box::new(m)));
        }
        self.proto_apply(id, step);
        Ok(CommandReply::None)
    }

    /// Senden per YAPP (nach `prepare_tx`): SI als eigener Frame, dann
    /// Warten auf RR (Text davor bleibt Text).
    fn yapp_send(&mut self, id: SessionId, prep: TxPrep) -> Result<CommandReply, String> {
        let now = self.now_ms();
        let timeout = self.xfer_timeout();
        let port = prep.port;
        let compression = prep.compression;
        let (m, step) = yapp::YappTx::new(prep, now, timeout);
        self.debug(
            port,
            format!(
                "YAPP-Senden: {} ({} Bytes, {compression:?}) – sende SI, warte auf RR",
                m.info().name,
                m.info().size
            ),
        );
        if let Some(s) = self.sessions.get_mut(&id) {
            s.xfer = Some(Xfer::Proto(Box::new(m)));
        }
        self.proto_apply(id, step);
        Ok(CommandReply::None)
    }

    /// Prüft Sitzung und Datei, packt (ZIP), liest und schaltet //COMP ein
    /// (`Huffman`, falls noch aus).
    fn prepare_tx(
        &mut self,
        id: SessionId,
        path: &Path,
        compression: TxCompression,
        protocol: TransferProtocol,
    ) -> Result<TxPrep, String> {
        let s = self
            .sessions
            .get(&id)
            .ok_or_else(|| format!("Sitzung {} nicht vorhanden", id.0))?;
        if !matches!(
            s.link.state(),
            LinkState::Connected | LinkState::TimerRecovery
        ) || s.disc_deadline.is_some()
        {
            return Err("Sitzung ist nicht verbunden".into());
        }
        if s.xfer.is_some() {
            return Err("Es läuft schon eine Dateiübertragung".into());
        }
        let port = s.port;
        let meta = std::fs::metadata(path)
            .map_err(|e| format!("Datei {} nicht gefunden: {e}", path.display()))?;
        if !meta.is_file() {
            return Err(format!("{} ist keine Datei", path.display()));
        }
        if meta.len() == 0 {
            return Err("Die Datei ist leer".into());
        }
        if meta.len() > MAX_SEND_BYTES {
            return Err(format!(
                "Die Datei ist größer als {} MB",
                MAX_SEND_BYTES / (1024 * 1024)
            ));
        }
        if meta.len() >= SLOW_READ_BYTES {
            let what = if compression == TxCompression::Zip {
                "wird gepackt"
            } else {
                "wird gelesen"
            };
            self.debug(
                port,
                format!(
                    "{}: {} ({} Bytes) {what} …",
                    protocol.label(),
                    path.display(),
                    meta.len()
                ),
            );
        }
        // Temp-Ordner (zufälliger Name, exklusiv angelegt) wird mit `temp`
        // gelöscht – auf jedem Weg, auch bei Fehlern hier.
        let (send_path, temp) = if compression == TxCompression::Zip {
            let dir = tempfile::Builder::new()
                .prefix("hamterm-tx-")
                .tempdir_in(std::env::temp_dir())
                .map_err(|e| format!("Temp-Ordner nicht anlegbar: {e}"))?;
            let zip = files::zip_file(path, dir.path())?;
            (zip, Some(dir))
        } else {
            (path.to_path_buf(), None)
        };
        let data = std::fs::read(&send_path)
            .map_err(|e| format!("Datei {} nicht lesbar: {e}", send_path.display()))?;
        if data.is_empty() {
            return Err("Die Datei ist leer".into());
        }
        if data.len() as u64 > MAX_SEND_BYTES {
            return Err(format!(
                "Die Datei ist größer als {} MB",
                MAX_SEND_BYTES / (1024 * 1024)
            ));
        }
        let name = autobin::header_name(&send_path);
        let mut comp_by_us = false;
        if compression == TxCompression::Huffman && !self.sessions.get(&id).is_some_and(|s| s.comp)
        {
            self.send_hidden_comp(id, true)?;
            comp_by_us = true;
        }
        Ok(TxPrep {
            path: path.to_path_buf(),
            name,
            data,
            meta,
            compression,
            comp_by_us,
            temp,
            port,
        })
    }

    /// Interne Textsendung, deren Zustellung nicht gemeldet wird.
    fn send_hidden(&mut self, id: SessionId, text: &str) -> Result<(), String> {
        let sid = self.send_id(id, text)?;
        if let Some(s) = self.sessions.get_mut(&id) {
            s.hidden_sends.insert(sid);
        }
        Ok(())
    }

    /// //COMP schalten mit verschluckter Zustellung.
    fn send_hidden_comp(&mut self, id: SessionId, on: bool) -> Result<(), String> {
        let sid = self.switch_comp(id, on)?;
        if let Some(s) = self.sessions.get_mut(&id) {
            s.hidden_sends.insert(sid);
        }
        Ok(())
    }

    /// Zustellung `sid`: gehört sie zur Übertragung, wird sie dort
    /// verbucht (`true` = verschluckt, nicht melden).
    pub(super) fn xfer_delivered(&mut self, id: SessionId, sid: u64) -> bool {
        if self.hm_file_delivered(id, sid) {
            return true;
        }
        let now = self.now_ms();
        match self
            .sessions
            .get(&id)
            .and_then(|s| s.xfer.as_ref())
            .map(Kind::of)
        {
            Some(Kind::Tx) => self.autobin_delivered(id, sid),
            Some(Kind::Proto) => {
                let Some(step) = self.proto_mut(id).and_then(|m| m.on_delivered(now, sid)) else {
                    return false;
                };
                self.proto_apply(id, step);
                true
            }
            _ => false,
        }
    }

    // --- Befehle, Zeit, Verbindungsende ---

    /// Trennen während einer sendegesperrten Übertragung: sie scheitert,
    /// ohne `//COMP 0` (die Verbindung endet ohnehin, //COMP geht dabei aus).
    pub(super) fn tx_stop_for_disconnect(&mut self, id: SessionId) {
        self.take_comp_by_us(id);
        let why = "Verbindung wird getrennt";
        if self.proto_mut(id).is_some() {
            self.proto_close(id, why);
        } else {
            self.tx_end(id, TransferState::Failed, Some(why.into()));
        }
    }

    /// `Command::AbortTransfer` ohne Richtung: ohne laufende Übertragung wirkungslos.
    #[cfg(test)]
    pub fn abort_transfer(&mut self, id: SessionId) -> Result<CommandReply, String> {
        self.abort_transfer_dir(id, None)
    }

    /// `Command::AbortTransfer`: Im hamterm-Modus bricht `direction` nur
    /// diese Richtung ab (`None`: beide); klassische Verfahren beachten sie
    /// nicht. Ohne laufende Übertragung wirkungslos.
    pub fn abort_transfer_dir(
        &mut self,
        id: SessionId,
        direction: Option<TransferDirection>,
    ) -> Result<CommandReply, String> {
        if !self.sessions.contains_key(&id) {
            return Err(format!("Sitzung {} nicht vorhanden", id.0));
        }
        if self.hm_file_abort(id, direction) {
            return Ok(CommandReply::None);
        }
        let s = self
            .sessions
            .get(&id)
            .ok_or_else(|| format!("Sitzung {} nicht vorhanden", id.0))?;
        let rx_left = match &s.xfer {
            Some(Xfer::Rx(r)) => Some(r.left()),
            _ => None,
        };
        match s.xfer.as_ref().map(Kind::of) {
            Some(Kind::Rx) => {
                let remaining = rx_left.unwrap_or(0);
                self.rx_end(id, TransferState::Aborted, None, remaining);
            }
            Some(Kind::Tx) => {
                // Kein `//COMP 0`: Die Gegenstelle erwartet eventuell noch
                // Daten und schriebe die Zeile in die Datei. Nur hier aus.
                let by_us = self.take_comp_by_us(id);
                let unfinished = matches!(
                    self.sessions.get(&id).and_then(|s| s.xfer.as_ref()),
                    Some(Xfer::Tx(t)) if t.unfinished()
                );
                self.tx_end(
                    id,
                    TransferState::Aborted,
                    Some(
                        "Die Gegenstelle erwartet eventuell noch Daten – bei Bedarf trennen".into(),
                    ),
                );
                // Vor dem Ausschalten von //COMP: gepackt wie die Daten.
                if unfinished {
                    self.send_autobin_abort(id);
                }
                if by_us {
                    self.comp_off_local(id);
                }
            }
            Some(Kind::Proto) => {
                // Wie AutoBIN: kein `//COMP 0` nach einem Abbruch, nur hier aus.
                let by_us = self.take_comp_by_us(id);
                let now = self.now_ms();
                if let Some(m) = self.proto_mut(id) {
                    let step = m.on_abort(now);
                    self.proto_apply(id, step);
                }
                if by_us {
                    self.comp_off_local(id);
                }
            }
            Some(Kind::Skip) | None => {}
        }
        Ok(CommandReply::None)
    }

    /// Setzt `comp_by_us` der Übertragung zurück (kein `//COMP 0` beim
    /// Ende) und liefert den alten Wert.
    fn take_comp_by_us(&mut self, id: SessionId) -> bool {
        match self.sessions.get_mut(&id).and_then(|s| s.xfer.as_mut()) {
            Some(Xfer::Tx(t)) => t.take_comp_by_us(),
            Some(Xfer::Proto(m)) => m.comp_by_us(),
            _ => false,
        }
    }

    /// Programmende: laufende Übertragung sofort beenden (AutoBIN: `.part`
    /// und Temp-Ordner weg), ohne weitere Zeilen an die Gegenstelle.
    pub(super) fn xfer_shutdown(&mut self, id: SessionId) {
        self.take_comp_by_us(id);
        self.xfer_closed(id, "Programmende");
    }

    /// Abgelaufene Fristen der Übertragung einer Sitzung.
    pub(super) fn tick_xfer(&mut self, id: SessionId, now: u64) {
        self.hm_file_tick(id, now);
        let secs = self.xfer_timeout() / 1000;
        let Some(kind) = self
            .sessions
            .get(&id)
            .and_then(|s| s.xfer.as_ref())
            .filter(|x| x.deadline().is_some_and(|d| d <= now))
            .map(Kind::of)
        else {
            return;
        };
        match kind {
            Kind::Rx => {
                self.rx_end(
                    id,
                    TransferState::Failed,
                    Some(format!("Keine Daten seit {secs} s")),
                    0,
                );
                // Sonst käme ein nur verzögerter Rest später als Text.
                self.send_autobin_abort(id);
            }
            Kind::Skip => {
                if let Some(s) = self.sessions.get_mut(&id) {
                    let heard = s.link.stats().rx_frames;
                    if let Some(Xfer::Skip {
                        deadline,
                        quiet_ms,
                        frames: Some(f),
                        ..
                    }) = s.xfer.as_mut()
                    {
                        if heard != *f {
                            *f = heard;
                            *deadline = now + *quiet_ms;
                            return;
                        }
                    }
                    s.xfer = None;
                    s.scan = LineScan::default();
                }
            }
            Kind::Tx => self.tx_end(
                id,
                TransferState::Failed,
                Some(format!("Keine Antwort (#OK#) innerhalb von {secs} s")),
            ),
            Kind::Proto => {
                if let Some(m) = self.proto_mut(id) {
                    let step = m.on_tick(now);
                    self.proto_apply(id, step);
                }
            }
        }
    }

    /// Verbindung weg: Automat beenden (ohne Ausgaben, immer mit Ende).
    fn proto_close(&mut self, id: SessionId, why: &str) {
        let Some(m) = self.proto_mut(id) else {
            return;
        };
        let mut step = m.on_close(why);
        step.out.clear();
        step.drain = None;
        step.end
            .get_or_insert((TransferState::Failed, Some(why.into())));
        self.proto_apply(id, step);
    }

    /// Verbindung beendet oder neu aufgebaut: laufende Übertragung scheitert.
    pub(super) fn xfer_closed(&mut self, id: SessionId, why: &str) {
        self.tap7_reset(id, why);
        let Some(kind) = self
            .sessions
            .get(&id)
            .and_then(|s| s.xfer.as_ref())
            .map(Kind::of)
        else {
            return;
        };
        match kind {
            Kind::Rx => self.rx_end(id, TransferState::Failed, Some(why.into()), 0),
            Kind::Tx => self.tx_end(id, TransferState::Failed, Some(why.into())),
            Kind::Proto => self.proto_close(id, why),
            Kind::Skip => {}
        }
        if let Some(s) = self.sessions.get_mut(&id) {
            s.xfer = None;
            s.scan = LineScan::default();
        }
    }
}

#[cfg(test)]
mod testkit;

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use super::testkit::*;
    use super::*;
    use hamterm_ax25::{LinkOutput, SendId};

    #[test]
    fn window_blocks_at_4096_bytes() {
        let mut w = Window::new(WINDOW_BYTES);
        for _ in 0..3 {
            w.queue(1024);
            assert!(w.has_room());
        }
        w.queue(1024);
        assert!(!w.has_room());
        for sid in 1..=4 {
            w.bind(sid);
        }
        assert!(!w.has_room());
        // Ältere gelten mit.
        assert_eq!(w.ack(2), Some(2048));
        assert!(w.has_room());
        assert_eq!(w.drain_ids(), vec![3, 4]);
        assert!(w.drain_ids().is_empty());
    }

    #[test]
    fn window_unknown_id_is_none() {
        let mut w = Window::new(WINDOW_BYTES);
        w.queue(100);
        assert_eq!(w.ack(7), None);
        w.bind(7);
        assert_eq!(w.ack(8), None);
        assert_eq!(w.ack(7), Some(100));
        assert_eq!(w.ack(7), None);
    }

    #[test]
    fn progress_due_first_then_500ms() {
        let mut p = Progress::default();
        assert!(p.due(1000));
        assert!(!p.due(1000));
        assert!(!p.due(1499));
        assert!(p.due(1500));
        assert!(!p.due(1999));
        assert!(p.due(2600));
    }

    #[test]
    fn protocol_json_names() {
        for (p, j) in [
            (TransferProtocol::AutoBin, r#""autobin""#),
            (TransferProtocol::Didadit, r#""didadit""#),
            (TransferProtocol::Yapp, r#""yapp""#),
            (TransferProtocol::SevenPlus, r#""7plus""#),
            (TransferProtocol::Hamterm, r#""hamterm""#),
        ] {
            assert_eq!(serde_json::to_string(&p).unwrap(), j);
            assert_eq!(serde_json::from_str::<TransferProtocol>(j).unwrap(), p);
        }
        assert_eq!(TransferProtocol::default(), TransferProtocol::AutoBin);
    }

    // --- Engine mit Stub-Automat ---

    /// Stub-Automat: protokolliert Aufrufe, verbraucht alle Bytes, Ausgaben
    /// beim Abbruch skriptbar.
    struct Echo {
        info: TransferInfo,
        log: Arc<Mutex<Vec<String>>>,
        /// Gebundene, noch unbestätigte Sende-Ids (für den Test sichtbar).
        bound: Arc<Mutex<Vec<u64>>>,
        abort: Option<Step>,
        deadline: Option<u64>,
    }

    fn echo_info() -> TransferInfo {
        TransferInfo {
            protocol: TransferProtocol::Didadit,
            direction: TransferDirection::Rx,
            name: "e.bin".into(),
            path: String::new(),
            size: 100,
            done: 0,
            state: TransferState::Running,
            crc_ok: None,
            message: None,
            resumable: true,
            incomplete: None,
        }
    }

    impl Echo {
        fn new(log: &Arc<Mutex<Vec<String>>>) -> Echo {
            Echo {
                info: echo_info(),
                log: log.clone(),
                bound: Arc::default(),
                abort: None,
                deadline: None,
            }
        }

        fn note(&self, s: String) {
            self.log.lock().unwrap().push(s);
        }
    }

    impl Machine for Echo {
        fn info(&self) -> &TransferInfo {
            &self.info
        }
        fn deadline(&self) -> Option<u64> {
            self.deadline
        }
        fn binary_rx(&self) -> bool {
            true
        }
        fn blocks_send(&self) -> bool {
            true
        }
        fn on_bytes(&mut self, _now: u64, data: &[u8]) -> (usize, Step) {
            self.note(format!("bytes {}", data.len()));
            self.info.done += data.len() as u64;
            (
                data.len(),
                Step {
                    emit: true,
                    ..Step::default()
                },
            )
        }
        fn bound(&mut self, sid: u64) {
            self.bound.lock().unwrap().push(sid);
        }
        fn on_delivered(&mut self, _now: u64, sid: u64) -> Option<Step> {
            let mut b = self.bound.lock().unwrap();
            let i = b.iter().position(|s| *s == sid)?;
            b.remove(i);
            drop(b);
            self.note(format!("delivered {sid}"));
            Some(Step::default())
        }
        fn on_tick(&mut self, _now: u64) -> Step {
            self.note("tick".into());
            Step {
                end: Some((TransferState::Failed, Some("Frist".into()))),
                ..Step::default()
            }
        }
        fn on_abort(&mut self, _now: u64) -> Step {
            self.note("abort".into());
            self.abort.take().unwrap_or_default()
        }
        fn on_close(&mut self, why: &str) -> Step {
            self.note(format!("close {why}"));
            Step {
                end: Some((TransferState::Failed, Some(why.into()))),
                ..Step::default()
            }
        }
        fn pending_ids(&mut self) -> Vec<u64> {
            std::mem::take(&mut *self.bound.lock().unwrap())
        }
        fn comp_by_us(&mut self) -> bool {
            false
        }
    }

    fn install(t: &mut T, m: Echo) {
        t.e.sessions.get_mut(&t.id).unwrap().xfer = Some(Xfer::Proto(Box::new(m)));
    }

    fn log_of(log: &Arc<Mutex<Vec<String>>>) -> Vec<String> {
        log.lock().unwrap().clone()
    }

    #[tokio::test]
    async fn send_blocked_while_machine_blocks_send() {
        let mut t = engine(true);
        let log = Arc::new(Mutex::new(Vec::new()));
        install(&mut t, Echo::new(&log));
        assert_eq!(
            t.e.send_user(t.id, "x\n"),
            Err("Dateiübertragung läuft".to_string())
        );
        assert_eq!(
            t.e.send_raw(t.id, b"\x05\x01"),
            Err(MSG_TX_BUSY.to_string())
        );
        // Ausgaben des Automaten selbst gehen trotzdem hinaus.
        t.events();
        t.e.proto_apply(
            t.id,
            Step {
                out: vec![Out::Text("#OK#\n".into()), Out::Raw(b"\xc0\x01".to_vec())],
                ..Step::default()
            },
        );
        let ev = t.events();
        let tx = sent(&ev);
        assert_eq!(tx.len(), 2, "{tx:?}");
        assert_eq!(tx[0], "#OK#\n");
        match t.e.sessions[&t.id].xfer.as_ref() {
            Some(Xfer::Proto(m)) => assert_eq!(m.info().name, "e.bin"),
            _ => panic!("Automat erwartet"),
        }
    }

    #[tokio::test(start_paused = true)]
    async fn abort_calls_on_abort_once_then_skip_swallows() {
        let mut t = engine(true);
        let log = Arc::new(Mutex::new(Vec::new()));
        let mut m = Echo::new(&log);
        m.abort = Some(Step {
            out: vec![Out::Raw(b"\x18\x00".to_vec())],
            end: Some((TransferState::Aborted, None)),
            drain: Some(Drain {
                budget: 6,
                quiet_ms: 5000,
                block_end: false,
                until_end: false,
            }),
            ..Step::default()
        });
        install(&mut t, m);
        t.e.rx_stream(t.id, b"\x01\x02bin\r\n");
        t.e.abort_transfer(t.id).unwrap();
        t.e.abort_transfer(t.id).unwrap();
        assert_eq!(log_of(&log), vec!["bytes 7", "abort"]);
        assert!(matches!(
            t.e.sessions[&t.id].xfer,
            Some(Xfer::Skip { remaining: 6, .. })
        ));
        // Nachlaufender Frame des Stubs: verschluckt, nicht im Terminal.
        t.e.rx_stream(t.id, b"\x02\xff\r\n");
        let ev = t.events();
        assert_eq!(text_of(&ev), "");
        let last = transfers(&ev).pop().unwrap();
        assert_eq!(last.state, TransferState::Aborted);
        assert_eq!(last.protocol, TransferProtocol::Didadit);
        assert!(last.resumable);
        assert!(sent(&ev).iter().any(|s| s == "\u{2418}\u{2400}"));
        // Ruhe: danach wieder Text.
        tokio::time::advance(std::time::Duration::from_millis(5001)).await;
        t.e.tick();
        assert!(t.e.sessions[&t.id].xfer.is_none());
        t.e.rx_stream(t.id, b"Text\r");
        assert_eq!(text_of(&t.events()), "Text\n");
        assert_eq!(log_of(&log), vec!["bytes 7", "abort"]);
    }

    #[test]
    fn skip_bytes_budget_and_block_tail() {
        // Ohne Blockende (AutoBIN, YAPP): genau das Budget.
        let (mut r, mut t) = (3, None);
        assert_eq!(skip_bytes(&mut r, &mut t, b"\xc0abcdef"), (3, true));
        let (mut r, mut t) = (10, None);
        assert_eq!(skip_bytes(&mut r, &mut t, b"abc"), (3, false));
        assert_eq!(r, 7);
        // Mit Blockende: Budget endet im Block, weiter bis zum FEND.
        let tail = || {
            Some(BlockTail {
                open: false,
                left: BLOCK_TAIL_MAX,
            })
        };
        let (mut r, mut t) = (3, tail());
        assert_eq!(skip_bytes(&mut r, &mut t, b"#\xc0ab\xc0Text"), (5, true));
        // Budget endet außerhalb eines Blocks: sofort fertig.
        let (mut r, mut t) = (3, tail());
        assert_eq!(skip_bytes(&mut r, &mut t, b"\xc0a\xc0Text"), (3, true));
        // Über Frames hinweg.
        let (mut r, mut t) = (2, tail());
        assert_eq!(skip_bytes(&mut r, &mut t, b"\xc0a"), (2, false));
        assert_eq!(skip_bytes(&mut r, &mut t, b"bc\xc0Text"), (3, true));
        // Höchstens BLOCK_TAIL_MAX Bytes nach dem Budget.
        let (mut r, mut t) = (1, tail());
        let mut data = vec![0xc0];
        data.extend(vec![b'x'; 20_000]);
        let (n, done) = skip_bytes(&mut r, &mut t, &data);
        assert_eq!((n as u64, done), (1 + BLOCK_TAIL_MAX, true));
    }

    #[test]
    fn end_block_len_finds_err_or_abort_only() {
        use crate::transfer::didadit::encode_block;
        let md5 = [7u8; 16];
        let data = encode_block(BlockType::Data, Some(&md5), b"xyz");
        let fin = encode_block(BlockType::Fin, Some(&md5), &[]);
        let err = encode_block(BlockType::Err, Some(&md5), b"Fehler");
        // Rest eines angefangenen Blocks (CRC falsch) zählt nicht.
        let mut s = b"\xff\x01mitten\xc0".to_vec();
        s.extend(&data);
        s.extend(&fin);
        let mut r = BlockReader::default();
        assert_eq!(end_block_len(&mut r, &s), None);
        // ERR über zwei Frames verteilt, danach Text.
        let (a, b) = err.split_at(5);
        assert_eq!(end_block_len(&mut r, a), None);
        let mut rest = b.to_vec();
        rest.extend(b"*** Text\r");
        assert_eq!(end_block_len(&mut r, &rest), Some(b.len()));
        let abort = encode_block(BlockType::Abort, Some(&md5), &[]);
        let mut r = BlockReader::default();
        assert_eq!(end_block_len(&mut r, &abort), Some(abort.len()));
    }

    #[tokio::test(start_paused = true)]
    async fn until_end_swallows_across_long_gaps_then_text() {
        use crate::transfer::didadit::encode_block;
        let mut t = engine(true);
        let log = Arc::new(Mutex::new(Vec::new()));
        let mut m = Echo::new(&log);
        m.abort = Some(Step {
            end: Some((TransferState::Aborted, None)),
            drain: Some(Drain {
                budget: 100_000,
                quiet_ms: 20_000,
                block_end: false,
                until_end: true,
            }),
            ..Step::default()
        });
        install(&mut t, m);
        t.e.abort_transfer(t.id).unwrap();
        let _ = t.events();
        let md5 = [7u8; 16];
        // Box sendet weiter, mit 8 s Pause (Wiederholung über Funk).
        t.e.rx_stream(t.id, b"\x99binaer\r\xc0");
        tokio::time::advance(std::time::Duration::from_millis(8000)).await;
        t.e.tick();
        let mut tail = encode_block(BlockType::Data, Some(&md5), b"\x01\x02\r\n");
        tail.extend(encode_block(BlockType::Fin, Some(&md5), &[]));
        tail.extend(encode_block(BlockType::Err, Some(&md5), b"INFO"));
        tail.extend(b"*** Expected FINACK\r\r1(OE2WAO)-->");
        t.e.rx_stream(t.id, &tail);
        assert_eq!(text_of(&t.events()), "*** Expected FINACK\n\n1(OE2WAO)-->");
        assert!(t.e.sessions[&t.id].xfer.is_none());
    }

    #[tokio::test(start_paused = true)]
    async fn until_end_quiet_restarts_while_peer_frames_arrive() {
        use hamterm_ax25::{Address, Callsign, Control, Frame};
        let mut t = engine(true);
        let log = Arc::new(Mutex::new(Vec::new()));
        let mut m = Echo::new(&log);
        m.abort = Some(Step {
            end: Some((TransferState::Aborted, None)),
            drain: Some(Drain {
                budget: 100_000,
                quiet_ms: 6_000,
                block_end: false,
                until_end: true,
            }),
            ..Step::default()
        });
        install(&mut t, m);
        t.e.abort_transfer(t.id).unwrap();
        t.e.rx_stream(t.id, b"\x99binaer\r");
        // Keine Daten, aber die Gegenstelle fragt ab (RR mit Poll).
        tokio::time::advance(std::time::Duration::from_millis(4000)).await;
        let rr = Frame {
            addr: Address {
                dest: Callsign::parse("OE2WAO").unwrap(),
                src: Callsign::parse("OE5DXL").unwrap(),
                digis: vec![],
                command: true,
            },
            control: Control::RR { nr: 0, pf: true },
            pid: None,
            info: vec![],
        };
        let now = t.e.now_ms();
        let _ = t.e.sessions.get_mut(&t.id).unwrap().link.receive(&rr, now);
        tokio::time::advance(std::time::Duration::from_millis(2500)).await;
        t.e.tick();
        assert!(matches!(t.e.sessions[&t.id].xfer, Some(Xfer::Skip { .. })));
        // Danach Ruhe: wieder Text.
        tokio::time::advance(std::time::Duration::from_millis(6001)).await;
        t.e.tick();
        assert!(t.e.sessions[&t.id].xfer.is_none());
        let _ = t.events();
        t.e.rx_stream(t.id, b"Text\r");
        assert_eq!(text_of(&t.events()), "Text\n");
    }

    #[tokio::test]
    async fn budget_ends_skip_rest_is_text() {
        let mut t = engine(true);
        let log = Arc::new(Mutex::new(Vec::new()));
        let mut m = Echo::new(&log);
        m.abort = Some(Step {
            end: Some((TransferState::Aborted, None)),
            drain: Some(Drain {
                budget: 3,
                quiet_ms: 5000,
                block_end: false,
                until_end: false,
            }),
            ..Step::default()
        });
        install(&mut t, m);
        t.e.abort_transfer(t.id).unwrap();
        t.e.rx_stream(t.id, b"\x01\x02\x03Text\r");
        assert_eq!(text_of(&t.events()), "Text\n");
        assert!(t.e.sessions[&t.id].xfer.is_none());
    }

    #[tokio::test]
    async fn disconnect_calls_on_close() {
        let mut t = engine(true);
        let log = Arc::new(Mutex::new(Vec::new()));
        install(&mut t, Echo::new(&log));
        t.e.disconnect(t.id).unwrap();
        assert_eq!(log_of(&log), vec!["close Verbindung wird getrennt"]);
        let ev = t.events();
        let last = transfers(&ev).pop().unwrap();
        assert_eq!(last.state, TransferState::Failed);
        assert_eq!(last.message.as_deref(), Some("Verbindung wird getrennt"));
        assert!(t.e.sessions[&t.id].xfer.is_none());
    }

    #[tokio::test]
    async fn shutdown_and_tick_reach_machine() {
        let mut t = engine(true);
        let log = Arc::new(Mutex::new(Vec::new()));
        install(&mut t, Echo::new(&log));
        assert_eq!(t.e.disconnect_all(), 1);
        assert_eq!(log_of(&log), vec!["close Programmende"]);

        let mut t = engine(true);
        let log = Arc::new(Mutex::new(Vec::new()));
        let mut m = Echo::new(&log);
        m.deadline = Some(0);
        install(&mut t, m);
        assert_eq!(t.e.next_deadline(), Some(0));
        t.e.tick();
        assert_eq!(log_of(&log), vec!["tick"]);
        assert!(t.e.sessions[&t.id].xfer.is_none());
        let ev = t.events();
        assert_eq!(states(&ev), vec![TransferState::Failed]);
    }

    #[tokio::test]
    async fn foreign_delivered_is_reported_own_is_swallowed() {
        let mut t = engine(true);
        let foreign = match t.e.send_user(t.id, "vorher\n").unwrap() {
            CommandReply::Sent(sid) => sid,
            r => panic!("{r:?}"),
        };
        let log = Arc::new(Mutex::new(Vec::new()));
        let m = Echo::new(&log);
        let ids = m.bound.clone();
        install(&mut t, m);
        t.e.proto_apply(
            t.id,
            Step {
                out: vec![Out::Raw(b"\xc0\x04".to_vec())],
                ..Step::default()
            },
        );
        let own = ids.lock().unwrap()[0];
        assert_ne!(own, foreign);
        t.events();
        t.e.handle_outputs(
            t.id,
            vec![
                LinkOutput::Delivered(SendId(foreign)),
                LinkOutput::Delivered(SendId(own)),
            ],
        );
        let ev = t.events();
        let delivered: Vec<u64> = ev
            .iter()
            .filter_map(|e| match e {
                Event::Delivered { send, .. } => Some(*send),
                _ => None,
            })
            .collect();
        assert_eq!(delivered, vec![foreign]);
        assert_eq!(log_of(&log), vec![format!("delivered {own}")]);
    }

    #[tokio::test]
    async fn pending_ids_hidden_after_end() {
        let mut t = engine(true);
        let log = Arc::new(Mutex::new(Vec::new()));
        let m = Echo::new(&log);
        let ids = m.bound.clone();
        install(&mut t, m);
        t.e.proto_apply(
            t.id,
            Step {
                out: vec![Out::Raw(b"\xc0\x04".to_vec())],
                ..Step::default()
            },
        );
        let own = ids.lock().unwrap()[0];
        t.e.xfer_closed(t.id, "Verbindung getrennt");
        assert!(t.e.sessions[&t.id].hidden_sends.contains(&own));
        t.events();
        t.e.handle_outputs(t.id, vec![LinkOutput::Delivered(SendId(own))]);
        assert!(!t
            .events()
            .iter()
            .any(|e| matches!(e, Event::Delivered { .. })));
    }

    #[test]
    fn didadit_line_pattern() {
        assert!(is_didadit_line(b" #DIDADIT#\t"));
        assert!(!is_didadit_line(b"#DIDADIT# x"));
    }

    fn is_yapp_rx(t: &T) -> bool {
        matches!(
            t.e.sessions[&t.id].xfer,
            Some(Xfer::Proto(ref m)) if m.info().protocol == TransferProtocol::Yapp
                && m.info().direction == TransferDirection::Rx
        )
    }

    #[tokio::test]
    async fn yapp_si_frame_starts_receive() {
        let mut t = engine(true);
        t.e.rx_stream(t.id, &YAPP_SI);
        assert!(is_yapp_rx(&t));
        let ev = t.events();
        // SI erscheint nicht im Terminal; Antwort RR.
        assert_eq!(text_of(&ev), "");
        assert_eq!(sent(&ev), vec!["\u{2406}\u{2401}".to_string()]);
        // Gemeldet wird erst ab dem Header.
        assert!(transfers(&ev).is_empty());
        // Ab jetzt binär: nichts davon im Terminal; Text-Senden gesperrt.
        t.e.rx_stream(t.id, b"kein Text\r");
        assert_eq!(text_of(&t.events()), "");
        assert_eq!(t.e.send_user(t.id, "x\n"), Err(MSG_TX_BUSY.to_string()));
    }

    /// OpenBCM-Fileserver schreibt vor `YGET` ein LF ohne Flush; es geht im
    /// selben Frame wie SI hinaus.
    #[tokio::test]
    async fn yapp_si_after_line_ends_starts_receive() {
        for frame in [&b"\n\x05\x01"[..], b"\r\n\x05\x01", b"\r\x05\x01"] {
            let mut t = engine(true);
            t.e.rx_stream(t.id, b"=>");
            t.e.rx_stream(t.id, frame);
            assert!(is_yapp_rx(&t), "{frame:?}");
            let ev = t.events();
            assert_eq!(text_of(&ev), "=>\n", "{frame:?}");
            assert_eq!(sent(&ev), vec!["\u{2406}\u{2401}".to_string()]);
        }
    }

    #[tokio::test]
    async fn yapp_si_inside_text_frame_is_text() {
        let mut t = engine(true);
        t.e.rx_stream(t.id, b"hallo\r\x05\x01");
        t.e.rx_stream(t.id, b"\x05\x01\x06");
        t.e.rx_stream(t.id, b"\rEnde\r");
        let ev = t.events();
        assert_eq!(
            text_of(&ev),
            "hallo\n\u{2405}\u{2401}\u{2405}\u{2401}\u{2406}\nEnde\n"
        );
        assert!(transfers(&ev).is_empty());
        assert!(sent(&ev).is_empty());
        assert!(t.e.sessions[&t.id].xfer.is_none());
    }

    #[tokio::test]
    async fn yapp_si_ignored_when_receive_off() {
        let mut t = engine(false);
        t.e.rx_stream(t.id, &YAPP_SI);
        t.e.rx_stream(t.id, b"\rEnde\r");
        let ev = t.events();
        assert_eq!(text_of(&ev), "\u{2405}\u{2401}\nEnde\n");
        assert!(transfers(&ev).is_empty());
        assert!(sent(&ev).is_empty());
        assert!(t.e.sessions[&t.id].xfer.is_none());
    }

    #[tokio::test]
    async fn yapp_si_ignored_while_other_transfer_runs() {
        let mut t = engine(true);
        let src = t.dir.path().join("a.bin");
        std::fs::write(&src, b"abc").unwrap();
        t.e.send_file(t.id, &src, TxCompression::None, TransferProtocol::AutoBin)
            .unwrap();
        t.events();
        t.e.rx_stream(t.id, &YAPP_SI);
        assert!(matches!(t.e.sessions[&t.id].xfer, Some(Xfer::Tx(_))));
        assert!(sent(&t.events()).is_empty());
    }

    #[tokio::test]
    async fn yapp_receive_through_engine() {
        let mut t = engine(true);
        t.e.rx_stream(t.id, &YAPP_SI);
        let mut rest = crate::transfer::yapp::build_hd("A.TXT", 3, None);
        rest.extend(crate::transfer::yapp::build_dt(b"Hi\n", false));
        rest.extend([3, 1, 4, 1]);
        rest.extend(b"Text danach\r");
        t.e.rx_stream(t.id, &rest);
        let ev = t.events();
        assert_eq!(
            states(&ev),
            vec![
                TransferState::Waiting,
                TransferState::Running,
                TransferState::Done
            ]
        );
        let last = transfers(&ev).pop().unwrap();
        assert_eq!(last.protocol, TransferProtocol::Yapp);
        assert_eq!(last.crc_ok, Some(true));
        // Antworten RR, RF, AF, AT; im Terminal nur der Text danach.
        assert_eq!(
            sent(&ev),
            vec![
                "\u{2406}\u{2401}",
                "\u{2406}\u{2402}",
                "\u{2406}\u{2403}",
                "\u{2406}\u{2404}"
            ]
        );
        assert_eq!(text_of(&ev), "Text danach\n");
        assert_eq!(std::fs::read(t.dir.path().join("A.TXT")).unwrap(), b"Hi\n");
        assert!(t.e.sessions[&t.id].xfer.is_none());
    }

    fn is_didadit_rx(t: &T) -> bool {
        matches!(
            t.e.sessions[&t.id].xfer,
            Some(Xfer::Proto(ref m)) if m.info().protocol == TransferProtocol::Didadit
                && m.info().direction == TransferDirection::Rx
        )
    }

    #[tokio::test]
    async fn didadit_line_starts_receive() {
        let mut t = engine(true);
        t.e.rx_stream(t.id, b"Hallo\r#didadit# \r\n");
        assert!(is_didadit_rx(&t));
        let ev = t.events();
        assert_eq!(text_of(&ev), "Hallo\n#didadit# \n");
        // Bis zum INFO-Block keine Antwort, kein Ereignis.
        assert!(sent(&ev).is_empty());
        assert!(transfers(&ev).is_empty());
        // Ab jetzt binär: nichts davon im Terminal; Text-Senden gesperrt.
        t.e.rx_stream(t.id, b"kein Text\r");
        assert_eq!(text_of(&t.events()), "");
        assert_eq!(t.e.send_user(t.id, "x\n"), Err(MSG_TX_BUSY.to_string()));
    }

    #[tokio::test]
    async fn didadit_line_ignored_when_receive_off() {
        let mut t = engine(false);
        t.e.rx_stream(t.id, b"#DIDADIT#\r\xc0\x01\x00");
        assert!(t.e.sessions[&t.id].xfer.is_none());
        let ev = t.events();
        assert!(text_of(&ev).starts_with("#DIDADIT#\n"));
        assert!(sent(&ev).is_empty());
        assert!(transfers(&ev).is_empty());
    }

    #[tokio::test]
    async fn didadit_line_ignored_while_other_transfer_runs() {
        let mut t = engine(true);
        let src = t.dir.path().join("a.bin");
        std::fs::write(&src, b"abc").unwrap();
        t.e.send_file(t.id, &src, TxCompression::None, TransferProtocol::AutoBin)
            .unwrap();
        assert!(matches!(t.e.sessions[&t.id].xfer, Some(Xfer::Tx(_))));
        t.events();
        t.e.rx_stream(t.id, b"#DIDADIT#\r");
        assert!(matches!(t.e.sessions[&t.id].xfer, Some(Xfer::Tx(_))));
        let ev = t.events();
        assert_eq!(text_of(&ev), "#DIDADIT#\n");
        assert!(sent(&ev).is_empty());
    }

    #[tokio::test]
    async fn send_raw_sends_bytes_unchanged() {
        let mut t = engine(true);
        let r = t.e.send_raw(t.id, b"\x05\x01").unwrap();
        assert!(matches!(r, CommandReply::Sent(_)));
        let ev = t.events();
        assert_eq!(sent(&ev), vec!["\u{2405}\u{2401}".to_string()]);
        assert!(t.e.send_raw(t.id, b"").is_err());
    }

    #[tokio::test]
    async fn didadit_with_huffman_is_refused() {
        let mut t = engine(true);
        let src = t.dir.path().join("d.txt");
        std::fs::write(&src, b"x").unwrap();
        assert_eq!(
            t.e.send_file(
                t.id,
                &src,
                TxCompression::Huffman,
                TransferProtocol::Didadit
            ),
            Err("DIDADIT kennt kein //COMP".to_string())
        );
        assert!(!t.e.sessions[&t.id].comp);
        assert!(sent(&t.events()).is_empty());
    }
}
