//! AutoBIN-Dateiübertragung je Sitzung (Spec Phase 4a, Abschnitt 2).
//!
//! Empfang: `LineScan` verfolgt die Zeilen des (entpackten) Empfangsstroms.
//! Endet eine Zeile `#BIN#…` und ist „automatisch empfangen“ an, legt die
//! Engine `<Name>.part` an, sendet `#OK#` und leitet die folgenden `Länge`
//! Bytes (auch den Rest desselben Frames) in die Datei statt in den
//! Text-Dekoder. Danach geht es als Text weiter.
//!
//! Senden: Kopfzeile als Text, Warten auf eine Zeile `#OK#` (bzw. `#NO#`,
//! `#ABORT#`), dann Blöcke zu 1024 Bytes, höchstens 4 unbestätigt. Bei
//! //COMP (Huffman) schaltet die Engine vorher ein und danach wieder aus.
//!
//! Abbruch: `#ABORT#` in beiden Richtungen (wie Paxon). Der Empfänger sendet
//! es als Zeile; der Sender als eigenen Frame zwischen den Daten, der beim
//! Empfang nur als ganzer Frame zählt. Bricht der Empfänger ab, schließt der
//! Sender mit demselben Frame ab: Danach kommt nur noch Text. Programme, die
//! `#ABORT#` nicht kennen, senden bzw. erwarten weiter die angekündigten Bytes.
//!
//! Binärdaten laufen nie durch `LineScan` oder die //COMP-Erkennung.

use std::collections::VecDeque;
use std::fs::File;
use std::io::{BufWriter, Write};
use std::path::{Path, PathBuf};

use hamterm_ax25::LinkState;

use super::{
    end_block_len, skip_bytes, TransferDirection, TransferInfo, TransferProtocol, TransferState,
    TxPrep, Xfer, MAX_RECEIVE_BYTES, PROGRESS_MS,
};
use crate::engine::session_link::SessionLink;
use crate::engine::state::Engine;
use crate::engine::{CommandReply, SessionId};
use crate::transfer::autobin::{crc_thp, dos_time, BinHeader};
use crate::transfer::files;

/// Blockgröße beim Senden.
const BLOCK: usize = 1024;
/// Höchstzahl unbestätigter Blöcke.
const MAX_INFLIGHT: usize = 4;
/// Abbruch: für den Sender eine Zeile, mitten in den Daten genau dieser Frame.
const ABORT_FRAME: &[u8] = b"#ABORT#\r";
/// Meldung zum Abbruch durch die Gegenstelle.
const MSG_PEER_ABORT: &str = "Gegenstelle bricht ab (#ABORT#)";
/// Nach eigenem Abbruch des Empfangs: so lange ohne Frame der Gegenstelle,
/// bis wieder Text gilt (ms). Beachtet sie `#ABORT#`, kommt der angekündigte
/// Rest nicht mehr; sonst endet das Schlucken nach dessen letztem Byte.
const ABORT_QUIET_MS: u64 = 6_000;
/// Längste beachtete Zeile (Kopfzeile, Antwort); längere sind nur Text.
const MAX_LINE: usize = 512;
/// Längste gesendete Kopfzeile (Bytes, ohne Zeilenende): OpenBCM speichert
/// sie in einem Feld zu 80 Bytes samt LF und NUL; längere verlören beim
/// späteren Lesen aus der Box das Zeilenende.
const MAX_HEADER_LINE: usize = 78;

/// Zeilenverfolgung im Empfangsstrom (nur Text, nie Binärdaten). Gemerkt
/// werden nur Zeilen, die mit `#` beginnen (Kopfzeile, Antworten).
#[derive(Debug, Default)]
pub(in crate::engine) struct LineScan {
    buf: Vec<u8>,
    /// Aktuelle Zeile ist uninteressant (beginnt nicht mit `#` oder zu lang).
    ignore: bool,
    /// Vorheriges Byte war CR (ein folgendes LF beendet keine neue Zeile).
    after_cr: bool,
}

/// Ende einer Zeile: (verbrauchte Bytes, Zeile ohne Ende, endete mit CR).
type LineEnd = (usize, Option<(Vec<u8>, bool)>);

impl LineScan {
    /// Liest bis zum ersten Zeilenende. Liefert die Zahl verbrauchter
    /// Bytes und – falls eine Zeile endete – die gemerkte Zeile (leer, wenn
    /// sie uninteressant war) und ob sie mit CR endete.
    pub(super) fn feed(&mut self, data: &[u8]) -> LineEnd {
        for (i, &b) in data.iter().enumerate() {
            let after_cr = std::mem::replace(&mut self.after_cr, b == b'\r');
            match b {
                b'\n' if after_cr => {}
                b'\r' | b'\n' => {
                    let line = std::mem::take(&mut self.buf);
                    let keep = !self.ignore;
                    self.ignore = false;
                    let line = if keep { line } else { Vec::new() };
                    return (i + 1, Some((line, b == b'\r')));
                }
                _ if self.ignore => {}
                _ => {
                    if (self.buf.is_empty() && b != b'#') || self.buf.len() >= MAX_LINE {
                        self.buf.clear();
                        self.ignore = true;
                    } else {
                        self.buf.push(b);
                    }
                }
            }
        }
        (data.len(), None)
    }
}

/// Antwort der Gegenstelle auf eine gesendete Kopfzeile.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Answer {
    Ok,
    No,
    Abort,
}

/// `#OK#`, `#NO#`, `#ABORT#` am Zeilenanfang (Groß/klein egal).
pub(super) fn parse_answer(line: &[u8]) -> Option<Answer> {
    let l = line.trim_ascii();
    let starts = |p: &[u8]| l.len() >= p.len() && l[..p.len()].eq_ignore_ascii_case(p);
    if starts(b"#OK#") {
        Some(Answer::Ok)
    } else if starts(b"#NO#") {
        Some(Answer::No)
    } else if starts(b"#ABORT#") {
        Some(Answer::Abort)
    } else {
        None
    }
}

/// Kopfzeile aus einer Zeile des Empfangsstroms.
pub(super) fn parse_header(line: &[u8]) -> Option<BinHeader> {
    if !line.starts_with(b"#BIN#") {
        return None;
    }
    BinHeader::parse(&crate::text::decode_rx(line))
}

pub(in crate::engine) struct RxXfer {
    info: TransferInfo,
    part: PathBuf,
    path: PathBuf,
    file: Option<BufWriter<File>>,
    expect_crc: Option<u16>,
    crc: u16,
    deadline: u64,
    last_progress: u64,
}

#[derive(Debug, PartialEq, Eq)]
enum TxPhase {
    Waiting { deadline: u64 },
    Running,
}

pub(in crate::engine) struct TxXfer {
    info: TransferInfo,
    data: Vec<u8>,
    /// An den Link übergebene Bytes.
    sent: usize,
    /// Unbestätigte Blöcke: (Sende-Id, Länge).
    inflight: VecDeque<(u64, usize)>,
    phase: TxPhase,
    /// //COMP wurde für diese Übertragung eingeschaltet (danach aus).
    comp_by_us: bool,
    /// Eigener Temp-Ordner mit dem ZIP (beim Freigeben gelöscht).
    temp: Option<tempfile::TempDir>,
    last_progress: u64,
}

impl RxXfer {
    pub(super) fn deadline(&self) -> u64 {
        self.deadline
    }

    /// Noch nicht empfangene angekündigte Bytes.
    pub(super) fn left(&self) -> u64 {
        self.info.size - self.info.done
    }

    /// `data` ist laut CRC das Ende der Datei.
    fn ends_with(&self, data: &[u8]) -> bool {
        self.left() == data.len() as u64 && self.expect_crc == Some(crc_thp(self.crc, data))
    }
}

impl TxXfer {
    pub(super) fn deadline(&self) -> Option<u64> {
        match self.phase {
            TxPhase::Waiting { deadline } => Some(deadline),
            TxPhase::Running => None,
        }
    }

    /// Es sind noch nicht alle Bytes an den Link übergeben: Die Gegenstelle
    /// wartet nach einem Abbruch auf den Rest.
    pub(super) fn unfinished(&self) -> bool {
        self.sent < self.data.len()
    }

    /// Liefert und löscht `comp_by_us` (kein `//COMP 0` in `tx_end`).
    pub(super) fn take_comp_by_us(&mut self) -> bool {
        std::mem::take(&mut self.comp_by_us)
    }
}

fn part_path(path: &Path) -> PathBuf {
    let mut p = path.as_os_str().to_owned();
    p.push(".part");
    PathBuf::from(p)
}

/// Name für die Kopfzeile: ohne Pfad, ohne `#` (Feldtrenner).
pub(super) fn header_name(path: &Path) -> String {
    let raw = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    files::safe_name(&raw).replace('#', "_")
}

/// Kopfzeile zum Senden; der Name wird so gekürzt (Endung bleibt), dass
/// die ganze Zeile höchstens `MAX_HEADER_LINE` Bytes hat. Gezählt wird in
/// UTF-8 – nie weniger Bytes als in einem Ein-Byte-Zeichensatz.
fn send_header(len: u64, crc: u16, dos_time: u32, name: &str) -> BinHeader {
    let mut h = BinHeader {
        len,
        crc: Some(crc),
        dos_time: Some(dos_time),
        name: String::new(),
    };
    // `#` vor dem Namen zählt mit.
    let budget = MAX_HEADER_LINE.saturating_sub(h.format().len() + 1);
    h.name = files::fit_name(name, budget);
    h
}

/// Änderungszeit der Datei als DOS-Zeit (Ortszeit), sonst jetzt.
pub(super) fn file_dos_time(meta: &std::fs::Metadata) -> u32 {
    let t = meta
        .modified()
        .map(chrono::DateTime::<chrono::Local>::from)
        .unwrap_or_else(|_| chrono::Local::now());
    dos_time(t.naive_local())
}

impl Engine {
    /// Binärbytes einer laufenden Empfangs-Übertragung; liefert die Zahl
    /// verbrauchter Bytes (Rest des Frames ist wieder Text). `whole`: `data`
    /// ist der ganze Frame, nicht der Rest hinter Kopfzeile oder Text.
    pub(super) fn rx_binary(&mut self, id: SessionId, data: &[u8], whole: bool) -> usize {
        let now = self.now_ms();
        let timeout = self.xfer_timeout();
        let Some(s) = self.sessions.get_mut(&id) else {
            return data.len();
        };
        let heard = s.link.stats().rx_frames;
        // Ein Modem liefert Stücke ohne Framegrenzen: dort nur Daten.
        let abort = whole && data == ABORT_FRAME && matches!(s.link, SessionLink::Ax25(_));
        match s.xfer.as_mut() {
            // AutoBIN nach eigenem Abbruch: Der Sender hat aufgehört.
            Some(Xfer::Skip {
                end: None,
                frames: Some(_),
                ..
            }) if abort => {
                s.xfer = None;
                s.scan = LineScan::default();
                data.len()
            }
            Some(Xfer::Skip {
                remaining,
                deadline,
                quiet_ms,
                tail,
                end,
                frames,
            }) => {
                if let Some(f) = frames.as_mut() {
                    *f = heard;
                }
                let stop = end.as_mut().and_then(|r| end_block_len(r, data));
                let (n, done) = match stop {
                    // Endblock: bis dorthin schlucken, danach Text.
                    Some(k) => {
                        let (n, _) = skip_bytes(remaining, tail, &data[..k]);
                        (n, true)
                    }
                    None => skip_bytes(remaining, tail, data),
                };
                *deadline = now + *quiet_ms;
                if done {
                    s.xfer = None;
                    s.scan = LineScan::default();
                }
                n
            }
            Some(Xfer::Rx(r)) if abort && !r.ends_with(data) => {
                self.rx_end(id, TransferState::Failed, Some(MSG_PEER_ABORT.into()), 0);
                data.len()
            }
            Some(Xfer::Rx(r)) => {
                let left = r.info.size - r.info.done;
                let n = left.min(data.len() as u64) as usize;
                let chunk = &data[..n];
                let first = r.info.done == 0;
                r.deadline = now + timeout;
                let written = match r.file.as_mut() {
                    Some(f) => f.write_all(chunk),
                    None => Ok(()),
                };
                if let Err(e) = written {
                    let remaining = left - n as u64;
                    self.rx_end(
                        id,
                        TransferState::Failed,
                        Some(format!("Datei nicht beschreibbar: {e}")),
                        remaining,
                    );
                    return n;
                }
                r.crc = crc_thp(r.crc, chunk);
                r.info.done += n as u64;
                let complete = r.info.done == r.info.size;
                if first {
                    r.info.state = TransferState::Running;
                }
                // Anfang immer melden (auch wenn alles in einem Frame kam),
                // danach höchstens alle 500 ms; das Ende meldet `rx_finish`.
                let progress =
                    first || (!complete && now.saturating_sub(r.last_progress) >= PROGRESS_MS);
                if progress {
                    r.last_progress = now;
                    let info = r.info.clone();
                    self.emit_transfer(id, &info);
                }
                if complete {
                    self.rx_finish(id);
                }
                n
            }
            _ => data.len(),
        }
    }

    /// Kopfzeile erkannt: Datei anlegen, `#OK#` senden (bzw. `#NO#`).
    pub(super) fn rx_start(&mut self, id: SessionId, h: BinHeader) {
        self.tap7_reset(id, super::MSG_TAP_XFER);
        let now = self.now_ms();
        let dir = self.settings.transfer.effective_download_dir();
        let name = files::safe_name(&h.name);
        let too_big = (h.len > MAX_RECEIVE_BYTES).then(|| {
            format!(
                "Angekündigte Größe {} Bytes über der Grenze von {} MB",
                h.len,
                MAX_RECEIVE_BYTES / (1024 * 1024)
            )
        });
        let opened = match too_big {
            Some(msg) => Err(msg),
            None => Ok(()),
        }
        .and_then(|()| {
            std::fs::create_dir_all(&dir)
                .map_err(|e| format!("Ordner {} nicht anlegbar: {e}", dir.display()))
                .and_then(|_| {
                    let path = files::unique_path(&dir, &name);
                    let part = part_path(&path);
                    match std::fs::OpenOptions::new()
                        .write(true)
                        .create_new(true)
                        .open(&part)
                    {
                        Ok(f) => Ok((path, part, f)),
                        Err(e) => Err(format!("Datei {} nicht anlegbar: {e}", part.display())),
                    }
                })
        });
        let port = self.sessions.get(&id).map(|s| s.port);
        let (path, part, file) = match opened {
            Ok(v) => v,
            Err(msg) => {
                let _ = self.send_hidden(id, "#NO#\n");
                let info = TransferInfo {
                    protocol: TransferProtocol::AutoBin,
                    direction: TransferDirection::Rx,
                    name,
                    path: String::new(),
                    size: h.len,
                    done: 0,
                    state: TransferState::Failed,
                    crc_ok: None,
                    message: Some(msg.clone()),
                    resumable: false,
                    incomplete: None,
                };
                if let Some(port) = port {
                    self.debug(port, format!("AutoBIN abgelehnt: {msg}"));
                }
                self.emit_transfer(id, &info);
                return;
            }
        };
        let info = TransferInfo {
            protocol: TransferProtocol::AutoBin,
            direction: TransferDirection::Rx,
            name: path
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default(),
            path: path.to_string_lossy().into_owned(),
            size: h.len,
            done: 0,
            state: TransferState::Waiting,
            crc_ok: None,
            message: None,
            resumable: false,
            incomplete: None,
        };
        if let Err(msg) = self.send_hidden(id, "#OK#\n") {
            // Erst schließen, sonst lässt sich die Datei unter Windows nicht löschen.
            drop(file);
            let _ = std::fs::remove_file(&part);
            let info = TransferInfo {
                state: TransferState::Failed,
                message: Some(msg),
                ..info
            };
            self.emit_transfer(id, &info);
            return;
        }
        let size = h.len;
        let timeout = self.xfer_timeout();
        let Some(s) = self.sessions.get_mut(&id) else {
            return;
        };
        s.xfer = Some(Xfer::Rx(Box::new(RxXfer {
            info: info.clone(),
            part,
            path,
            file: Some(BufWriter::new(file)),
            expect_crc: h.crc,
            crc: 0,
            deadline: now + timeout,
            last_progress: now,
        })));
        if let Some(port) = port {
            self.debug(
                port,
                format!("AutoBIN-Empfang: {} ({size} Bytes)", info.name),
            );
        }
        self.emit_transfer(id, &info);
        if size == 0 {
            self.rx_finish(id);
        }
    }

    /// Alle Bytes empfangen: Datei schließen, umbenennen, CRC melden.
    fn rx_finish(&mut self, id: SessionId) {
        let Some(s) = self.sessions.get_mut(&id) else {
            return;
        };
        let Some(Xfer::Rx(mut r)) = s.xfer.take() else {
            return;
        };
        s.scan = LineScan::default();
        let port = s.port;
        let flushed = match r.file.take() {
            Some(f) => f
                .into_inner()
                .map_err(|e| e.error().to_string())
                .and_then(|f| f.sync_all().map_err(|e| e.to_string())),
            None => Ok(()),
        };
        let renamed = flushed.and_then(|_| {
            std::fs::rename(&r.part, &r.path).map_err(|e| format!("Umbenennen fehlgeschlagen: {e}"))
        });
        if let Err(e) = renamed {
            let _ = std::fs::remove_file(&r.part);
            r.info.state = TransferState::Failed;
            r.info.message = Some(format!("Datei nicht gespeichert: {e}"));
            self.debug(port, format!("AutoBIN-Empfang fehlgeschlagen: {e}"));
            self.emit_transfer(id, &r.info);
            return;
        }
        r.info.state = TransferState::Done;
        r.info.crc_ok = r.expect_crc.map(|c| c == r.crc);
        if r.info.crc_ok == Some(false) {
            r.info.message = Some("CRC-Fehler – Datei trotzdem gespeichert".into());
        }
        let crc = match r.info.crc_ok {
            Some(true) => "CRC ok",
            Some(false) => "CRC-Fehler",
            None => "ohne CRC",
        };
        self.debug(
            port,
            format!("AutoBIN-Empfang fertig: {} ({crc})", r.info.name),
        );
        self.emit_transfer(id, &r.info);
    }

    /// Empfang beenden ohne Datei (`.part` weg). `remaining` > 0: Die
    /// Gegenstelle sendet noch; `#ABORT#` an sie und still verschlucken, was
    /// von den angekündigten Bytes noch kommt.
    pub(super) fn rx_end(
        &mut self,
        id: SessionId,
        state: TransferState,
        msg: Option<String>,
        remaining: u64,
    ) {
        let now = self.now_ms();
        let timeout = self.xfer_timeout();
        let Some(s) = self.sessions.get_mut(&id) else {
            return;
        };
        let Some(Xfer::Rx(mut r)) = s.xfer.take() else {
            return;
        };
        let port = s.port;
        if remaining > 0 {
            // Ein Modem zählt keine Frames und liefert mit langen Pausen:
            // dort gilt die volle Frist.
            let quiet_ms = match s.link {
                SessionLink::Ax25(_) => ABORT_QUIET_MS.min(timeout),
                SessionLink::Modem(_) => timeout,
            };
            s.xfer = Some(Xfer::Skip {
                remaining,
                deadline: now + quiet_ms,
                quiet_ms,
                tail: None,
                end: None,
                frames: Some(s.link.stats().rx_frames),
            });
        } else {
            s.scan = LineScan::default();
        }
        drop(r.file.take());
        let _ = std::fs::remove_file(&r.part);
        r.info.state = state;
        r.info.message = msg;
        let what = match state {
            TransferState::Aborted => "abgebrochen",
            _ => "fehlgeschlagen",
        };
        let why = r
            .info
            .message
            .as_deref()
            .map(|m| format!(": {m}"))
            .unwrap_or_default();
        self.debug(
            port,
            format!("AutoBIN-Empfang {what}: {}{why}", r.info.name),
        );
        self.emit_transfer(id, &r.info);
        if remaining > 0 {
            self.send_autobin_abort(id);
        }
    }

    /// `#ABORT#` an die Gegenstelle, immer als ein eigener Frame (geteilt
    /// gälte es dort als Daten). Ohne Verbindung entfällt es.
    pub(super) fn send_autobin_abort(&mut self, id: SessionId) {
        if self.send_check(id, false).is_ok() {
            self.link_send_marker(id, ABORT_FRAME);
        }
    }

    // --- Senden ---

    /// Senden per AutoBIN (nach `prepare_tx`): Kopfzeile, Warten auf `#OK#`.
    pub(super) fn autobin_send(
        &mut self,
        id: SessionId,
        prep: TxPrep,
    ) -> Result<CommandReply, String> {
        let TxPrep {
            path,
            name,
            data,
            meta,
            compression,
            comp_by_us,
            temp,
            port,
        } = prep;
        let header = send_header(
            data.len() as u64,
            crc_thp(0, &data),
            file_dos_time(&meta),
            &name,
        );
        if let Err(e) = self.send_hidden(id, &format!("{}\n", header.format())) {
            if comp_by_us {
                let _ = self.send_hidden_comp(id, false);
            }
            return Err(e);
        }
        let now = self.now_ms();
        let info = TransferInfo {
            protocol: TransferProtocol::AutoBin,
            direction: TransferDirection::Tx,
            name: header.name.clone(),
            path: path.to_string_lossy().into_owned(),
            size: header.len,
            done: 0,
            state: TransferState::Waiting,
            crc_ok: None,
            message: None,
            resumable: false,
            incomplete: None,
        };
        let deadline = now + self.xfer_timeout();
        if let Some(s) = self.sessions.get_mut(&id) {
            s.xfer = Some(Xfer::Tx(Box::new(TxXfer {
                info: info.clone(),
                data,
                sent: 0,
                inflight: VecDeque::new(),
                phase: TxPhase::Waiting { deadline },
                comp_by_us,
                temp,
                last_progress: now,
            })));
        }
        self.debug(
            port,
            format!(
                "AutoBIN-Senden: {} ({} Bytes, {compression:?}) – warte auf #OK#",
                info.name, info.size
            ),
        );
        self.emit_transfer(id, &info);
        Ok(CommandReply::None)
    }

    /// Antwort-Zeile der Gegenstelle; `#OK#` und `#NO#` wirken nur beim
    /// Warten auf `#OK#`, `#ABORT#` bis zum Ende.
    pub(super) fn tx_answer(&mut self, id: SessionId, a: Answer) {
        let now = self.now_ms();
        let Some(Xfer::Tx(t)) = self.sessions.get_mut(&id).and_then(|s| s.xfer.as_mut()) else {
            return;
        };
        if t.phase == TxPhase::Running {
            if a == Answer::Abort {
                // Kein `//COMP 0`: Die Gegenstelle verschluckt eventuell
                // noch schon gesendete Blöcke und die Zeile mit. Nur hier aus.
                let unfinished = t.unfinished();
                let by_us = self.take_comp_by_us(id);
                self.tx_end(id, TransferState::Failed, Some(MSG_PEER_ABORT.into()));
                if unfinished {
                    self.send_autobin_abort(id);
                }
                if by_us {
                    self.comp_off_local(id);
                }
            }
            return;
        }
        match a {
            Answer::Ok => {
                t.phase = TxPhase::Running;
                t.info.state = TransferState::Running;
                t.last_progress = now;
                let info = t.info.clone();
                self.emit_transfer(id, &info);
                self.tx_pump(id);
            }
            Answer::No => self.tx_end(
                id,
                TransferState::Failed,
                Some("Gegenstelle lehnt ab (#NO#)".into()),
            ),
            Answer::Abort => {
                self.tx_end(id, TransferState::Failed, Some(MSG_PEER_ABORT.into()));
            }
        }
    }

    /// Übergibt Blöcke, bis 4 unbestätigt sind oder alles übergeben ist.
    fn tx_pump(&mut self, id: SessionId) {
        loop {
            let Some(Xfer::Tx(t)) = self.sessions.get_mut(&id).and_then(|s| s.xfer.as_mut()) else {
                return;
            };
            if t.phase != TxPhase::Running
                || t.inflight.len() >= MAX_INFLIGHT
                || t.sent >= t.data.len()
            {
                return;
            }
            let end = (t.sent + BLOCK).min(t.data.len());
            let block = t.data[t.sent..end].to_vec();
            match self.link_send(id, &block) {
                Ok(sid) => {
                    let Some(Xfer::Tx(t)) =
                        self.sessions.get_mut(&id).and_then(|s| s.xfer.as_mut())
                    else {
                        return;
                    };
                    t.sent = end;
                    t.inflight.push_back((sid, block.len()));
                }
                Err(e) => {
                    self.tx_end(id, TransferState::Failed, Some(e));
                    return;
                }
            }
        }
    }

    /// Zustellung `sid`: gehört sie zu einem Block, zählt der Fortschritt
    /// und es geht weiter (`true` = verschluckt, nicht melden).
    pub(super) fn autobin_delivered(&mut self, id: SessionId, sid: u64) -> bool {
        let now = self.now_ms();
        let Some(Xfer::Tx(t)) = self.sessions.get_mut(&id).and_then(|s| s.xfer.as_mut()) else {
            return false;
        };
        let Some(i) = t.inflight.iter().position(|(s, _)| *s == sid) else {
            return false;
        };
        // Zustellungen kommen in Reihenfolge; ältere gelten mit.
        for (_, len) in t.inflight.drain(..=i) {
            t.info.done += len as u64;
        }
        if t.info.done >= t.info.size && t.sent >= t.data.len() {
            self.tx_end(id, TransferState::Done, None);
            return true;
        }
        if now.saturating_sub(t.last_progress) >= PROGRESS_MS {
            t.last_progress = now;
            let info = t.info.clone();
            self.emit_transfer(id, &info);
        }
        self.tx_pump(id);
        true
    }

    /// Senden beenden: Ereignis, temporäres ZIP löschen, //COMP aus (wenn
    /// für die Übertragung eingeschaltet).
    pub(super) fn tx_end(&mut self, id: SessionId, state: TransferState, msg: Option<String>) {
        let Some(s) = self.sessions.get_mut(&id) else {
            return;
        };
        let Some(Xfer::Tx(mut t)) = s.xfer.take() else {
            return;
        };
        s.scan = LineScan::default();
        // Zustellungen noch unbestätigter Blöcke gehören niemandem mehr.
        s.hidden_sends
            .extend(t.inflight.drain(..).map(|(sid, _)| sid));
        let port = s.port;
        let connected = matches!(
            s.link.state(),
            LinkState::Connected | LinkState::TimerRecovery
        );
        if let Some(tmp) = t.temp.take() {
            if let Err(e) = tmp.close() {
                self.debug(port, format!("Temp-Ordner nicht gelöscht: {e}"));
            }
        }
        t.info.state = state;
        t.info.message = msg;
        let what = match state {
            TransferState::Done => "fertig",
            TransferState::Aborted => "abgebrochen",
            _ => "fehlgeschlagen",
        };
        let why = t
            .info
            .message
            .as_deref()
            .map(|m| format!(": {m}"))
            .unwrap_or_default();
        self.debug(port, format!("AutoBIN-Senden {what}: {}{why}", t.info.name));
        self.emit_transfer(id, &t.info);
        if t.comp_by_us && connected && self.sessions.get(&id).is_some_and(|s| s.comp) {
            if let Err(e) = self.send_hidden_comp(id, false) {
                self.debug(port, format!("//COMP 0 nicht gesendet: {e}"));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn feed_all(scan: &mut LineScan, data: &[u8]) -> Vec<(Vec<u8>, bool)> {
        let mut out = Vec::new();
        let mut pos = 0;
        while pos < data.len() {
            let (n, l) = scan.feed(&data[pos..]);
            pos += n;
            out.extend(l);
        }
        out
    }

    #[test]
    fn line_scan_keeps_hash_lines_over_frames() {
        let mut s = LineScan::default();
        assert!(feed_all(&mut s, b"Hallo\r#BI")
            .iter()
            .all(|(l, _)| l.is_empty()));
        let l = feed_all(&mut s, b"N#12#x\r\n#OK#\nText #BIN#1\r");
        assert_eq!(
            l,
            vec![
                (b"#BIN#12#x".to_vec(), true),
                (b"#OK#".to_vec(), false),
                (Vec::new(), true)
            ]
        );
    }

    #[test]
    fn line_scan_ignores_overlong_lines() {
        let mut s = LineScan::default();
        let mut long = b"#BIN#5#".to_vec();
        long.extend(std::iter::repeat_n(b'a', 600));
        long.push(b'\r');
        assert_eq!(feed_all(&mut s, &long), vec![(Vec::new(), true)]);
    }

    #[test]
    fn answers_are_recognized() {
        assert_eq!(parse_answer(b"#OK#"), Some(Answer::Ok));
        assert_eq!(parse_answer(b" #ok# 12"), Some(Answer::Ok));
        assert_eq!(parse_answer(b"#NO#"), Some(Answer::No));
        assert_eq!(parse_answer(b"#Abort#"), Some(Answer::Abort));
        assert_eq!(parse_answer(b"#OK"), None);
        assert_eq!(parse_answer(b"x #OK#"), None);
    }

    #[test]
    fn header_only_at_line_start() {
        assert_eq!(parse_header(b"#BIN#5#|1#x").map(|h| h.len), Some(5));
        assert!(parse_header(b" #BIN#5").is_none());
        assert!(parse_header(b"#BIN#").is_none());
    }

    #[test]
    fn header_name_has_no_separator() {
        assert_eq!(header_name(Path::new("a#b.txt")), "a_b.txt");
        assert_eq!(header_name(Path::new("dir/bild.jpg")), "bild.jpg");
    }

    #[test]
    fn info_json_is_lowercase() {
        let i = TransferInfo {
            protocol: TransferProtocol::AutoBin,
            direction: TransferDirection::Rx,
            name: "a.bin".into(),
            path: "/x/a.bin".into(),
            size: 5,
            done: 0,
            state: TransferState::Waiting,
            crc_ok: None,
            message: None,
            resumable: false,
            incomplete: None,
        };
        let j = serde_json::to_string(&i).unwrap();
        assert_eq!(
            j,
            r#"{"protocol":"autobin","direction":"rx","name":"a.bin","path":"/x/a.bin","size":5,"done":0,"state":"waiting","crc_ok":null,"message":null,"resumable":false}"#
        );
        assert_eq!(
            serde_json::to_string(&super::super::TxCompression::Huffman).unwrap(),
            r#""huffman""#
        );
        assert_eq!(
            serde_json::from_str::<super::super::TxCompression>(r#""zip""#).unwrap(),
            super::super::TxCompression::Zip
        );
    }

    // --- Engine ohne Netz: Empfangszerlegung, Fristen, Abbruch ---

    use super::super::testkit::*;
    use super::super::{TxCompression, MAX_SEND_BYTES, MSG_TX_BUSY, TRANSFER_TIMEOUT_MS};
    use crate::engine::Event;

    fn header(data: &[u8], name: &str) -> String {
        BinHeader {
            len: data.len() as u64,
            crc: Some(crc_thp(0, data)),
            dos_time: None,
            name: name.into(),
        }
        .format()
    }

    #[tokio::test]
    async fn header_and_data_in_one_frame() {
        let mut t = engine(true);
        let data = b"AB\r#BIN#9\r//COMP 1\rCD\x00\xff";
        let mut frame = format!("Hallo\r{}\r", header(data, "test.bin")).into_bytes();
        frame.extend_from_slice(data);
        frame.extend_from_slice(b"Rest\r");
        t.e.rx_stream(t.id, &frame);
        let ev = t.events();
        assert_eq!(
            text_of(&ev),
            format!("Hallo\n{}\nRest\n", header(data, "test.bin"))
        );
        assert_eq!(
            states(&ev),
            vec![
                TransferState::Waiting,
                TransferState::Running,
                TransferState::Done
            ]
        );
        let last = transfers(&ev).pop().unwrap();
        assert_eq!(last.crc_ok, Some(true));
        assert_eq!(last.done, data.len() as u64);
        assert_eq!(std::fs::read(t.dir.path().join("test.bin")).unwrap(), data);
        assert!(!t.dir.path().join("test.bin.part").exists());
        assert!(sent(&ev).iter().any(|s| s == "#OK#\n"), "{:?}", sent(&ev));
        assert!(!ev.iter().any(|e| matches!(e, Event::Compression { .. })));
        assert!(t.e.sessions[&t.id].xfer.is_none());
    }

    #[tokio::test]
    async fn header_split_and_crlf_and_data_over_frames() {
        let mut t = engine(true);
        let data: Vec<u8> = (0..=255u8).cycle().take(700).collect();
        let h = header(&data, "teil.bin");
        let (h1, h2) = h.split_at(7);
        t.e.rx_stream(t.id, h1.as_bytes());
        t.e.rx_stream(t.id, format!("{h2}\r\n").as_bytes());
        for c in data.chunks(256) {
            t.e.rx_stream(t.id, c);
        }
        t.e.rx_stream(t.id, b"BIN-RX OK\r");
        let ev = t.events();
        assert_eq!(text_of(&ev), format!("{h}\nBIN-RX OK\n"));
        assert_eq!(transfers(&ev).pop().unwrap().crc_ok, Some(true));
        assert_eq!(std::fs::read(t.dir.path().join("teil.bin")).unwrap(), data);
    }

    #[tokio::test]
    async fn wrong_crc_keeps_file_and_names_stay_in_folder() {
        let mut t = engine(true);
        t.e.rx_stream(t.id, b"#BIN#3#|12345#..\\..\\x\rabc");
        let ev = t.events();
        let last = transfers(&ev).pop().unwrap();
        assert_eq!(last.state, TransferState::Done);
        assert_eq!(last.crc_ok, Some(false));
        assert!(last.message.is_some());
        assert_eq!(std::fs::read(t.dir.path().join("x")).unwrap(), b"abc");
        // Gleicher Name noch einmal: `x (2)`; ohne CRC: `crc_ok` None.
        t.e.rx_stream(t.id, b"#BIN#2#C:\\Windows\\x\rde");
        let ev = t.events();
        let last = transfers(&ev).pop().unwrap();
        assert_eq!(last.crc_ok, None);
        assert_eq!(last.name, "x (2)");
        assert_eq!(std::fs::read(t.dir.path().join("x (2)")).unwrap(), b"de");
        let n = std::fs::read_dir(t.dir.path()).unwrap().count();
        assert_eq!(n, 2);
    }

    #[tokio::test]
    async fn hash_in_received_name_is_kept() {
        let mut t = engine(true);
        t.e.rx_stream(t.id, b"#BIN#3#|12345#$5A3B2C1D#C#.pdf\rabc");
        let last = transfers(&t.events()).pop().unwrap();
        assert_eq!(last.state, TransferState::Done);
        assert_eq!(last.name, "C#.pdf");
        assert_eq!(std::fs::read(t.dir.path().join("C#.pdf")).unwrap(), b"abc");
    }

    #[tokio::test]
    async fn received_part_names_are_neutralised() {
        // Gemeinsame Namensregel (`safe_name`): AutoBIN legt keine Datei an,
        // die wie eine Teildatei oder deren Begleitdatei heißt.
        let mut t = engine(true);
        t.e.rx_stream(t.id, b"#BIN#3#x.bin.part\rabc");
        let last = transfers(&t.events()).pop().unwrap();
        assert_eq!(last.state, TransferState::Done);
        assert_eq!(last.name, "x.bin.part_");
        t.e.rx_stream(t.id, b"#BIN#2#x.bin.PART.json\rde");
        let last = transfers(&t.events()).pop().unwrap();
        assert_eq!(last.state, TransferState::Done);
        assert_eq!(last.name, "x.bin.PART.json_");
        let d = t.dir.path();
        assert_eq!(std::fs::read(d.join("x.bin.part_")).unwrap(), b"abc");
        assert_eq!(std::fs::read(d.join("x.bin.PART.json_")).unwrap(), b"de");
        assert!(!d.join("x.bin.part").exists());
        assert_eq!(std::fs::read_dir(d).unwrap().count(), 2);
    }

    #[tokio::test]
    async fn receive_off_leaves_header_as_text() {
        let mut t = engine(false);
        t.e.rx_stream(t.id, b"#BIN#3#|1#a.bin\rabc\r");
        let ev = t.events();
        assert_eq!(text_of(&ev), "#BIN#3#|1#a.bin\nabc\n");
        assert!(transfers(&ev).is_empty());
        assert!(sent(&ev).is_empty());
        assert_eq!(std::fs::read_dir(t.dir.path()).unwrap().count(), 0);
    }

    #[tokio::test]
    async fn header_not_at_line_start_is_text() {
        let mut t = engine(true);
        t.e.rx_stream(t.id, b"x #BIN#3#a\rabc\r");
        let ev = t.events();
        assert!(transfers(&ev).is_empty());
        assert_eq!(text_of(&ev), "x #BIN#3#a\nabc\n");
    }

    #[tokio::test]
    async fn abort_swallows_rest_then_text() {
        let mut t = engine(true);
        t.e.rx_stream(t.id, b"#BIN#10#a.bin\r12345");
        assert!(t.dir.path().join("a.bin.part").exists());
        t.e.abort_transfer(t.id).unwrap();
        assert!(!t.dir.path().join("a.bin.part").exists());
        t.e.rx_stream(t.id, b"678");
        t.e.rx_stream(t.id, b"90Text\r");
        let ev = t.events();
        assert_eq!(text_of(&ev), "#BIN#10#a.bin\nText\n");
        assert_eq!(sent(&ev), vec!["#OK#\n", "#ABORT#\n"]);
        assert_eq!(states(&ev).last(), Some(&TransferState::Aborted));
        assert_eq!(std::fs::read_dir(t.dir.path()).unwrap().count(), 0);
    }

    #[tokio::test(start_paused = true)]
    async fn text_after_abort_when_peer_stops() {
        // Die Gegenstelle beachtet #ABORT#: Der Rest kommt nicht mehr.
        let mut t = engine(true);
        t.e.rx_stream(t.id, b"#BIN#1000#a.bin\r12345");
        t.e.abort_transfer(t.id).unwrap();
        t.e.rx_stream(t.id, b"noch unterwegs");
        tokio::time::advance(std::time::Duration::from_millis(ABORT_QUIET_MS - 1)).await;
        t.e.tick();
        assert!(t.e.sessions[&t.id].xfer.is_some());
        tokio::time::advance(std::time::Duration::from_millis(2)).await;
        t.e.tick();
        assert!(t.e.sessions[&t.id].xfer.is_none());
        t.e.rx_stream(t.id, b"danach\r");
        assert_eq!(text_of(&t.events()), "#BIN#1000#a.bin\ndanach\n");
    }

    #[tokio::test]
    async fn text_right_after_the_senders_abort_frame() {
        let mut t = engine(true);
        t.e.rx_stream(t.id, b"#BIN#1000#a.bin\r12345");
        t.e.abort_transfer(t.id).unwrap();
        t.e.rx_stream(t.id, b"noch unterwegs");
        t.e.rx_stream(t.id, b"#ABORT#\r");
        t.e.rx_stream(t.id, b"danach\r");
        let ev = t.events();
        assert_eq!(text_of(&ev), "#BIN#1000#a.bin\ndanach\n");
        assert_eq!(sent(&ev), vec!["#OK#\n", "#ABORT#\n"]);
    }

    #[tokio::test]
    async fn abort_frame_of_sender_ends_receive() {
        let mut t = engine(true);
        t.e.rx_stream(t.id, b"#BIN#1000#a.bin\r12345");
        t.e.rx_stream(t.id, b"#ABORT#\r");
        t.e.rx_stream(t.id, b"danach\r");
        let ev = t.events();
        let last = transfers(&ev).pop().unwrap();
        assert_eq!(last.state, TransferState::Failed);
        assert_eq!(last.message.as_deref(), Some(MSG_PEER_ABORT));
        assert_eq!(text_of(&ev), "#BIN#1000#a.bin\ndanach\n");
        // Keine Antwort darauf.
        assert_eq!(sent(&ev), vec!["#OK#\n"]);
        assert_eq!(std::fs::read_dir(t.dir.path()).unwrap().count(), 0);
    }

    #[tokio::test]
    async fn abort_frame_in_automation_is_data() {
        let mut t = engine(true);
        let s = t.e.sessions.get_mut(&t.id).unwrap();
        s.automation = true;
        s.automation_didadit = true;
        let data = b"abc#ABORT#\rfalscher Text der Box\r";
        t.e.automation_rx(t.id, format!("{}\r", header(data, "a.bin")).as_bytes());
        t.events();
        for part in [&data[..3], &data[3..11], &data[11..]] {
            t.e.automation_rx(t.id, part);
        }
        let ev = t.events();
        let last = transfers(&ev).pop().unwrap();
        assert_eq!((last.state, last.crc_ok), (TransferState::Done, Some(true)));
        assert_eq!(text_of(&ev), "");
    }

    #[tokio::test]
    async fn abort_text_inside_a_data_frame_is_data() {
        let mut t = engine(true);
        let data = b"x\r#ABORT#\ry";
        t.e.rx_stream(t.id, format!("{}\r", header(data, "a.bin")).as_bytes());
        t.e.rx_stream(t.id, data);
        let last = transfers(&t.events()).pop().unwrap();
        assert_eq!((last.state, last.crc_ok), (TransferState::Done, Some(true)));
    }

    #[tokio::test]
    async fn abort_text_right_after_the_header_is_data() {
        let mut t = engine(true);
        let mut frame = format!("{}\r", header(ABORT_FRAME, "a.bin")).into_bytes();
        frame.extend_from_slice(ABORT_FRAME);
        t.e.rx_stream(t.id, &frame);
        let last = transfers(&t.events()).pop().unwrap();
        assert_eq!((last.state, last.crc_ok), (TransferState::Done, Some(true)));
        // Auch ohne CRC: Nur ein ganzer Frame bricht ab.
        t.e.rx_stream(t.id, b"#BIN#20#b.bin\r#ABORT#\r");
        let last = transfers(&t.events()).pop().unwrap();
        assert_eq!((last.state, last.done), (TransferState::Running, 8));
    }

    #[tokio::test]
    async fn abort_text_as_last_frame_is_data_if_the_crc_fits() {
        let mut t = engine(true);
        let data = b"abc#ABORT#\r";
        t.e.rx_stream(t.id, format!("{}\r", header(data, "a.bin")).as_bytes());
        t.e.rx_stream(t.id, b"abc");
        t.e.rx_stream(t.id, ABORT_FRAME);
        let last = transfers(&t.events()).pop().unwrap();
        assert_eq!((last.state, last.crc_ok), (TransferState::Done, Some(true)));
        // Andere CRC: wirklich ein Abbruch, 8 Bytes vor dem Ende.
        t.e.rx_stream(
            t.id,
            format!("{}\r", header(b"abc12345678", "b.bin")).as_bytes(),
        );
        t.e.rx_stream(t.id, b"abc");
        t.e.rx_stream(t.id, ABORT_FRAME);
        let last = transfers(&t.events()).pop().unwrap();
        assert_eq!(last.state, TransferState::Failed);
    }

    #[tokio::test(start_paused = true)]
    async fn receive_timeout_after_120_s() {
        let mut t = engine(true);
        t.e.rx_stream(t.id, b"#BIN#10#a.bin\r123");
        // `#OK#` ist bestätigt, sonst wartete `#ABORT#` im Link.
        assert_eq!(queued(&mut t), vec!["#OK#\n"]);
        assert_eq!(
            t.e.sessions[&t.id].xfer.as_ref().and_then(Xfer::deadline),
            Some(t.e.now_ms() + TRANSFER_TIMEOUT_MS)
        );
        tokio::time::advance(std::time::Duration::from_millis(TRANSFER_TIMEOUT_MS - 1)).await;
        t.e.tick();
        assert!(t.e.sessions[&t.id].xfer.is_some());
        tokio::time::advance(std::time::Duration::from_millis(2)).await;
        t.e.tick();
        assert!(t.e.sessions[&t.id].xfer.is_none());
        assert!(!t.dir.path().join("a.bin.part").exists());
        t.e.rx_stream(t.id, b"danach\r");
        let ev = t.events();
        let last = transfers(&ev).pop().unwrap();
        assert_eq!(last.state, TransferState::Failed);
        assert!(last.message.unwrap().contains("120 s"));
        assert!(text_of(&ev).ends_with("danach\n"));
        assert_eq!(sent(&ev), vec!["#ABORT#\n"]);
    }

    #[tokio::test]
    async fn uncreatable_file_answers_no() {
        let mut t = engine(true);
        // Download-„Ordner“ ist eine Datei: nicht anlegbar.
        let f = t.dir.path().join("datei");
        std::fs::write(&f, b"x").unwrap();
        t.e.settings.transfer.download_dir = f.join("sub").to_string_lossy().into_owned();
        t.e.rx_stream(t.id, b"#BIN#3#a.bin\rabc\r");
        let ev = t.events();
        assert!(sent(&ev).iter().any(|s| s == "#NO#\n"), "{:?}", sent(&ev));
        assert_eq!(states(&ev), vec![TransferState::Failed]);
        // Daten bleiben Text (die Gegenstelle sendet nach #NO# nichts).
        assert!(text_of(&ev).ends_with("abc\n"));
    }

    #[tokio::test]
    async fn oversized_announcement_answers_no() {
        let mut t = engine(true);
        let line = format!("#BIN#{}#gross.bin\r", MAX_RECEIVE_BYTES + 1);
        t.e.rx_stream(t.id, line.as_bytes());
        let ev = t.events();
        assert!(sent(&ev).iter().any(|s| s == "#NO#\n"), "{:?}", sent(&ev));
        let last = transfers(&ev).pop().unwrap();
        assert_eq!(last.state, TransferState::Failed);
        assert!(last.message.unwrap().contains("Grenze"));
        assert!(!t.dir.path().join("gross.bin.part").exists());
    }

    #[tokio::test(start_paused = true)]
    async fn send_waits_for_ok_then_blocks_no_and_timeout() {
        let mut t = engine(true);
        let src = t.dir.path().join("quelle.txt");
        std::fs::write(&src, vec![b'x'; 5000]).unwrap();
        t.e.send_file(t.id, &src, TxCompression::None, TransferProtocol::AutoBin)
            .unwrap();
        // Zweite Übertragung und Text sind gesperrt.
        assert!(t
            .e
            .send_file(t.id, &src, TxCompression::None, TransferProtocol::AutoBin)
            .is_err());
        assert_eq!(t.e.send_user(t.id, "x\n"), Err(MSG_TX_BUSY.to_string()));
        let ev = t.events();
        let tx = sent(&ev);
        assert_eq!(tx.len(), 1);
        assert!(tx[0].starts_with("#BIN#5000#|"), "{tx:?}");
        assert!(tx[0].ends_with("#quelle.txt\n"), "{tx:?}");
        assert_eq!(states(&ev), vec![TransferState::Waiting]);
        // #OK# → Blöcke (Fenster des Links begrenzt die Frames).
        t.e.rx_stream(t.id, b"#ok#\r");
        let ev = t.events();
        assert_eq!(states(&ev), vec![TransferState::Running]);
        assert!(!sent(&ev).is_empty());
        match t.e.sessions[&t.id].xfer.as_ref() {
            Some(Xfer::Tx(x)) => {
                assert_eq!(x.inflight.len(), MAX_INFLIGHT);
                assert_eq!(x.sent, MAX_INFLIGHT * BLOCK);
            }
            _ => panic!("Senden erwartet"),
        }
        // Abbrechen: keine weiteren Blöcke, Hinweis.
        t.e.abort_transfer(t.id).unwrap();
        let ev = t.events();
        let last = transfers(&ev).pop().unwrap();
        assert_eq!(last.state, TransferState::Aborted);
        assert!(last.message.is_some());

        // #NO# → failed.
        t.e.send_file(t.id, &src, TxCompression::None, TransferProtocol::AutoBin)
            .unwrap();
        t.e.rx_stream(t.id, b"#NO#\r");
        let ev = t.events();
        assert_eq!(
            states(&ev),
            vec![TransferState::Waiting, TransferState::Failed]
        );
        // Keine Antwort → nach 120 s failed.
        t.e.send_file(t.id, &src, TxCompression::None, TransferProtocol::AutoBin)
            .unwrap();
        tokio::time::advance(std::time::Duration::from_millis(TRANSFER_TIMEOUT_MS + 1)).await;
        t.e.tick();
        let ev = t.events();
        let last = transfers(&ev).pop().unwrap();
        assert_eq!(last.state, TransferState::Failed);
        assert!(last.message.unwrap().contains("#OK#"));
        assert!(t.e.send_user(t.id, "wieder Text\n").is_ok());
    }

    #[tokio::test]
    async fn send_file_rejects_bad_files() {
        let mut t = engine(true);
        let leer = t.dir.path().join("leer.txt");
        std::fs::write(&leer, b"").unwrap();
        assert!(t
            .e
            .send_file(t.id, &leer, TxCompression::None, TransferProtocol::AutoBin)
            .is_err());
        let fehlt = t.dir.path().join("fehlt.txt");
        assert!(t
            .e
            .send_file(t.id, &fehlt, TxCompression::Zip, TransferProtocol::AutoBin)
            .is_err());
        assert!(t
            .e
            .send_file(
                t.id,
                t.dir.path(),
                TxCompression::None,
                TransferProtocol::AutoBin
            )
            .is_err());
        let gross = t.dir.path().join("gross.bin");
        let f = std::fs::File::create(&gross).unwrap();
        f.set_len(MAX_SEND_BYTES + 1).unwrap();
        drop(f);
        assert!(t
            .e
            .send_file(t.id, &gross, TxCompression::None, TransferProtocol::AutoBin)
            .is_err());
        assert!(t.e.sessions[&t.id].xfer.is_none());
    }

    #[tokio::test]
    async fn binary_never_switches_comp_or_starts_transfer() {
        let mut t = engine(true);
        let data = b"\r#BIN#9\r//COMP 1\r#OK#\r";
        let mut frame = format!("{}\r", header(data, "b.bin")).into_bytes();
        frame.extend_from_slice(data);
        t.e.rx_stream(t.id, &frame);
        let ev = t.events();
        assert!(!ev.iter().any(|e| matches!(e, Event::Compression { .. })));
        assert_eq!(
            states(&ev),
            vec![
                TransferState::Waiting,
                TransferState::Running,
                TransferState::Done
            ]
        );
        assert!(!t.e.sessions[&t.id].comp);
        assert_eq!(std::fs::read(t.dir.path().join("b.bin")).unwrap(), data);
    }

    // --- Nacharbeiten aus der Prüfung ---

    /// Engine mit `#OK#` laufender Sende-Übertragung (5000 B).
    fn running_tx(t: &mut T) -> Vec<u64> {
        let src = t.dir.path().join("q.bin");
        std::fs::write(&src, vec![b'x'; 5000]).unwrap();
        t.e.send_file(t.id, &src, TxCompression::None, TransferProtocol::AutoBin)
            .unwrap();
        t.e.rx_stream(t.id, b"#OK#\r");
        t.events();
        match t.e.sessions[&t.id].xfer.as_ref() {
            Some(Xfer::Tx(x)) => x.inflight.iter().map(|(s, _)| *s).collect(),
            _ => panic!("Senden erwartet"),
        }
    }

    /// Was noch im Link wartet, als Texte: bestätigt reihum jede Nummer
    /// (N(R) außerhalb des Fensters ignoriert der Link).
    fn queued(t: &mut T) -> Vec<String> {
        let id = t.id;
        let mut out = Vec::new();
        for i in 0..200u8 {
            let l = &t.e.sessions[&id].link;
            let ack = hamterm_ax25::Frame {
                addr: hamterm_ax25::Address {
                    dest: l.local().clone(),
                    src: l.remote().clone(),
                    digis: vec![],
                    command: false,
                },
                control: hamterm_ax25::Control::RR {
                    nr: i % 8,
                    pf: false,
                },
                pid: None,
                info: vec![],
            };
            let now = t.e.now_ms();
            let o = t.e.sessions.get_mut(&id).unwrap().link.receive(&ack, now);
            t.e.handle_outputs(id, o);
            out.extend(sent(&t.events()));
        }
        out
    }

    #[tokio::test]
    async fn abort_of_send_goes_out_after_the_queued_blocks() {
        let mut t = engine(true);
        running_tx(&mut t);
        t.e.abort_transfer(t.id).unwrap();
        let tx = queued(&mut t);
        assert_eq!(tx.last().map(String::as_str), Some("#ABORT#\n"), "{tx:?}");
        assert_eq!(tx.iter().filter(|s| s.contains('#')).count(), 1);
    }

    #[tokio::test]
    async fn abort_goes_out_in_one_frame_with_a_tiny_paclen() {
        for comp in [false, true] {
            let mut t = engine(true);
            let s = t.e.sessions.get_mut(&t.id).unwrap();
            s.comp = comp;
            let params = hamterm_ax25::LinkParams {
                paclen: 7,
                ..s.link.params().clone()
            };
            // Neuer Link mit kleinem Paclen, verbunden durch UA.
            let (local, remote) = (s.link.local().clone(), s.link.remote().clone());
            let mut link = hamterm_ax25::Link::new(local.clone(), remote.clone(), vec![], params);
            link.connect(0);
            link.receive(
                &hamterm_ax25::Frame {
                    addr: hamterm_ax25::Address {
                        dest: local,
                        src: remote,
                        digis: vec![],
                        command: false,
                    },
                    control: hamterm_ax25::Control::UA { f: true },
                    pid: None,
                    info: vec![],
                },
                0,
            );
            s.link = SessionLink::Ax25(link);
            t.e.send_autobin_abort(t.id);
            // Mit //COMP ungepackt hinter der Kennung 255, weil das kürzer ist.
            let want = if comp { "ÿ#ABORT#\n" } else { "#ABORT#\n" };
            assert_eq!(sent(&t.events()), vec![want]);
        }
    }

    #[tokio::test]
    async fn abort_before_ok_is_sent() {
        let mut t = engine(true);
        let src = t.dir.path().join("q.bin");
        std::fs::write(&src, b"abc").unwrap();
        t.e.send_file(t.id, &src, TxCompression::None, TransferProtocol::AutoBin)
            .unwrap();
        t.events();
        t.e.abort_transfer(t.id).unwrap();
        assert_eq!(sent(&t.events()), vec!["#ABORT#\n"]);
    }

    #[tokio::test]
    async fn no_abort_line_when_all_bytes_are_handed_over() {
        // Die Gegenstelle bekommt die Datei noch ganz und ist dann im Text.
        let mut t = engine(true);
        let src = t.dir.path().join("q.bin");
        std::fs::write(&src, b"abc").unwrap();
        t.e.send_file(t.id, &src, TxCompression::None, TransferProtocol::AutoBin)
            .unwrap();
        t.e.rx_stream(t.id, b"#OK#\r");
        t.e.abort_transfer(t.id).unwrap();
        let ev = t.events();
        assert_eq!(states(&ev).last(), Some(&TransferState::Aborted));
        assert!(sent(&ev).iter().all(|s| s != "#ABORT#\n"));
    }

    #[tokio::test]
    async fn abort_line_of_receiver_stops_send() {
        let mut t = engine(true);
        let sids = running_tx(&mut t);
        // Andere Zeilen ändern nichts.
        t.e.rx_stream(t.id, b"Hallo\r#NO#\r");
        assert!(t.e.sessions[&t.id].xfer.is_some());
        t.e.rx_stream(t.id, b"#ABO");
        t.e.rx_stream(t.id, b"RT#\r");
        let ev = t.events();
        let last = transfers(&ev).pop().unwrap();
        assert_eq!(last.state, TransferState::Failed);
        assert_eq!(last.message.as_deref(), Some(MSG_PEER_ABORT));
        assert!(t.e.sessions[&t.id].xfer.is_none());
        // Keine weiteren Blöcke, am Ende einmal #ABORT#, Text geht wieder.
        let out = sids
            .iter()
            .map(|s| hamterm_ax25::LinkOutput::Delivered(hamterm_ax25::SendId(*s)))
            .collect();
        t.e.handle_outputs(t.id, out);
        assert!(t.e.sessions[&t.id].xfer.is_none());
        let tx = queued(&mut t);
        assert_eq!(tx.last().map(String::as_str), Some("#ABORT#\n"), "{tx:?}");
        assert_eq!(tx.iter().filter(|s| s.contains('#')).count(), 1);
        assert!(t.e.send_user(t.id, "wieder Text\n").is_ok());
    }

    #[tokio::test]
    async fn late_block_delivery_after_abort_is_not_reported() {
        let mut t = engine(true);
        let sids = running_tx(&mut t);
        assert_eq!(sids.len(), MAX_INFLIGHT);
        t.e.abort_transfer(t.id).unwrap();
        let out = sids
            .iter()
            .map(|s| hamterm_ax25::LinkOutput::Delivered(hamterm_ax25::SendId(*s)))
            .collect();
        t.e.handle_outputs(t.id, out);
        let ev = t.events();
        assert!(
            !ev.iter().any(|e| matches!(e, Event::Delivered { .. })),
            "{ev:#?}"
        );
    }

    #[tokio::test]
    async fn disconnect_during_send_fails_transfer_and_stops_blocks() {
        let mut t = engine(true);
        running_tx(&mut t);
        t.e.disconnect(t.id).unwrap();
        let ev = t.events();
        let last = transfers(&ev).pop().unwrap();
        assert_eq!(last.state, TransferState::Failed);
        assert_eq!(last.message.as_deref(), Some("Verbindung wird getrennt"));
        assert!(t.e.sessions[&t.id].xfer.is_none());
        // Kein //COMP 0, keine weiteren Blöcke.
        assert!(sent(&ev).iter().all(|s| !s.contains("//COMP")));
    }

    // --- Nacharbeiten aus der Gesamtprüfung ---

    #[test]
    fn long_name_header_fits_openbcm_field() {
        let name = format!("{}.zip", "n".repeat(100));
        let h = send_header(MAX_SEND_BYTES, 65535, 0xFFFF_FFFF, &name);
        let line = h.format();
        assert!(line.len() <= MAX_HEADER_LINE, "{} {line}", line.len());
        assert!(h.name.ends_with(".zip"), "{}", h.name);
        assert!(h.name.starts_with("nnnnnnnn"));
        assert_eq!(BinHeader::parse(&line), Some(h));
        // Umlaute: Bytes zählen, nicht Zeichen.
        let h = send_header(5, 1, 2, &format!("{}.txt", "ö".repeat(60)));
        assert!(h.format().len() <= MAX_HEADER_LINE);
        assert!(h.name.ends_with(".txt"));
        // Kurze Namen bleiben.
        assert_eq!(send_header(5, 1, 2, "bild.jpg").name, "bild.jpg");
    }

    #[tokio::test]
    async fn long_file_name_is_shortened_in_sent_header() {
        let mut t = engine(true);
        let src = t.dir.path().join(format!("{}.txt", "L".repeat(100)));
        std::fs::write(&src, b"Inhalt").unwrap();
        t.e.send_file(t.id, &src, TxCompression::None, TransferProtocol::AutoBin)
            .unwrap();
        let ev = t.events();
        let tx = sent(&ev);
        assert_eq!(tx.len(), 1);
        let line = tx[0].trim_end();
        assert!(line.len() <= MAX_HEADER_LINE, "{line}");
        assert!(line.ends_with(".txt"), "{line}");
        assert_eq!(transfers(&ev)[0].name, BinHeader::parse(line).unwrap().name);
    }

    /// `//COMP 0` selbst gesendet: Frames der Gegenstelle werden weiter
    /// entpackt, bis die Zeile bestätigt ist – auch `Data` desselben
    /// I-Frames nach seinem `Delivered`.
    #[tokio::test]
    async fn own_comp_off_keeps_unpacking_until_delivered() {
        use crate::transfer::huffman;
        use hamterm_ax25::{LinkOutput, SendId};
        let mut t = engine(true);
        t.e.set_compression(t.id, true).unwrap();
        t.e.set_compression(t.id, false).unwrap();
        let sid = t.e.sessions[&t.id].comp_rx_until.expect("Nachlauf");
        assert!(!t.e.sessions[&t.id].comp);
        t.events();
        // Noch gepackt von der Gegenstelle.
        let packed = huffman::compress(b"gepackt 1\r");
        t.e.handle_outputs(t.id, vec![LinkOutput::Data(packed)]);
        // Bestätigung und gepackte Antwort im selben I-Frame.
        let packed = huffman::compress(b"BIN-RX OK\r");
        t.e.handle_outputs(
            t.id,
            vec![LinkOutput::Delivered(SendId(sid)), LinkOutput::Data(packed)],
        );
        assert_eq!(t.e.sessions[&t.id].comp_rx_until, None);
        // Danach ungepackt.
        t.e.handle_outputs(t.id, vec![LinkOutput::Data(b"roh\r".to_vec())]);
        let ev = t.events();
        assert_eq!(text_of(&ev), "gepackt 1\nBIN-RX OK\nroh\n");
    }

    #[tokio::test]
    async fn peer_comp_off_ends_drain() {
        let mut t = engine(true);
        t.e.set_compression(t.id, true).unwrap();
        t.e.set_compression(t.id, false).unwrap();
        assert!(t.e.sessions[&t.id].comp_rx_until.is_some());
        let packed = crate::transfer::huffman::compress(b"//COMP 0\r");
        t.e.handle_outputs(t.id, vec![hamterm_ax25::LinkOutput::Data(packed)]);
        assert_eq!(t.e.sessions[&t.id].comp_rx_until, None);
    }

    /// Engine mit `#OK#` laufender //COMP-Sende-Übertragung.
    fn running_huffman_tx(t: &mut T) {
        let src = t.dir.path().join("h.txt");
        std::fs::write(&src, b"Text ".repeat(1000)).unwrap();
        t.e.send_file(
            t.id,
            &src,
            TxCompression::Huffman,
            TransferProtocol::AutoBin,
        )
        .unwrap();
        assert!(t.e.sessions[&t.id].comp);
        t.e.rx_stream(t.id, b"#OK#\r");
        t.events();
    }

    #[tokio::test]
    async fn abort_huffman_send_sends_no_comp_off() {
        let mut t = engine(true);
        running_huffman_tx(&mut t);
        t.e.abort_transfer(t.id).unwrap();
        let ev = t.events();
        assert!(
            sent(&ev).iter().all(|s| !s.contains("//COMP")),
            "{:?}",
            sent(&ev)
        );
        assert_eq!(states(&ev).last(), Some(&TransferState::Aborted));
        // Hier aus, Empfang wird weiter entpackt (Gegenstelle packt noch).
        assert!(!t.e.sessions[&t.id].comp);
        assert_eq!(t.e.sessions[&t.id].comp_rx_until, Some(u64::MAX));
        assert!(ev.iter().any(|e| matches!(
            e,
            Event::Compression {
                on: false,
                by_peer: false,
                ..
            }
        )));
    }

    #[tokio::test]
    async fn completed_huffman_send_switches_comp_off() {
        use hamterm_ax25::{LinkOutput, SendId};
        let mut t = engine(true);
        let src = t.dir.path().join("k.txt");
        std::fs::write(&src, b"kurz").unwrap();
        t.e.send_file(
            t.id,
            &src,
            TxCompression::Huffman,
            TransferProtocol::AutoBin,
        )
        .unwrap();
        t.e.rx_stream(t.id, b"#OK#\r");
        let sid = match t.e.sessions[&t.id].xfer.as_ref() {
            Some(Xfer::Tx(x)) => x.inflight.back().unwrap().0,
            _ => panic!("Senden erwartet"),
        };
        t.events();
        t.e.handle_outputs(t.id, vec![LinkOutput::Delivered(SendId(sid))]);
        let ev = t.events();
        assert_eq!(states(&ev).last(), Some(&TransferState::Done));
        assert!(!t.e.sessions[&t.id].comp);
        // `//COMP 0` ging gepackt hinaus, Nachlauf bis zu seiner Bestätigung.
        assert!(t.e.sessions[&t.id].comp_rx_until.is_some_and(|u| u > sid));
    }

    #[tokio::test]
    async fn comp_switch_refused_during_transfer() {
        let mut t = engine(true);
        t.e.rx_stream(t.id, b"#BIN#10#a.bin\r12");
        assert_eq!(
            t.e.set_compression(t.id, true),
            Err(MSG_TX_BUSY.to_string())
        );
        assert_eq!(
            t.e.send_user(t.id, "//COMP 1\n"),
            Err(MSG_TX_BUSY.to_string())
        );
        assert_eq!(
            t.e.send_user(t.id, "Hallo\n//comp on\n"),
            Err(MSG_TX_BUSY.to_string())
        );
        // Gleicher Zustand ist kein Umschalten; normaler Text geht.
        assert!(t.e.set_compression(t.id, false).is_ok());
        assert!(t.e.send_user(t.id, "Hallo\n").is_ok());
        assert!(!t.e.sessions[&t.id].comp);
        let ev = t.events();
        assert!(sent(&ev).iter().all(|s| !s.contains("//COMP")));
        // Nach der Übertragung wieder erlaubt.
        t.e.rx_stream(t.id, b"34567890");
        assert!(t.e.sessions[&t.id].xfer.is_none());
        assert!(t.e.set_compression(t.id, true).is_ok());
    }

    #[tokio::test]
    async fn disconnect_all_ends_receive_and_removes_part() {
        let mut t = engine(true);
        t.e.rx_stream(t.id, b"#BIN#10#a.bin\r123");
        assert!(t.dir.path().join("a.bin.part").exists());
        assert_eq!(t.e.disconnect_all(), 1);
        assert!(!t.dir.path().join("a.bin.part").exists());
        assert_eq!(std::fs::read_dir(t.dir.path()).unwrap().count(), 0);
        let ev = t.events();
        let last = transfers(&ev).pop().unwrap();
        assert_eq!(last.state, TransferState::Failed);
        assert_eq!(last.message.as_deref(), Some("Programmende"));
    }

    #[tokio::test]
    async fn disconnect_all_ends_zip_send_and_removes_temp() {
        let mut t = engine(true);
        let src = t.dir.path().join("z.txt");
        std::fs::write(&src, b"zip mich ".repeat(500)).unwrap();
        t.e.send_file(t.id, &src, TxCompression::Zip, TransferProtocol::AutoBin)
            .unwrap();
        t.e.rx_stream(t.id, b"#OK#\r");
        let temp = match t.e.sessions[&t.id].xfer.as_ref() {
            Some(Xfer::Tx(x)) => x.temp.as_ref().unwrap().path().to_path_buf(),
            _ => panic!("Senden erwartet"),
        };
        assert!(temp.join("z.txt.zip").exists());
        assert!(temp
            .file_name()
            .unwrap()
            .to_string_lossy()
            .starts_with("hamterm-tx-"));
        t.events();
        t.e.disconnect_all();
        assert!(!temp.exists());
        let ev = t.events();
        let last = transfers(&ev).pop().unwrap();
        assert_eq!(last.state, TransferState::Failed);
        assert_eq!(last.message.as_deref(), Some("Programmende"));
        assert!(t.e.sessions[&t.id].xfer.is_none());
    }

    #[tokio::test]
    async fn disconnect_all_huffman_send_sends_no_comp_off() {
        let mut t = engine(true);
        running_huffman_tx(&mut t);
        t.e.disconnect_all();
        let ev = t.events();
        assert!(sent(&ev).iter().all(|s| !s.contains("//COMP")));
        assert_eq!(states(&ev).last(), Some(&TransferState::Failed));
    }

    #[tokio::test]
    async fn comp_line_in_long_text_is_sent_alone() {
        let mut t = engine(true);
        let before = "a".repeat(300);
        let text = format!("{before}\n//COMP 1\nRest\n");
        t.e.send_user(t.id, &text).unwrap();
        let ev = t.events();
        let tx = sent(&ev);
        assert!(tx.iter().any(|s| s == "//COMP 1\n"), "{tx:?}");
        assert!(t.e.sessions[&t.id].comp);
        assert!(ev.iter().any(|e| matches!(
            e,
            Event::Compression {
                on: true,
                by_peer: false,
                ..
            }
        )));
    }
}
