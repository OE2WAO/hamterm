//! YAPP/YAPP-C als Zustandsautomaten (WA7MBL, OpenBCM-kompatibel;
//! Protokollwerte siehe `docs/protokolle/yapp.md`).
//!
//! Empfang: Ein Frame genau `05 01` (SI) startet den Empfang; Antwort RR.
//! HD → RT (YAPP-C, Header mit Datum) bzw. RF, oder RE bei passender
//! Teildatei; DT-Blöcke in `<Name>.part`, EF → AF, ET → AT und Datei fertig.
//! Nach Abbruch, Fehler, Zeitablauf oder Verbindungsende bleiben `.part` und
//! `.part.json` liegen (`resumable`).
//!
//! Senden (`YappTx`): SI als eigener Frame, Antwort im Textmodus suchen
//! (Text davor bleibt Text), HD immer mit Datum (YAPP-C anbieten), DT zu
//! 250 Bytes, EF → AF, ET → AT.

use std::collections::VecDeque;
use std::fs::File;
use std::io::Write;
use std::path::{Path, PathBuf};

use super::autobin::file_dos_time;
use super::{
    Drain, Machine, Out, Progress, Step, TransferDirection, TransferInfo, TransferProtocol,
    TransferState, TxPrep, Window, MAX_RECEIVE_BYTES, WINDOW_BYTES,
};
use crate::transfer::files::{self, OpenParts, PartClaim, PartMeta};
use crate::transfer::yapp::{
    build_cn, build_dt, build_hd, build_nr, build_re, Packet, StreamParser, AF, AT, CA, EF, ET, RF,
    RR, RT, SI,
};

/// Verfahrensname in der Begleitdatei.
const META_PROTOCOL: &str = "yapp";
/// Nach eigenem CN: so lange ohne Bytes, bis wieder Text gilt (ms). Auf CA
/// wird nicht gewartet; die Ruhe genügt gegen nachlaufende DT/EF.
const DRAIN_QUIET_MS: u64 = 5000;
/// Zuschlag zum Schluck-Budget (Paketköpfe, Prüfsummen, EF/ET).
const DRAIN_EXTRA: u64 = 65_536;
/// Hinweis, wenn nach EF/AF kein ET mehr kam (Datei trotzdem fertig).
const ET_MISSING: &str = "ET fehlt – Datei vollständig gespeichert";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Phase {
    /// RR gesendet, Warten auf HD.
    WaitHd,
    /// RT/RF/RE gesendet, DT/EF erwartet.
    Receiving,
    /// AF gesendet, Warten auf ET.
    WaitEt,
    /// Beendet (Erfolg oder Fehler).
    Done,
}

pub(in crate::engine) struct YappRx {
    info: TransferInfo,
    dir: PathBuf,
    timeout: u64,
    deadline: u64,
    phase: Phase,
    parser: StreamParser,
    /// Teildatei (`<Ziel>.part`) und offene Datei.
    part: Option<PathBuf>,
    file: Option<File>,
    /// Vorhandene Bytes (Teildatei samt Empfangenem).
    pos: u64,
    /// Gebundene, noch unbestätigte Sende-Ids.
    ids: Vec<u64>,
    progress: Progress,
    /// Bereinigter Name laut HD (Grundlage für Ausweichnamen).
    base_name: String,
    /// Offene Teildateien aller Empfänge; `claim` belegt die eigene.
    open: OpenParts,
    claim: Option<PartClaim>,
}

fn with_suffix(p: &Path, suffix: &str) -> PathBuf {
    let mut s = p.as_os_str().to_owned();
    s.push(suffix);
    PathBuf::from(s)
}

/// Grund der Gegenstelle (NR/CN) für Meldungen: ohne Steuerzeichen und
/// Leerraum am Rand.
fn with_reason(what: &str, reason: &str) -> String {
    let r = reason.trim_matches(|c: char| c.is_whitespace() || c.is_control());
    if r.is_empty() {
        what.to_string()
    } else {
        format!("{what}: {r}")
    }
}

/// Neue oder fortgesetzte Teildatei: (Teildatei, Ziel, offene Datei,
/// vorhandene Bytes).
type Opened = (PathBuf, PathBuf, File, u64);

impl YappRx {
    /// Empfang nach SI; Dateien landen in `dir`. Start-Schritt: RR.
    pub fn new(dir: PathBuf, now: u64, timeout: u64, open: OpenParts) -> (YappRx, Step) {
        let m = YappRx {
            info: TransferInfo {
                protocol: TransferProtocol::Yapp,
                direction: TransferDirection::Rx,
                name: String::new(),
                path: String::new(),
                size: 0,
                done: 0,
                state: TransferState::Waiting,
                crc_ok: None,
                message: None,
                resumable: false,
                incomplete: None,
            },
            dir,
            timeout,
            deadline: now + timeout,
            phase: Phase::WaitHd,
            parser: StreamParser::default(),
            part: None,
            file: None,
            pos: 0,
            ids: Vec::new(),
            progress: Progress::default(),
            base_name: String::new(),
            open,
            claim: None,
        };
        let step = Step {
            out: vec![Out::Raw(RR.to_vec())],
            ..Step::default()
        };
        (m, step)
    }

    /// Ende mit `state`; Teildatei bleibt (Datei wird geschlossen).
    fn stop(&mut self, state: TransferState, msg: impl Into<String>) -> Step {
        self.phase = Phase::Done;
        self.file = None;
        self.claim = None;
        Step {
            end: Some((state, Some(msg.into()))),
            ..Step::default()
        }
    }

    /// Wie `stop`, mit `out` an die Gegenstelle.
    fn stop_with(&mut self, out: Vec<u8>, state: TransferState, msg: impl Into<String>) -> Step {
        let mut st = self.stop(state, msg);
        st.out.push(Out::Raw(out));
        st
    }

    /// Schluck-Budget nach eigenem CN: Rest der Datei, 2 % für DT-Köpfe und
    /// Prüfsummen, Zuschlag.
    fn drain(&self) -> Drain {
        let left = self.info.size.saturating_sub(self.pos);
        Drain {
            budget: left + left / 50 + DRAIN_EXTRA,
            quiet_ms: DRAIN_QUIET_MS,
            block_end: false,
            until_end: false,
        }
    }

    /// CN mit `reason` an die Gegenstelle, Ende `Failed`, nachlaufende
    /// Daten schlucken (nicht auf CA warten); Teildatei bleibt.
    fn cancel(&mut self, reason: &str, msg: impl Into<String>) -> Step {
        let drain = self.drain();
        let mut st = self.stop_with(build_cn(reason), TransferState::Failed, msg);
        st.drain = Some(drain);
        st
    }

    /// CN der Gegenstelle: CA zurück, Ende; Teildatei bleibt.
    fn peer_cancel(&mut self, reason: &str) -> Step {
        let msg = with_reason("Gegenstelle bricht ab", reason);
        self.stop_with(CA.to_vec(), TransferState::Failed, msg)
    }

    /// Teildatei suchen (Fortsetzen) oder neu anlegen.
    fn open_part(&self, name: &str, size: u64) -> Result<Opened, String> {
        std::fs::create_dir_all(&self.dir)
            .map_err(|e| format!("Ordner {} nicht anlegbar: {e}", self.dir.display()))?;
        if let Some((part, have)) =
            files::find_resume(&self.dir, name, META_PROTOCOL, size, None, &self.open)
        {
            let f = std::fs::OpenOptions::new()
                .append(true)
                .open(&part)
                .map_err(|e| format!("Teildatei {} nicht beschreibbar: {e}", part.display()))?;
            // `find_resume` liefert nur `<Ziel>.part`.
            let target = part.with_extension("");
            return Ok((part, target, f, have));
        }
        let path = files::unique_path(&self.dir, name);
        let part = with_suffix(&path, ".part");
        let f = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&part)
            .map_err(|e| format!("Datei {} nicht anlegbar: {e}", part.display()))?;
        let meta = PartMeta {
            protocol: META_PROTOCOL.into(),
            size,
            md5: None,
            ..PartMeta::default()
        };
        if let Err(e) = files::write_meta(&part, &meta) {
            drop(f);
            let _ = std::fs::remove_file(&part);
            return Err(format!(
                "Begleitdatei zu {} nicht anlegbar: {e}",
                part.display()
            ));
        }
        Ok((part, path, f, 0))
    }

    /// HD: Größe prüfen, Teildatei öffnen, RT/RF bzw. RE.
    fn on_header(&mut self, name: &str, size: Option<u64>, datetime: Option<u32>) -> Step {
        let name = files::safe_name(name);
        self.info.name = name.clone();
        let size = match size {
            Some(s) if s <= MAX_RECEIVE_BYTES => s,
            Some(s) => {
                self.info.size = s;
                let msg = format!(
                    "Angekündigte Größe {s} Bytes über der Grenze von {} MB",
                    MAX_RECEIVE_BYTES / (1024 * 1024)
                );
                return self.stop_with(build_nr("File too large"), TransferState::Failed, msg);
            }
            None => {
                return self.stop_with(
                    build_nr("File too large"),
                    TransferState::Failed,
                    "Ungültige Größenangabe im YAPP-Kopf",
                );
            }
        };
        self.info.size = size;
        let (part, target, file, have) = match self.open_part(&name, size) {
            Ok(v) => v,
            Err(msg) => {
                return self.stop_with(build_nr("Cannot write to file"), TransferState::Failed, msg)
            }
        };
        // YAPP-C nur bei Header mit Datum (dann RT bzw. RE mit `C`).
        let yappc = datetime.is_some();
        self.parser.set_yappc(yappc);
        self.base_name = name.clone();
        self.info.name = target
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or(name);
        self.info.path = target.to_string_lossy().into_owned();
        self.info.done = have;
        self.info.resumable = true;
        self.pos = have;
        self.claim = Some(self.open.claim(&part));
        self.part = Some(part);
        self.file = Some(file);
        self.phase = Phase::Receiving;
        let answer = if have > 0 {
            build_re(have, yappc)
        } else if yappc {
            RT.to_vec()
        } else {
            RF.to_vec()
        };
        Step {
            out: vec![Out::Raw(answer)],
            emit: true,
            ..Step::default()
        }
    }

    fn on_data(&mut self, now: u64, data: &[u8], chk_ok: Option<bool>) -> Step {
        if chk_ok == Some(false) {
            return self.cancel("Bad Checksum", "Prüfsummenfehler");
        }
        if self.pos + data.len() as u64 > MAX_RECEIVE_BYTES {
            let msg = format!(
                "Daten über der Grenze von {} MB",
                MAX_RECEIVE_BYTES / (1024 * 1024)
            );
            return self.cancel("File too large", msg);
        }
        let written = match self.file.as_mut() {
            Some(f) => f.write_all(data),
            None => Ok(()),
        };
        if let Err(e) = written {
            return self.cancel(
                "Cannot write to file",
                format!("Datei nicht beschreibbar: {e}"),
            );
        }
        self.pos += data.len() as u64;
        self.info.done = self.pos;
        let first = self.info.state == TransferState::Waiting;
        if first {
            self.info.state = TransferState::Running;
        }
        // Anfang immer, danach höchstens alle 500 ms; das Ende meldet `end`.
        let due = self.progress.due(now);
        Step {
            emit: first || due,
            ..Step::default()
        }
    }

    /// EF: Datei schließen, AF; danach wird ET erwartet.
    fn on_eof(&mut self) -> Step {
        let synced = match self.file.take() {
            Some(f) => f.sync_all(),
            None => Ok(()),
        };
        if let Err(e) = synced {
            return self.cancel(
                "Cannot write to file",
                format!("Datei nicht beschreibbar: {e}"),
            );
        }
        self.phase = Phase::WaitEt;
        Step {
            out: vec![Out::Raw(AF.to_vec())],
            ..Step::default()
        }
    }

    /// Datei fertig: `.part` → Ziel, Begleitdatei weg, Größe prüfen. `out`
    /// (AT bzw. NR) geht in jedem Fall an die Gegenstelle; `hint` ergänzt
    /// die Meldung (z. B. „ET fehlt“).
    fn finish(&mut self, out: Option<Vec<u8>>, hint: Option<&str>) -> Step {
        let out: Vec<Out> = out.into_iter().map(Out::Raw).collect();
        let Some(part) = self.part.clone() else {
            let mut st = self.stop(TransferState::Failed, "Keine Teildatei");
            st.out = out;
            return st;
        };
        let target = PathBuf::from(&self.info.path);
        let target = if target.exists() {
            // Vom ursprünglichen Namen aus, sonst entstünde `x (2) (2).txt`.
            files::unique_path(&self.dir, &self.base_name)
        } else {
            target
        };
        if let Err(e) = std::fs::rename(&part, &target) {
            let msg = format!("Datei nicht gespeichert: Umbenennen fehlgeschlagen: {e}");
            let mut st = self.stop(TransferState::Failed, msg);
            st.out = out;
            return st;
        }
        let _ = std::fs::remove_file(with_suffix(&part, ".json"));
        self.part = None;
        self.claim = None;
        self.info.name = target
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        self.info.path = target.to_string_lossy().into_owned();
        self.info.resumable = false;
        let ok = self.pos == self.info.size;
        self.info.crc_ok = Some(ok);
        self.phase = Phase::Done;
        let size = (!ok).then_some("Größe weicht von der Ankündigung ab");
        let parts: Vec<&str> = size.into_iter().chain(hint).collect();
        let msg = (!parts.is_empty()).then(|| parts.join("; "));
        Step {
            out,
            end: Some((TransferState::Done, msg)),
            ..Step::default()
        }
    }

    fn on_packet(&mut self, now: u64, p: Packet) -> Step {
        match (self.phase, p) {
            (Phase::Done, _) => Step::default(),
            (_, Packet::Cn(r)) => self.peer_cancel(&r),
            // Wiederholtes SI, unbekannte Quittungen, Text-Pakete: ignorieren.
            (_, Packet::Si | Packet::Unknown(_) | Packet::Tx(_)) => Step::default(),
            (
                Phase::WaitHd,
                Packet::Hd {
                    name,
                    size,
                    datetime,
                },
            ) => self.on_header(&name, size, datetime),
            (Phase::WaitHd, Packet::Et) => self.stop_with(
                AT.to_vec(),
                TransferState::Failed,
                "Gegenstelle beendet ohne Datei",
            ),
            (Phase::WaitHd, Packet::Nr(r)) => self.stop(
                TransferState::Failed,
                with_reason("Gegenstelle nicht bereit", &r),
            ),
            // Vor dem Header: Reste ignorieren (wie LinPac).
            (Phase::WaitHd, _) => Step::default(),
            (Phase::Receiving, Packet::Dt { data, chk_ok }) => self.on_data(now, &data, chk_ok),
            (Phase::Receiving, Packet::Ef) => self.on_eof(),
            (Phase::WaitEt, Packet::Et) => self.finish(Some(AT.to_vec()), None),
            // Nur eine Datei je Übertragung: weitere ablehnen, die erste ist fertig.
            (Phase::WaitEt, Packet::Hd { .. }) => {
                self.finish(Some(build_nr("Only one file")), None)
            }
            (Phase::Receiving | Phase::WaitEt, _) => {
                self.cancel("Protocol violation", "Protokollfehler der Gegenstelle")
            }
        }
    }
}

impl Machine for YappRx {
    fn info(&self) -> &TransferInfo {
        &self.info
    }

    fn deadline(&self) -> Option<u64> {
        (self.phase != Phase::Done).then_some(self.deadline)
    }

    fn binary_rx(&self) -> bool {
        self.phase != Phase::Done
    }

    fn blocks_send(&self) -> bool {
        true
    }

    /// Verarbeitet höchstens ein Paket je Aufruf, damit jede Meldung
    /// (`emit`) einzeln ankommt; die Engine ruft mit dem Rest erneut auf.
    fn on_bytes(&mut self, now: u64, data: &[u8]) -> (usize, Step) {
        self.deadline = now + self.timeout;
        let (n, pkt) = self.parser.feed_one(data);
        let step = match pkt {
            Some(p) => self.on_packet(now, p),
            None => Step::default(),
        };
        (n, step)
    }

    fn bound(&mut self, sid: u64) {
        self.ids.push(sid);
    }

    fn on_delivered(&mut self, _now: u64, sid: u64) -> Option<Step> {
        let i = self.ids.iter().position(|s| *s == sid)?;
        // Zustellungen kommen in Reihenfolge: ältere gelten mit.
        self.ids.drain(..=i);
        Some(Step::default())
    }

    fn on_tick(&mut self, _now: u64) -> Step {
        if self.phase == Phase::WaitEt {
            // Alle Daten sind schon auf der Platte (nach EF/AF).
            return self.finish(None, Some(ET_MISSING));
        }
        let secs = self.timeout / 1000;
        self.stop(TransferState::Failed, format!("Keine Daten seit {secs} s"))
    }

    fn on_abort(&mut self, _now: u64) -> Step {
        let drain = self.drain();
        self.phase = Phase::Done;
        self.file = None;
        self.claim = None;
        Step {
            out: vec![Out::Raw(build_cn("Aborted by user"))],
            end: Some((TransferState::Aborted, None)),
            drain: Some(drain),
            ..Step::default()
        }
    }

    fn on_close(&mut self, why: &str) -> Step {
        if self.phase == Phase::WaitEt {
            return self.finish(None, Some(ET_MISSING));
        }
        self.stop(TransferState::Failed, why)
    }

    fn pending_ids(&mut self) -> Vec<u64> {
        std::mem::take(&mut self.ids)
    }

    fn comp_by_us(&mut self) -> bool {
        false
    }
}

// --- Senden ---

/// Nutzbytes je DT-Block (LinPac-kompatibel, nie 256).
const TX_BLOCK: usize = 250;
/// SI wird nach Ablauf der Frist höchstens so oft wiederholt.
const SI_RETRIES: u32 = 2;
/// Wartezeit auf AF nach EF (ms).
const AF_WAIT_MS: u64 = 300_000;
/// Wartezeit auf AT nach ET (ms); danach fertig mit Hinweis.
const AT_WAIT_MS: u64 = 30_000;
/// Nach eigenem CN nachlaufende Antworten (CA, Reste) schlucken: höchstens
/// so viele Bytes.
const TX_DRAIN_BYTES: u64 = 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TxPhase {
    /// SI gesendet, Textmodus: Antwort RR/RF/RT bzw. NR/CN suchen.
    WaitStart,
    /// Antwort auf SI erkannt, wird gelesen (binär).
    Answer,
    /// HD gesendet, Warten auf RF/RT/RE.
    WaitHdAnswer,
    /// DT-Blöcke gehen hinaus.
    Sending,
    /// EF gesendet, Warten auf AF.
    WaitAf,
    /// ET gesendet, Warten auf AT.
    WaitAt,
    Done,
}

/// YAPP-Senden: SI → RR → HD → RF/RT/RE → DT … EF → AF → ET → AT.
pub(in crate::engine) struct YappTx {
    info: TransferInfo,
    data: Vec<u8>,
    /// Temp-Ordner mit dem ZIP (beim Ende gelöscht).
    temp: Option<tempfile::TempDir>,
    timeout: u64,
    deadline: u64,
    phase: TxPhase,
    parser: StreamParser,
    /// Fertiger Header (mit Datum).
    hd: Vec<u8>,
    /// Bisherige SI-Wiederholungen.
    retries: u32,
    /// DT mit Prüfsumme (nach RT bzw. RE mit `C`).
    yappc: bool,
    /// Startpunkt laut RE.
    offset: u64,
    /// Nächstes zu sendendes Byte.
    pos: u64,
    window: Window,
    /// Art der Rohausgaben ohne Sende-Id, in Reihenfolge (`true` = DT im
    /// Fenster).
    unbound: VecDeque<bool>,
    /// Gebundene Ids außerhalb des Fensters (SI, HD, EF …).
    others: Vec<u64>,
    /// Bestätigte DT-Nutzbytes seit dem Start.
    acked: u64,
    progress: Progress,
    comp_by_us: bool,
}

impl YappTx {
    /// Beginnt das Senden mit SI (Stand `Waiting`).
    pub fn new(prep: TxPrep, now: u64, timeout: u64) -> (YappTx, Step) {
        let TxPrep {
            path,
            name,
            data,
            meta,
            temp,
            comp_by_us,
            ..
        } = prep;
        let size = data.len() as u64;
        // HD-Nutzlast höchstens 255 Bytes: Name, NUL, Größe, NUL, Datum, NUL.
        let budget = 255 - (size.to_string().len() + 1) - 9 - 1;
        let name = files::fit_name(&files::safe_name(&name), budget);
        let hd = build_hd(&name, size, Some(file_dos_time(&meta)));
        let m = YappTx {
            info: TransferInfo {
                protocol: TransferProtocol::Yapp,
                direction: TransferDirection::Tx,
                name,
                path: path.to_string_lossy().into_owned(),
                size,
                done: 0,
                state: TransferState::Waiting,
                crc_ok: None,
                message: None,
                resumable: false,
                incomplete: None,
            },
            data,
            temp,
            timeout,
            deadline: now + timeout,
            phase: TxPhase::WaitStart,
            parser: StreamParser::default(),
            hd,
            retries: 0,
            yappc: false,
            offset: 0,
            pos: 0,
            window: Window::new(WINDOW_BYTES),
            unbound: VecDeque::from([false]),
            others: Vec::new(),
            acked: 0,
            progress: Progress::default(),
            comp_by_us,
        };
        let step = Step {
            // SI als eigener `Out` = eigene Link-Sendung = eigener I-Frame.
            out: vec![Out::Raw(SI.to_vec())],
            emit: true,
            ..Step::default()
        };
        (m, step)
    }

    /// Rohausgabe außerhalb des Fensters.
    fn raw(&mut self, out: &mut Vec<Out>, bytes: Vec<u8>) {
        self.unbound.push_back(false);
        out.push(Out::Raw(bytes));
    }

    fn step_raw(&mut self, bytes: Vec<u8>) -> Step {
        let mut st = Step::default();
        self.raw(&mut st.out, bytes);
        st
    }

    /// DT-Blöcke, solange das Fenster Platz hat; nach dem letzten sofort EF.
    fn pump(&mut self, now: u64, out: &mut Vec<Out>) {
        while self.phase == TxPhase::Sending && self.window.has_room() {
            let size = self.info.size;
            if self.pos >= size {
                self.raw(out, EF.to_vec());
                self.phase = TxPhase::WaitAf;
                self.deadline = now + AF_WAIT_MS;
                return;
            }
            let n = (size - self.pos).min(TX_BLOCK as u64);
            let chunk = &self.data[self.pos as usize..(self.pos + n) as usize];
            let dt = build_dt(chunk, self.yappc);
            self.window.queue(n as usize);
            self.unbound.push_back(true);
            out.push(Out::Raw(dt));
            self.pos += n;
        }
    }

    /// Ende mit `state`; der Temp-Ordner (ZIP) wird gelöscht.
    fn stop(&mut self, state: TransferState, msg: Option<String>) -> Step {
        self.phase = TxPhase::Done;
        if let Some(t) = self.temp.take() {
            // Fehler beim Löschen: der Ordner liegt im Temp-Bereich.
            let _ = t.close();
        }
        Step {
            end: Some((state, msg)),
            ..Step::default()
        }
    }

    /// CN an die Gegenstelle und Ende; außerhalb des Textmodus werden
    /// nachlaufende Antworten (CA) geschluckt.
    fn cancel(&mut self, reason: &str, state: TransferState, msg: Option<String>) -> Step {
        let binary = self.binary_rx();
        let mut st = self.stop(state, msg);
        self.raw(&mut st.out, build_cn(reason));
        if binary {
            st.drain = Some(Drain {
                budget: TX_DRAIN_BYTES,
                quiet_ms: DRAIN_QUIET_MS,
                block_end: false,
                until_end: false,
            });
        }
        st
    }

    /// CN der Gegenstelle: CA zurück, Ende.
    fn peer_cancel(&mut self, reason: &str) -> Step {
        let msg = with_reason("Gegenstelle bricht ab", reason);
        let mut st = self.stop(TransferState::Failed, Some(msg));
        self.raw(&mut st.out, CA.to_vec());
        st
    }

    /// RF/RT/RE: Daten ab `offset` senden.
    fn start_sending(&mut self, now: u64, offset: u64, yappc: bool) -> Step {
        if offset > self.info.size {
            let msg = format!(
                "Fortsetzen ab Byte {offset} nicht möglich (Datei hat {} Bytes)",
                self.info.size
            );
            return self.cancel("Invalid resume position", TransferState::Failed, Some(msg));
        }
        self.yappc = yappc;
        self.offset = offset;
        self.pos = offset;
        self.phase = TxPhase::Sending;
        self.info.state = TransferState::Running;
        self.info.done = offset;
        self.deadline = now + self.timeout;
        self.progress.due(now);
        let mut out = Vec::new();
        self.pump(now, &mut out);
        Step {
            out,
            emit: true,
            ..Step::default()
        }
    }

    fn on_packet(&mut self, now: u64, p: Packet) -> Step {
        match (self.phase, p) {
            (TxPhase::Done | TxPhase::WaitStart, _) => Step::default(),
            (_, Packet::Cn(r)) => self.peer_cancel(&r),
            (TxPhase::Answer | TxPhase::WaitHdAnswer, Packet::Nr(r)) => self.stop(
                TransferState::Failed,
                Some(with_reason("Gegenstelle nicht bereit", &r)),
            ),
            (TxPhase::Answer, Packet::Rr) => {
                self.phase = TxPhase::WaitHdAnswer;
                self.deadline = now + self.timeout;
                let hd = self.hd.clone();
                self.step_raw(hd)
            }
            // Antwort ohne Header (laut Spezifikation erlaubt).
            (TxPhase::Answer, Packet::Rf) => self.start_sending(now, 0, false),
            (TxPhase::Answer, Packet::Rt) => self.start_sending(now, 0, true),
            // Etwas anderes: weiter im Textmodus suchen.
            (TxPhase::Answer, _) => {
                self.phase = TxPhase::WaitStart;
                Step::default()
            }
            (TxPhase::WaitHdAnswer, Packet::Rf) => self.start_sending(now, 0, false),
            (TxPhase::WaitHdAnswer, Packet::Rt) => self.start_sending(now, 0, true),
            (TxPhase::WaitHdAnswer, Packet::Re { offset, yappc }) => {
                self.start_sending(now, offset, yappc)
            }
            // Wiederholtes RR (auf ein wiederholtes SI), Unbekanntes: ignorieren.
            (
                TxPhase::WaitHdAnswer,
                Packet::Rr | Packet::Si | Packet::Unknown(_) | Packet::Tx(_) | Packet::Ri(_),
            ) => Step::default(),
            (TxPhase::WaitHdAnswer, _) => self.cancel(
                "Protocol violation",
                TransferState::Failed,
                Some("Protokollfehler der Gegenstelle".into()),
            ),
            (TxPhase::WaitAf, Packet::Af) => {
                self.info.done = self.info.size;
                self.phase = TxPhase::WaitAt;
                self.deadline = now + AT_WAIT_MS;
                self.step_raw(ET.to_vec())
            }
            (TxPhase::WaitAt, Packet::At) => {
                self.info.done = self.info.size;
                self.stop(TransferState::Done, None)
            }
            // Beim Senden zählt nur CN (oben); alles andere ignorieren.
            (TxPhase::Sending | TxPhase::WaitAf | TxPhase::WaitAt, _) => Step::default(),
        }
    }
}

/// Erste Antwort auf SI im Frame: `06 01`/`06 02`/`06 06` irgendwo, NR/CN
/// (`15`/`18`) nur am Frame-Anfang.
fn find_answer(data: &[u8]) -> Option<usize> {
    if matches!(data.first(), Some(0x15 | 0x18)) {
        return Some(0);
    }
    data.windows(2)
        .position(|w| w[0] == 0x06 && matches!(w[1], 0x01 | 0x02 | 0x06))
}

impl Machine for YappTx {
    fn info(&self) -> &TransferInfo {
        &self.info
    }

    fn deadline(&self) -> Option<u64> {
        (self.phase != TxPhase::Done).then_some(self.deadline)
    }

    fn binary_rx(&self) -> bool {
        !matches!(self.phase, TxPhase::WaitStart | TxPhase::Done)
    }

    fn blocks_send(&self) -> bool {
        true
    }

    /// Warten auf die Antwort auf SI: Text davor bleibt Text, ab der
    /// Antwort gehört der Frame dem Automaten.
    fn on_text(&mut self, _now: u64, data: &[u8]) -> Option<(usize, Step)> {
        if self.phase != TxPhase::WaitStart {
            return None;
        }
        let at = find_answer(data)?;
        self.phase = TxPhase::Answer;
        self.parser = StreamParser::default();
        Some((at, Step::default()))
    }

    /// Höchstens ein Paket je Aufruf (die Engine ruft mit dem Rest erneut).
    fn on_bytes(&mut self, now: u64, data: &[u8]) -> (usize, Step) {
        let (n, pkt) = self.parser.feed_one(data);
        let step = match pkt {
            Some(p) => self.on_packet(now, p),
            None => Step::default(),
        };
        (n, step)
    }

    fn bound(&mut self, sid: u64) {
        match self.unbound.pop_front() {
            Some(true) => self.window.bind(sid),
            _ => self.others.push(sid),
        }
    }

    fn on_delivered(&mut self, now: u64, sid: u64) -> Option<Step> {
        if let Some(n) = self.window.ack(sid) {
            self.acked += n as u64;
            if self.phase == TxPhase::Sending || self.phase == TxPhase::WaitAf {
                self.info.done = (self.offset + self.acked).min(self.info.size);
                // EF folgt direkt dem letzten DT: die AF-Frist läuft ab der
                // letzten Zustellung.
                self.deadline = now
                    + if self.phase == TxPhase::WaitAf {
                        AF_WAIT_MS
                    } else {
                        self.timeout
                    };
            }
            let mut out = Vec::new();
            self.pump(now, &mut out);
            return Some(Step {
                out,
                emit: self.progress.due(now),
                ..Step::default()
            });
        }
        let i = self.others.iter().position(|s| *s == sid)?;
        self.others.remove(i);
        Some(Step::default())
    }

    fn on_tick(&mut self, now: u64) -> Step {
        let secs = self.timeout / 1000;
        match self.phase {
            TxPhase::WaitStart | TxPhase::Answer if self.retries < SI_RETRIES => {
                self.retries += 1;
                self.phase = TxPhase::WaitStart;
                self.parser = StreamParser::default();
                self.deadline = now + self.timeout;
                self.step_raw(SI.to_vec())
            }
            TxPhase::WaitStart | TxPhase::Answer => {
                self.stop(TransferState::Failed, Some("Keine Antwort".into()))
            }
            TxPhase::WaitAt => {
                self.info.done = self.info.size;
                self.stop(TransferState::Done, Some("AT nicht bestätigt".into()))
            }
            TxPhase::WaitAf => self.cancel(
                "Timeout",
                TransferState::Failed,
                Some(format!(
                    "Keine Bestätigung (AF) innerhalb von {} s",
                    AF_WAIT_MS / 1000
                )),
            ),
            TxPhase::WaitHdAnswer | TxPhase::Sending => self.cancel(
                "Timeout",
                TransferState::Failed,
                Some(format!("Keine Antwort seit {secs} s")),
            ),
            TxPhase::Done => Step::default(),
        }
    }

    fn on_abort(&mut self, _now: u64) -> Step {
        self.cancel("Aborted by user", TransferState::Aborted, None)
    }

    fn on_close(&mut self, why: &str) -> Step {
        self.stop(TransferState::Failed, Some(why.into()))
    }

    fn pending_ids(&mut self) -> Vec<u64> {
        let mut ids = self.window.drain_ids();
        ids.append(&mut self.others);
        self.unbound.clear();
        ids
    }

    fn comp_by_us(&mut self) -> bool {
        std::mem::take(&mut self.comp_by_us)
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::super::{Drain, Out, TransferProtocol, TransferState, MAX_RECEIVE_BYTES};
    use super::*;
    use crate::transfer::files::{read_meta, write_meta, PartMeta};
    use crate::transfer::yapp::{build_dt, build_hd, AF, AT, CA, EF, ET, RF, RR, RT, SI};

    const T: u64 = 120_000;

    /// HD aus Vektor 5.1 (ohne Datum).
    const HD_PLAIN: [u8; 10] = [0x01, 0x08, 0x41, 0x2E, 0x54, 0x58, 0x54, 0x00, 0x33, 0x00];
    /// HD aus Vektor 5.2 (mit Datum 5A6E645C).
    const HD_YAPPC: [u8; 19] = [
        0x01, 0x11, 0x41, 0x2E, 0x54, 0x58, 0x54, 0x00, 0x33, 0x00, 0x35, 0x41, 0x36, 0x45, 0x36,
        0x34, 0x35, 0x43, 0x00,
    ];
    /// DT `Hi\n` ohne bzw. mit Prüfsumme BB.
    const DT_PLAIN: [u8; 5] = [0x02, 0x03, 0x48, 0x69, 0x0A];
    const DT_YAPPC: [u8; 6] = [0x02, 0x03, 0x48, 0x69, 0x0A, 0xBB];
    /// CN "Bad Checksum" (Vektor 5.4).
    const CN_BAD_CHECKSUM: [u8; 14] = [
        0x18, 0x0C, 0x42, 0x61, 0x64, 0x20, 0x43, 0x68, 0x65, 0x63, 0x6B, 0x73, 0x75, 0x6D,
    ];

    fn rx(dir: &Path) -> YappRx {
        YappRx::new(dir.to_path_buf(), 0, T, OpenParts::default()).0
    }

    /// Alle Bytes an den Automaten (bis zum Ende); liefert die Schritte.
    fn feed(m: &mut YappRx, now: u64, bytes: &[u8]) -> Vec<Step> {
        let mut rest = bytes;
        let mut steps = Vec::new();
        while !rest.is_empty() {
            let (n, st) = m.on_bytes(now, rest);
            assert!(n > 0 && n <= rest.len());
            let end = st.end.is_some();
            steps.push(st);
            rest = &rest[n..];
            if end {
                break;
            }
        }
        steps
    }

    fn raws(steps: &[Step]) -> Vec<Vec<u8>> {
        steps
            .iter()
            .flat_map(|s| s.out.iter())
            .map(|o| match o {
                Out::Raw(b) => b.clone(),
                Out::Text(t) => panic!("Text bei YAPP: {t:?}"),
            })
            .collect()
    }

    fn end(steps: &[Step]) -> Option<(TransferState, Option<String>)> {
        steps.iter().find_map(|s| s.end.clone())
    }

    fn drain(steps: &[Step]) -> Option<(u64, u64)> {
        steps
            .iter()
            .find_map(|s| s.drain.as_ref().map(|d| (d.budget, d.quiet_ms)))
    }

    fn meta(size: u64) -> PartMeta {
        PartMeta {
            protocol: "yapp".into(),
            size,
            md5: None,
            ..PartMeta::default()
        }
    }

    fn reason(typ: u8, s: &str) -> Vec<u8> {
        let mut v = vec![typ, s.len() as u8];
        v.extend_from_slice(s.as_bytes());
        v
    }

    fn files_in(dir: &Path) -> Vec<String> {
        let mut v: Vec<String> = std::fs::read_dir(dir)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        v.sort();
        v
    }

    #[test]
    fn rx_start_replies_rr() {
        let tmp = tempfile::tempdir().unwrap();
        let (m, st) = YappRx::new(tmp.path().to_path_buf(), 100, T, OpenParts::default());
        assert_eq!(raws(std::slice::from_ref(&st)), vec![vec![0x06, 0x01]]);
        assert_eq!(RR, [0x06, 0x01]);
        assert!(st.end.is_none());
        assert!(m.binary_rx() && m.blocks_send());
        let i = m.info();
        assert_eq!(i.protocol, TransferProtocol::Yapp);
        assert_eq!(i.state, TransferState::Waiting);
        assert!(!i.resumable);
        assert_eq!(m.deadline(), Some(100 + T));
        assert!(files_in(tmp.path()).is_empty());
    }

    #[test]
    fn rx_plain_flow() {
        let tmp = tempfile::tempdir().unwrap();
        let mut m = rx(tmp.path());
        let st = feed(&mut m, 0, &HD_PLAIN);
        assert_eq!(raws(&st), vec![vec![0x06, 0x02]]);
        assert!(st.iter().any(|s| s.emit));
        let i = m.info();
        assert_eq!((i.name.as_str(), i.size, i.done), ("A.TXT", 3, 0));
        assert_eq!(i.state, TransferState::Waiting);
        assert!(i.resumable);
        assert_eq!(i.path, tmp.path().join("A.TXT").to_string_lossy());
        assert_eq!(read_meta(&tmp.path().join("A.TXT.part")), Some(meta(3)));
        let st = feed(&mut m, 10, &DT_PLAIN);
        assert!(raws(&st).is_empty());
        assert!(st.iter().any(|s| s.emit));
        assert_eq!(m.info().state, TransferState::Running);
        assert_eq!(m.info().done, 3);
        let st = feed(&mut m, 20, &[0x03, 0x01]);
        assert_eq!(raws(&st), vec![vec![0x06, 0x03]]);
        assert!(end(&st).is_none());
        let st = feed(&mut m, 30, &[0x04, 0x01]);
        assert_eq!(raws(&st), vec![vec![0x06, 0x04]]);
        assert_eq!(end(&st), Some((TransferState::Done, None)));
        let i = m.info();
        assert_eq!(i.crc_ok, Some(true));
        assert!(!i.resumable);
        assert_eq!(std::fs::read(tmp.path().join("A.TXT")).unwrap(), b"Hi\n");
        assert_eq!(files_in(tmp.path()), vec!["A.TXT"]);
        assert_eq!(m.deadline(), None);
    }

    #[test]
    fn rx_yappc_flow() {
        let tmp = tempfile::tempdir().unwrap();
        let mut m = rx(tmp.path());
        let st = feed(&mut m, 0, &HD_YAPPC);
        assert_eq!(raws(&st), vec![vec![0x06, 0x06]]);
        let mut rest = DT_YAPPC.to_vec();
        rest.extend([0x03, 0x01, 0x04, 0x01]);
        let st = feed(&mut m, 0, &rest);
        assert_eq!(raws(&st), vec![vec![0x06, 0x03], vec![0x06, 0x04]]);
        assert_eq!(end(&st), Some((TransferState::Done, None)));
        assert_eq!(m.info().crc_ok, Some(true));
        assert_eq!(std::fs::read(tmp.path().join("A.TXT")).unwrap(), b"Hi\n");
    }

    #[test]
    fn rx_bad_checksum_cancels() {
        let tmp = tempfile::tempdir().unwrap();
        let mut m = rx(tmp.path());
        feed(&mut m, 0, &HD_YAPPC);
        let mut dt = DT_YAPPC;
        dt[5] = 0xBC;
        let st = feed(&mut m, 0, &dt);
        assert_eq!(raws(&st), vec![CN_BAD_CHECKSUM.to_vec()]);
        let (state, msg) = end(&st).unwrap();
        assert_eq!(state, TransferState::Failed);
        assert_eq!(msg.as_deref(), Some("Prüfsummenfehler"));
        assert_eq!(drain(&st), Some((3 + 65536, 5000)));
        assert!(m.info().resumable);
        let part = tmp.path().join("A.TXT.part");
        assert_eq!(std::fs::read(&part).unwrap(), b"");
        assert_eq!(read_meta(&part), Some(meta(3)));
    }

    /// Header für `A.BIN` mit Größe `size`, mit oder ohne Datum.
    fn hd_bin(size: u64, date: bool) -> Vec<u8> {
        build_hd("A.BIN", size, date.then_some(0x5A6E_645C))
    }

    fn data300() -> Vec<u8> {
        (0..300u32).map(|i| (i * 7 + 3) as u8).collect()
    }

    #[test]
    fn rx_resume_replies_re() {
        for (date, re) in [
            (
                true,
                vec![0x15, 0x08, 0x52, 0x00, 0x31, 0x30, 0x30, 0x00, 0x43, 0x00],
            ),
            (false, vec![0x15, 0x06, 0x52, 0x00, 0x31, 0x30, 0x30, 0x00]),
        ] {
            let tmp = tempfile::tempdir().unwrap();
            let data = data300();
            let part = tmp.path().join("A.BIN.part");
            std::fs::write(&part, &data[..100]).unwrap();
            write_meta(&part, &meta(300)).unwrap();
            let mut m = rx(tmp.path());
            let st = feed(&mut m, 0, &hd_bin(300, date));
            assert_eq!(raws(&st), vec![re], "Datum {date}");
            assert_eq!(m.info().done, 100);
            assert_eq!(m.info().name, "A.BIN");
            let mut rest = Vec::new();
            for c in data[100..].chunks(250) {
                rest.extend(build_dt(c, date));
            }
            rest.extend(EF);
            rest.extend(ET);
            let st = feed(&mut m, 0, &rest);
            assert_eq!(raws(&st), vec![AF.to_vec(), AT.to_vec()]);
            assert_eq!(end(&st), Some((TransferState::Done, None)));
            assert_eq!(m.info().crc_ok, Some(true));
            assert_eq!(std::fs::read(tmp.path().join("A.BIN")).unwrap(), data);
            assert_eq!(files_in(tmp.path()), vec!["A.BIN"]);
        }
    }

    #[test]
    fn rx_open_part_is_not_resumed_by_second_receive() {
        // Zwei Sitzungen empfangen gleichzeitig dieselbe Datei: Die zweite
        // hängt nie an die Teildatei der ersten an.
        let tmp = tempfile::tempdir().unwrap();
        let open = OpenParts::default();
        let new = |o: &OpenParts| YappRx::new(tmp.path().to_path_buf(), 0, T, o.clone()).0;
        let data = data300();
        let mut a = new(&open);
        let st = feed(&mut a, 0, &hd_bin(300, false));
        assert_eq!(raws(&st), vec![RF.to_vec()]);
        feed(&mut a, 0, &build_dt(&data[..100], false));
        let mut b = new(&open);
        let st = feed(&mut b, 0, &hd_bin(300, false));
        assert_eq!(raws(&st), vec![RF.to_vec()], "B darf nicht fortsetzen");
        assert_eq!(b.info().name, "A (2).BIN");
        // Nach dem Ende von A ist die Teildatei frei; fortgesetzt ist sie
        // wieder belegt.
        a.on_close("Verbindung getrennt");
        drop(a);
        let mut c = new(&open);
        let st = feed(&mut c, 0, &hd_bin(300, false));
        assert_eq!(raws(&st), vec![build_re(100, false)]);
        let mut d = new(&open);
        let st = feed(&mut d, 0, &hd_bin(300, false));
        assert_eq!(raws(&st), vec![RF.to_vec()]);
        assert_eq!(d.info().name, "A (3).BIN");
        assert_eq!(
            std::fs::read(tmp.path().join("A.BIN.part")).unwrap(),
            &data[..100]
        );
    }

    #[test]
    fn rx_resume_rejected_on_size_mismatch() {
        for (date, answer) in [(true, RT), (false, RF)] {
            let tmp = tempfile::tempdir().unwrap();
            let part = tmp.path().join("A.BIN.part");
            std::fs::write(&part, [1u8; 100]).unwrap();
            write_meta(&part, &meta(301)).unwrap();
            let mut m = rx(tmp.path());
            let st = feed(&mut m, 0, &hd_bin(300, date));
            assert_eq!(raws(&st), vec![answer.to_vec()]);
            assert_eq!(m.info().done, 0);
            assert_eq!(m.info().name, "A (2).BIN");
            // Fremde Teildatei unberührt.
            assert_eq!(std::fs::read(&part).unwrap(), [1u8; 100]);
            assert_eq!(read_meta(&part), Some(meta(301)));
        }
        // Andere Verfahren werden ebenfalls nicht fortgesetzt.
        let tmp = tempfile::tempdir().unwrap();
        let part = tmp.path().join("A.BIN.part");
        std::fs::write(&part, [1u8; 100]).unwrap();
        let mut other = meta(300);
        other.protocol = "didadit".into();
        write_meta(&part, &other).unwrap();
        let mut m = rx(tmp.path());
        let st = feed(&mut m, 0, &hd_bin(300, true));
        assert_eq!(raws(&st), vec![RT.to_vec()]);
    }

    #[test]
    fn rx_size_mismatch_reports() {
        let tmp = tempfile::tempdir().unwrap();
        let mut m = rx(tmp.path());
        let mut all = build_hd("A.TXT", 5, None);
        all.extend(DT_PLAIN);
        all.extend(EF);
        all.extend(ET);
        let st = feed(&mut m, 0, &all);
        let (state, msg) = end(&st).unwrap();
        assert_eq!(state, TransferState::Done);
        assert_eq!(msg.as_deref(), Some("Größe weicht von der Ankündigung ab"));
        assert_eq!(m.info().crc_ok, Some(false));
        assert_eq!(m.info().done, 3);
        assert_eq!(std::fs::read(tmp.path().join("A.TXT")).unwrap(), b"Hi\n");
    }

    #[test]
    fn rx_too_big_nr() {
        let mut bad_size = vec![0x01, 0];
        bad_size.extend_from_slice(b"A.TXT\0zwei\0");
        bad_size[1] = (bad_size.len() - 2) as u8;
        for hd in [build_hd("A.TXT", MAX_RECEIVE_BYTES + 1, None), bad_size] {
            let tmp = tempfile::tempdir().unwrap();
            let mut m = rx(tmp.path());
            let st = feed(&mut m, 0, &hd);
            assert_eq!(raws(&st), vec![reason(0x15, "File too large")]);
            assert_eq!(
                raws(&st)[0][..4],
                [0x15, 0x0E, 0x46, 0x69],
                "NR len 14 \"Fi…\""
            );
            assert_eq!(end(&st).unwrap().0, TransferState::Failed);
            assert!(!m.info().resumable);
            assert!(files_in(tmp.path()).is_empty());
        }
    }

    #[test]
    fn rx_peer_cancel_replies_ca() {
        let tmp = tempfile::tempdir().unwrap();
        let mut m = rx(tmp.path());
        feed(&mut m, 0, &build_hd("A.TXT", 10, None));
        feed(&mut m, 0, &DT_PLAIN);
        let st = feed(&mut m, 0, &reason(0x18, "Stop"));
        assert_eq!(raws(&st), vec![vec![0x06, 0x05]]);
        assert_eq!(CA, [0x06, 0x05]);
        let (state, msg) = end(&st).unwrap();
        assert_eq!(state, TransferState::Failed);
        assert_eq!(msg.as_deref(), Some("Gegenstelle bricht ab: Stop"));
        assert!(drain(&st).is_none());
        assert!(m.info().resumable);
        assert_eq!(
            std::fs::read(tmp.path().join("A.TXT.part")).unwrap(),
            b"Hi\n"
        );
        // Auch vor dem Header (ohne Grund).
        let tmp = tempfile::tempdir().unwrap();
        let mut m = rx(tmp.path());
        let st = feed(&mut m, 0, &[0x18, 0x00]);
        assert_eq!(raws(&st), vec![CA.to_vec()]);
        assert_eq!(
            end(&st),
            Some((TransferState::Failed, Some("Gegenstelle bricht ab".into())))
        );
    }

    #[test]
    fn rx_second_header_nr() {
        let tmp = tempfile::tempdir().unwrap();
        let mut m = rx(tmp.path());
        let mut all = HD_PLAIN.to_vec();
        all.extend(DT_PLAIN);
        all.extend(EF);
        all.extend(build_hd("B.TXT", 3, None));
        let st = feed(&mut m, 0, &all);
        assert_eq!(
            raws(&st),
            vec![RF.to_vec(), AF.to_vec(), reason(0x15, "Only one file")]
        );
        let (state, _) = end(&st).unwrap();
        assert_eq!(state, TransferState::Done);
        assert_eq!(m.info().crc_ok, Some(true));
        assert_eq!(files_in(tmp.path()), vec!["A.TXT"]);
    }

    #[test]
    fn rx_header_during_data_is_protocol_violation() {
        let tmp = tempfile::tempdir().unwrap();
        let mut m = rx(tmp.path());
        feed(&mut m, 0, &build_hd("A.TXT", 10, None));
        feed(&mut m, 0, &DT_PLAIN);
        let st = feed(&mut m, 0, &RR);
        assert_eq!(raws(&st), vec![reason(0x18, "Protocol violation")]);
        let (state, _) = end(&st).unwrap();
        assert_eq!(state, TransferState::Failed);
        assert_eq!(drain(&st), Some((7 + 65536, 5000)));
        assert!(m.info().resumable);
    }

    #[test]
    fn rx_unknown_ack_and_si_are_ignored() {
        let tmp = tempfile::tempdir().unwrap();
        let mut m = rx(tmp.path());
        // Vor dem Header: SI doppelt, unbekannte Quittung, Müllbyte.
        let st = feed(&mut m, 0, &[0x05, 0x01, 0x06, 0x09, 0xFF]);
        assert!(raws(&st).is_empty() && end(&st).is_none());
        feed(&mut m, 0, &HD_PLAIN);
        let mut all = vec![0x06, 0x07];
        all.extend(DT_PLAIN);
        all.extend([0x06, 0x00]);
        all.extend(EF);
        all.extend(SI);
        all.extend(ET);
        let st = feed(&mut m, 0, &all);
        assert_eq!(raws(&st), vec![AF.to_vec(), AT.to_vec()]);
        assert_eq!(end(&st), Some((TransferState::Done, None)));
    }

    #[test]
    fn rx_dt_256_block() {
        let tmp = tempfile::tempdir().unwrap();
        let mut m = rx(tmp.path());
        let data: Vec<u8> = (0..=255u8).collect();
        let mut all = build_hd("V.BIN", 256, Some(0x5A6E_645C));
        let mut dt = vec![0x02, 0x00];
        dt.extend(&data);
        dt.push(0x80);
        assert_eq!(dt, build_dt(&data, true));
        all.extend(dt);
        all.extend(EF);
        all.extend(ET);
        let st = feed(&mut m, 0, &all);
        assert_eq!(end(&st), Some((TransferState::Done, None)));
        assert_eq!(m.info().done, 256);
        assert_eq!(std::fs::read(tmp.path().join("V.BIN")).unwrap(), data);
    }

    #[test]
    fn rx_timeout_keeps_part() {
        let tmp = tempfile::tempdir().unwrap();
        let mut m = rx(tmp.path());
        feed(&mut m, 500, &build_hd("A.TXT", 10, None));
        feed(&mut m, 1000, &DT_PLAIN);
        assert_eq!(m.deadline(), Some(1000 + T));
        // Ein halbes Paket verlängert die Frist ebenfalls.
        feed(&mut m, 2000, &[0x02]);
        assert_eq!(m.deadline(), Some(2000 + T));
        let st = m.on_tick(2000 + T);
        let (state, msg) = st.end.clone().unwrap();
        assert_eq!(state, TransferState::Failed);
        assert_eq!(msg.as_deref(), Some("Keine Daten seit 120 s"));
        assert!(st.out.is_empty());
        assert!(m.info().resumable);
        assert_eq!(
            std::fs::read(tmp.path().join("A.TXT.part")).unwrap(),
            b"Hi\n"
        );
        assert!(tmp.path().join("A.TXT.part.json").exists());
        assert_eq!(m.deadline(), None);
    }

    #[test]
    fn rx_wait_et_timeout_or_close_finishes_file() {
        // Nach EF/AF liegt alles auf der Platte: fehlt nur ET, ist die
        // Datei trotzdem fertig (Hinweis „ET fehlt“), keine Teildatei.
        for close in [false, true] {
            let tmp = tempfile::tempdir().unwrap();
            let mut m = rx(tmp.path());
            let mut all = HD_PLAIN.to_vec();
            all.extend(DT_PLAIN);
            all.extend(EF);
            let st = feed(&mut m, 0, &all);
            assert_eq!(raws(&st), vec![RF.to_vec(), AF.to_vec()]);
            assert!(end(&st).is_none());
            let st = if close {
                m.on_close("Verbindung getrennt")
            } else {
                m.on_tick(T)
            };
            let (state, msg) = st.end.clone().unwrap();
            assert_eq!(state, TransferState::Done, "close {close}");
            assert!(msg.as_deref().unwrap().contains("ET fehlt"), "{msg:?}");
            assert!(st.out.is_empty());
            assert!(st.drain.is_none());
            let i = m.info();
            assert_eq!(i.crc_ok, Some(true));
            assert!(!i.resumable);
            assert_eq!(std::fs::read(tmp.path().join("A.TXT")).unwrap(), b"Hi\n");
            assert_eq!(files_in(tmp.path()), vec!["A.TXT"]);
            assert_eq!(m.deadline(), None);
        }
    }

    #[test]
    fn rx_drain_budget_covers_packet_overhead() {
        // Rest + 2 % (DT-Köpfe, Prüfsummen) + Zuschlag.
        let tmp = tempfile::tempdir().unwrap();
        let mut m = rx(tmp.path());
        feed(&mut m, 0, &build_hd("A.BIN", 100_000, Some(0x5A6E_645C)));
        let st = m.on_abort(0);
        assert_eq!(drain(&[st]), Some((100_000 + 2_000 + 65_536, 5000)));
    }

    #[test]
    fn rx_timeout_before_header() {
        let tmp = tempfile::tempdir().unwrap();
        let mut m = rx(tmp.path());
        let st = m.on_tick(T);
        assert_eq!(st.end.unwrap().0, TransferState::Failed);
        assert!(st.out.is_empty());
        assert!(files_in(tmp.path()).is_empty());
    }

    #[test]
    fn rx_abort_sends_cn_and_drains() {
        let tmp = tempfile::tempdir().unwrap();
        let mut m = rx(tmp.path());
        feed(&mut m, 0, &build_hd("A.TXT", 1000, None));
        feed(&mut m, 0, &DT_PLAIN);
        let st = m.on_abort(0);
        let cn = [
            0x18, 0x0F, b'A', b'b', b'o', b'r', b't', b'e', b'd', b' ', b'b', b'y', b' ', b'u',
            b's', b'e', b'r',
        ];
        assert_eq!(raws(std::slice::from_ref(&st)), vec![cn.to_vec()]);
        assert_eq!(st.end.as_ref().unwrap().0, TransferState::Aborted);
        let Some(Drain {
            budget, quiet_ms, ..
        }) = st.drain
        else {
            panic!("drain erwartet");
        };
        assert_eq!((budget, quiet_ms), (997 + 19 + 65536, 5000));
        assert!(m.info().resumable);
        let part = tmp.path().join("A.TXT.part");
        assert_eq!(std::fs::read(&part).unwrap(), b"Hi\n");
        assert!(read_meta(&part).is_some());
    }

    #[test]
    fn rx_et_before_header_and_nr() {
        let tmp = tempfile::tempdir().unwrap();
        let mut m = rx(tmp.path());
        let st = feed(&mut m, 0, &ET);
        assert_eq!(raws(&st), vec![AT.to_vec()]);
        assert_eq!(end(&st).unwrap().0, TransferState::Failed);
        let mut m = rx(tmp.path());
        let st = feed(&mut m, 0, &reason(0x15, "busy"));
        assert!(raws(&st).is_empty());
        assert_eq!(
            end(&st),
            Some((
                TransferState::Failed,
                Some("Gegenstelle nicht bereit: busy".into())
            ))
        );
        assert!(files_in(tmp.path()).is_empty());
    }

    #[test]
    fn rx_split_across_frames() {
        let mut all = HD_YAPPC.to_vec();
        all.extend(DT_YAPPC);
        all.extend(EF);
        all.extend(ET);
        for cut in 1..all.len() {
            let tmp = tempfile::tempdir().unwrap();
            let mut m = rx(tmp.path());
            let mut st = feed(&mut m, 0, &all[..cut]);
            st.extend(feed(&mut m, 0, &all[cut..]));
            assert_eq!(
                raws(&st),
                vec![RT.to_vec(), AF.to_vec(), AT.to_vec()],
                "cut {cut}"
            );
            assert_eq!(end(&st), Some((TransferState::Done, None)), "cut {cut}");
            assert_eq!(std::fs::read(tmp.path().join("A.TXT")).unwrap(), b"Hi\n");
        }
    }

    #[test]
    fn rx_existing_target_gets_new_name() {
        let tmp = tempfile::tempdir().unwrap();
        std::fs::write(tmp.path().join("A.TXT"), b"alt").unwrap();
        let mut m = rx(tmp.path());
        let mut all = HD_PLAIN.to_vec();
        all.extend(DT_PLAIN);
        all.extend(EF);
        all.extend(ET);
        feed(&mut m, 0, &all);
        assert_eq!(m.info().name, "A (2).TXT");
        assert_eq!(std::fs::read(tmp.path().join("A.TXT")).unwrap(), b"alt");
        assert_eq!(
            std::fs::read(tmp.path().join("A (2).TXT")).unwrap(),
            b"Hi\n"
        );
    }

    #[test]
    fn rx_unsafe_name_is_cleaned() {
        let tmp = tempfile::tempdir().unwrap();
        let mut m = rx(tmp.path());
        feed(&mut m, 0, &build_hd("..\\..\\x/b?d.txt", 1, None));
        assert_eq!(m.info().name, "b_d.txt");
        assert!(tmp.path().join("b_d.txt.part").exists());
    }

    /// Kompletter YAPP-Empfang einer Datei `name` mit `data` (ohne Datum).
    fn rx_whole(dir: &Path, name: &str, data: &[u8]) -> Vec<Step> {
        let mut m = rx(dir);
        let mut all = build_hd(name, data.len() as u64, None);
        all.extend(build_dt(data, false));
        all.extend(EF);
        all.extend(ET);
        feed(&mut m, 0, &all)
    }

    #[test]
    fn rx_peer_cannot_plant_resumable_part() {
        let tmp = tempfile::tempdir().unwrap();
        let d = tmp.path();
        let json = br#"{"protocol":"yapp","size":10,"md5":null}"#;
        let st = rx_whole(d, "x.bin.part", b"BOESE");
        assert_eq!(end(&st).unwrap().0, TransferState::Done);
        let st = rx_whole(d, "x.bin.part.json", json);
        assert_eq!(end(&st).unwrap().0, TransferState::Done);
        assert_eq!(files_in(d), vec!["x.bin.part.json_", "x.bin.part_"]);
        // Späterer Empfang von `x.bin`: neu (RF), nicht fortgesetzt (RE).
        let mut m = rx(d);
        let st = feed(&mut m, 0, &build_hd("x.bin", 10, None));
        assert_eq!(raws(&st), vec![RF.to_vec()]);
        assert_eq!(m.info().done, 0);
    }

    #[test]
    fn rx_close_keeps_part_and_ids_are_claimed() {
        let tmp = tempfile::tempdir().unwrap();
        let mut m = rx(tmp.path());
        feed(&mut m, 0, &HD_PLAIN);
        m.bound(7);
        m.bound(8);
        assert!(m.on_delivered(0, 9).is_none());
        assert!(m.on_delivered(0, 7).is_some());
        assert_eq!(m.pending_ids(), vec![8]);
        assert!(!m.comp_by_us());
        let st = m.on_close("Verbindung getrennt");
        assert_eq!(
            st.end,
            Some((TransferState::Failed, Some("Verbindung getrennt".into())))
        );
        assert!(st.out.is_empty());
        assert!(m.info().resumable);
        assert!(tmp.path().join("A.TXT.part").exists());
    }

    #[test]
    fn rx_empty_file() {
        let tmp = tempfile::tempdir().unwrap();
        let mut m = rx(tmp.path());
        let mut all = build_hd("leer.txt", 0, None);
        all.extend(EF);
        all.extend(ET);
        let st = feed(&mut m, 0, &all);
        assert_eq!(end(&st), Some((TransferState::Done, None)));
        assert_eq!(std::fs::read(tmp.path().join("leer.txt")).unwrap(), b"");
    }

    // --- Senden ---

    use super::super::testkit::*;
    use super::super::{TransferDirection, TxCompression, TxPrep, Xfer};
    use crate::transfer::yapp::build_re;

    /// Testdatei mit Änderungszeit 2025-03-14 12:34:56 Ortszeit (Vektor 5.2:
    /// DOS-Zeit `5A6E645C`).
    fn tx_prep(dir: &Path, name: &str, data: &[u8]) -> TxPrep {
        use chrono::TimeZone;
        let path = dir.join(name);
        std::fs::write(&path, data).unwrap();
        let local = chrono::Local
            .with_ymd_and_hms(2025, 3, 14, 12, 34, 56)
            .single()
            .unwrap();
        let f = std::fs::File::options().write(true).open(&path).unwrap();
        f.set_modified(local.into()).unwrap();
        drop(f);
        TxPrep {
            path: path.clone(),
            name: name.to_string(),
            data: data.to_vec(),
            meta: std::fs::metadata(&path).unwrap(),
            compression: TxCompression::None,
            comp_by_us: false,
            temp: None,
            port: hamterm_transport::PortId(1),
        }
    }

    /// Sender wie in der Engine: SI gebunden (Id 1).
    fn tx(dir: &Path, data: &[u8]) -> YappTx {
        let (mut m, _) = YappTx::new(tx_prep(dir, "A.TXT", data), 0, T);
        m.bound(1);
        m
    }

    fn bind_all(m: &mut YappTx, st: &Step, next: &mut u64) {
        for o in &st.out {
            if matches!(o, Out::Raw(_)) {
                m.bound(*next);
                *next += 1;
            }
        }
    }

    /// Wie die Engine: im Textmodus `on_text`, sonst Bytes; Ausgaben
    /// bekommen fortlaufende Sende-Ids ab `next`.
    fn tx_feed(m: &mut YappTx, now: u64, data: &[u8], next: &mut u64) -> Vec<Step> {
        let mut rest = data;
        let mut steps = Vec::new();
        while !rest.is_empty() {
            let (n, st) = if m.binary_rx() {
                m.on_bytes(now, rest)
            } else {
                match m.on_text(now, rest) {
                    Some(r) => r,
                    None => (rest.len(), Step::default()),
                }
            };
            bind_all(m, &st, next);
            let end = st.end.is_some();
            steps.push(st);
            rest = &rest[n..];
            if end {
                break;
            }
        }
        steps
    }

    /// Sender nach RR und Antwort `answer` (Ids ab 2).
    fn tx_running(dir: &Path, data: &[u8], answer: &[u8]) -> (YappTx, Vec<Vec<u8>>, u64) {
        let mut m = tx(dir, data);
        let mut next = 2;
        tx_feed(&mut m, 0, &RR, &mut next);
        let raw = raws(&tx_feed(&mut m, 0, answer, &mut next));
        (m, raw, next)
    }

    fn cn(r: &str) -> Vec<u8> {
        reason(0x18, r)
    }

    #[test]
    fn tx_start_sends_si() {
        let tmp = tempfile::tempdir().unwrap();
        let (m, st) = YappTx::new(tx_prep(tmp.path(), "A.TXT", b"Hi\n"), 100, T);
        assert_eq!(raws(std::slice::from_ref(&st)), vec![vec![0x05, 0x01]]);
        assert_eq!(SI, [0x05, 0x01]);
        assert!(st.emit && st.end.is_none());
        let i = m.info();
        assert_eq!(i.protocol, TransferProtocol::Yapp);
        assert_eq!(i.direction, TransferDirection::Tx);
        assert_eq!(i.state, TransferState::Waiting);
        assert_eq!((i.name.as_str(), i.size, i.done), ("A.TXT", 3, 0));
        assert_eq!(i.path, tmp.path().join("A.TXT").to_string_lossy());
        assert!(!i.resumable);
        // Textmodus bis zur Antwort; Senden gesperrt.
        assert!(!m.binary_rx() && m.blocks_send());
        assert_eq!(m.deadline(), Some(100 + T));
    }

    #[test]
    fn tx_waits_for_rr_in_text() {
        let tmp = tempfile::tempdir().unwrap();
        let mut m = tx(tmp.path(), b"Hi\n");
        // Text ohne Antwort bleibt ganz Text.
        assert!(m.on_text(0, b"(OE2WAO) BBS >\r").is_none());
        assert!(m.on_text(0, b"x\x15\x02ab\x18").is_none());
        let text = b"Now waiting for YAPP-file A.TXT\r";
        let mut frame = text.to_vec();
        frame.extend(RR);
        let (n, st) = m.on_text(0, &frame).unwrap();
        assert_eq!(n, text.len(), "Text davor bleibt Text");
        assert!(st.out.is_empty() && st.end.is_none());
        assert!(m.binary_rx());
        let mut next = 2;
        let st = tx_feed(&mut m, 0, &frame[n..], &mut next);
        assert_eq!(raws(&st), vec![HD_YAPPC.to_vec()]);
        assert!(end(&st).is_none());
        // NR/CN zählen nur am Frame-Anfang.
        let mut m = tx(tmp.path(), b"Hi\n");
        let (n, _) = m.on_text(0, &reason(0x15, "busy")).unwrap();
        assert_eq!(n, 0);
    }

    #[test]
    fn tx_hd_has_date_and_yappc_offer() {
        let tmp = tempfile::tempdir().unwrap();
        let mut m = tx(tmp.path(), b"Hi\n");
        let mut next = 2;
        let st = tx_feed(&mut m, 0, &RR, &mut next);
        // Vektor 5.2: HD mit Datum 5A6E645C.
        assert_eq!(raws(&st), vec![HD_YAPPC.to_vec()]);
        assert_eq!(m.info().state, TransferState::Waiting);
        // Erneutes RR wird ignoriert.
        let st = tx_feed(&mut m, 0, &RR, &mut next);
        assert!(raws(&st).is_empty() && end(&st).is_none());
    }

    #[test]
    fn tx_rf_sends_plain_dt() {
        let tmp = tempfile::tempdir().unwrap();
        let (m, raw, _) = tx_running(tmp.path(), b"Hi\n", &RF);
        assert_eq!(raw, vec![DT_PLAIN.to_vec(), vec![0x03, 0x01]]);
        assert_eq!(m.info().state, TransferState::Running);
    }

    #[test]
    fn tx_rt_sends_dt_with_chk() {
        let tmp = tempfile::tempdir().unwrap();
        let (_, raw, _) = tx_running(tmp.path(), b"Hi\n", &RT);
        assert_eq!(raw, vec![DT_YAPPC.to_vec(), EF.to_vec()]);
        // RF/RT direkt nach SI (ohne Header): ebenfalls Daten.
        let mut m = tx(tmp.path(), b"Hi\n");
        let mut next = 2;
        let st = tx_feed(&mut m, 0, &RT, &mut next);
        assert_eq!(raws(&st), vec![DT_YAPPC.to_vec(), EF.to_vec()]);
    }

    #[test]
    fn tx_block_size_250() {
        let tmp = tempfile::tempdir().unwrap();
        let data: Vec<u8> = (0..1000u32).map(|i| (i % 251) as u8).collect();
        let (_, raw, _) = tx_running(tmp.path(), &data, &RF);
        let mut want: Vec<Vec<u8>> = data.chunks(250).map(|c| build_dt(c, false)).collect();
        want.push(EF.to_vec());
        assert_eq!(raw, want);
        assert!(raw[..4].iter().all(|b| b[..2] == [0x02, 250]));
    }

    #[test]
    fn tx_resume_re_starts_at_offset() {
        let tmp = tempfile::tempdir().unwrap();
        let data = data300();
        // Vektor 5.3: RE 100 mit `C` ⇒ YAPP-C ab Byte 100.
        let re = vec![0x15, 0x08, 0x52, 0x00, 0x31, 0x30, 0x30, 0x00, 0x43, 0x00];
        assert_eq!(re, build_re(100, true));
        let (m, raw, _) = tx_running(tmp.path(), &data, &re);
        assert_eq!(
            raw,
            vec![build_dt(&data[100..300], true), EF.to_vec()],
            "erste DT ab Byte 100"
        );
        assert_eq!(m.info().done, 100);
        assert_eq!(m.info().state, TransferState::Running);
        // Plain-RE: ohne Prüfsumme.
        let (_, raw, _) = tx_running(tmp.path(), &data, &build_re(250, false));
        assert_eq!(raw, vec![build_dt(&data[250..], false), EF.to_vec()]);
        // RE = Größe: sofort EF.
        let (_, raw, _) = tx_running(tmp.path(), &data, &build_re(300, true));
        assert_eq!(raw, vec![EF.to_vec()]);
        // RE hinter dem Dateiende: CN.
        let mut m = tx(tmp.path(), &data);
        let mut next = 2;
        tx_feed(&mut m, 0, &RR, &mut next);
        let st = tx_feed(&mut m, 0, &build_re(5000, true), &mut next);
        assert_eq!(raws(&st), vec![cn("Invalid resume position")]);
        let (state, msg) = end(&st).unwrap();
        assert_eq!(state, TransferState::Failed);
        assert!(msg.unwrap().contains("5000"));
        assert!(drain(&st).is_some());
    }

    #[test]
    fn tx_nr_fails_with_reason() {
        let tmp = tempfile::tempdir().unwrap();
        // Direkt nach SI (Frame-Anfang).
        let mut m = tx(tmp.path(), b"Hi\n");
        let mut next = 2;
        let st = tx_feed(&mut m, 0, &reason(0x15, "busy"), &mut next);
        assert!(raws(&st).is_empty());
        assert_eq!(
            end(&st),
            Some((
                TransferState::Failed,
                Some("Gegenstelle nicht bereit: busy".into())
            ))
        );
        // Nach dem Header.
        let mut m = tx(tmp.path(), b"Hi\n");
        tx_feed(&mut m, 0, &RR, &mut next);
        let st = tx_feed(&mut m, 0, &reason(0x15, "File exists"), &mut next);
        assert!(raws(&st).is_empty());
        assert_eq!(
            end(&st),
            Some((
                TransferState::Failed,
                Some("Gegenstelle nicht bereit: File exists".into())
            ))
        );
    }

    #[test]
    fn tx_si_retries_twice_then_fails() {
        let tmp = tempfile::tempdir().unwrap();
        let mut m = tx(tmp.path(), b"Hi\n");
        let mut si = 1;
        for k in 1..=2u64 {
            assert_eq!(m.deadline(), Some(k * T));
            let st = m.on_tick(k * T);
            assert!(st.end.is_none());
            assert_eq!(raws(std::slice::from_ref(&st)), vec![SI.to_vec()]);
            si += 1;
            m.bound(10 + k);
        }
        assert_eq!(m.deadline(), Some(3 * T));
        let st = m.on_tick(3 * T);
        assert_eq!(
            st.end,
            Some((TransferState::Failed, Some("Keine Antwort".into())))
        );
        assert!(st.out.is_empty());
        assert_eq!(si, 3, "3 SI insgesamt");
        // Wiederholung auch nach angefangener Antwort (Textmodus danach).
        let mut m = tx(tmp.path(), b"Hi\n");
        let mut next = 2;
        tx_feed(&mut m, 0, &[0x15], &mut next);
        assert!(m.binary_rx());
        let st = m.on_tick(T);
        assert_eq!(raws(std::slice::from_ref(&st)), vec![SI.to_vec()]);
        assert!(!m.binary_rx());
    }

    #[test]
    fn tx_window_limits_inflight() {
        let tmp = tempfile::tempdir().unwrap();
        let data = vec![1u8; 10_000];
        let (mut m, raw, _) = tx_running(tmp.path(), &data, &RF);
        // 17 × 250 Bytes: Fenster (4096) voll, noch kein EF.
        assert_eq!(raw.len(), 17);
        assert!(raw.iter().all(|b| b[0] == 0x02));
        assert!(m.on_delivered(0, 99).is_none());
        // SI und HD: beansprucht, kein neuer Block.
        assert!(m.on_delivered(0, 1).unwrap().out.is_empty());
        assert!(m.on_delivered(0, 2).unwrap().out.is_empty());
        let st = m.on_delivered(600, 3).unwrap();
        assert_eq!(st.out.len(), 1);
        assert_eq!(m.info().done, 250);
    }

    #[test]
    fn tx_cn_in_sending_replies_ca() {
        let tmp = tempfile::tempdir().unwrap();
        let (mut m, _, mut next) = tx_running(tmp.path(), &[2u8; 10_000], &RT);
        // Anderes wird während des Sendens ignoriert.
        let st = tx_feed(&mut m, 0, &[0x06, 0x01, 0xFF, 0x06, 0x03], &mut next);
        assert!(raws(&st).is_empty() && end(&st).is_none());
        let st = tx_feed(&mut m, 0, &cn("Stop"), &mut next);
        assert_eq!(raws(&st), vec![CA.to_vec()]);
        assert_eq!(
            end(&st),
            Some((
                TransferState::Failed,
                Some("Gegenstelle bricht ab: Stop".into())
            ))
        );
        // Unbestätigte Ids gehen an die Engine.
        assert!(!m.pending_ids().is_empty());
        assert!(m.pending_ids().is_empty());
        // Auch während des Wartens auf die Header-Antwort.
        let mut m = tx(tmp.path(), b"Hi\n");
        tx_feed(&mut m, 0, &RR, &mut next);
        let st = tx_feed(&mut m, 0, &[0x18, 0x00], &mut next);
        assert_eq!(raws(&st), vec![CA.to_vec()]);
        assert_eq!(end(&st).unwrap().0, TransferState::Failed);
    }

    #[test]
    fn tx_ef_af_et_at_done() {
        let tmp = tempfile::tempdir().unwrap();
        let mut m = tx(tmp.path(), b"Hi\n");
        let mut next = 2;
        tx_feed(&mut m, 10, &RR, &mut next);
        let st = tx_feed(&mut m, 20, &RT, &mut next);
        assert_eq!(raws(&st), vec![DT_YAPPC.to_vec(), EF.to_vec()]);
        assert_eq!(m.deadline(), Some(20 + 300_000), "AF-Frist 300 s");
        let st = tx_feed(&mut m, 30, &AF, &mut next);
        assert_eq!(raws(&st), vec![ET.to_vec()]);
        assert!(end(&st).is_none());
        assert_eq!(m.deadline(), Some(30 + 30_000), "AT-Frist 30 s");
        let st = tx_feed(&mut m, 40, &AT, &mut next);
        assert!(raws(&st).is_empty());
        assert_eq!(end(&st), Some((TransferState::Done, None)));
        assert_eq!(m.info().done, 3);
        assert_eq!(m.deadline(), None);
    }

    #[test]
    fn tx_at_timeout_done_with_note() {
        let tmp = tempfile::tempdir().unwrap();
        let (mut m, _, mut next) = tx_running(tmp.path(), b"Hi\n", &RT);
        tx_feed(&mut m, 0, &AF, &mut next);
        let st = m.on_tick(30_000);
        assert!(st.out.is_empty());
        assert_eq!(
            st.end,
            Some((TransferState::Done, Some("AT nicht bestätigt".into())))
        );
        assert_eq!(m.info().done, 3);
    }

    #[test]
    fn tx_af_timeout_cancels() {
        let tmp = tempfile::tempdir().unwrap();
        let (mut m, _, _) = tx_running(tmp.path(), b"Hi\n", &RT);
        let st = m.on_tick(300_000);
        assert_eq!(raws(std::slice::from_ref(&st)), vec![cn("Timeout")]);
        assert_eq!(st.end.unwrap().0, TransferState::Failed);
    }

    #[test]
    fn tx_abort_sends_cn_and_drains() {
        let tmp = tempfile::tempdir().unwrap();
        let zdir = tempfile::tempdir().unwrap();
        let zpath = zdir.path().to_path_buf();
        let mut prep = tx_prep(tmp.path(), "A.TXT", &[4u8; 10_000]);
        prep.temp = Some(zdir);
        let (mut m, _) = YappTx::new(prep, 0, T);
        m.bound(1);
        let mut next = 2;
        tx_feed(&mut m, 0, &RR, &mut next);
        tx_feed(&mut m, 0, &RF, &mut next);
        let st = m.on_abort(0);
        assert_eq!(raws(std::slice::from_ref(&st)), vec![cn("Aborted by user")]);
        assert_eq!(st.end.as_ref().unwrap().0, TransferState::Aborted);
        assert_eq!(drain(std::slice::from_ref(&st)), Some((1024, 5000)));
        assert_eq!(m.deadline(), None);
        assert!(!zpath.exists(), "Temp-Ordner gelöscht");
        // Vor der Antwort (Textmodus): CN, aber kein Schlucken.
        let mut m = tx(tmp.path(), b"Hi\n");
        let st = m.on_abort(0);
        assert_eq!(raws(std::slice::from_ref(&st)), vec![cn("Aborted by user")]);
        assert!(st.drain.is_none());
    }

    #[test]
    fn tx_close_fails_and_claims_ids() {
        let tmp = tempfile::tempdir().unwrap();
        let (mut m, _, _) = tx_running(tmp.path(), &[5u8; 9000], &RF);
        let st = m.on_close("Verbindung getrennt");
        assert_eq!(
            st.end,
            Some((TransferState::Failed, Some("Verbindung getrennt".into())))
        );
        assert!(st.out.is_empty());
        let mut ids = m.pending_ids();
        ids.sort();
        assert_eq!(ids, (1..=19).collect::<Vec<u64>>());
    }

    /// Info-Feld eines gesendeten I-Frames (Monitor, ohne Digipeater).
    fn iframe_infos(ev: &[crate::engine::Event]) -> Vec<Vec<u8>> {
        use crate::monitor::Dir;
        ev.iter()
            .filter_map(|e| match e {
                crate::engine::Event::Monitor(m)
                    if m.dir == Dir::Tx && m.summary.as_ref().is_some_and(|s| s.kind == "I") =>
                {
                    Some(m.raw[16..].to_vec())
                }
                _ => None,
            })
            .collect()
    }

    #[tokio::test]
    async fn tx_send_file_starts_yapp() {
        let mut t = engine(true);
        let src = t.dir.path().join("A.TXT");
        std::fs::write(&src, b"Hi\n").unwrap();
        t.e.send_file(t.id, &src, TxCompression::None, TransferProtocol::Yapp)
            .unwrap();
        let ev = t.events();
        // SI als eigener I-Frame.
        assert_eq!(iframe_infos(&ev), vec![SI.to_vec()]);
        assert_eq!(states(&ev), vec![TransferState::Waiting]);
        assert_eq!(
            t.e.send_user(t.id, "x\n"),
            Err(super::super::MSG_TX_BUSY.to_string())
        );
        // Text der Box vor RR bleibt Text, RR nicht im Terminal.
        let mut frame = b"Now waiting for YAPP-file A.TXT\r".to_vec();
        frame.extend(RR);
        t.e.rx_stream(t.id, &frame);
        let ev = t.events();
        assert_eq!(text_of(&ev), "Now waiting for YAPP-file A.TXT\n");
        let hd = iframe_infos(&ev);
        assert_eq!(hd.len(), 1);
        // HD mit Datum (Ortszeit der Datei), Name und Größe wie Vektor 5.2.
        assert_eq!(&hd[0][..10], &HD_YAPPC[..10]);
        assert_eq!(hd[0].len(), HD_YAPPC.len());
        t.e.rx_stream(t.id, &RF);
        t.e.rx_stream(t.id, &AF);
        let mut at = AT.to_vec();
        at.extend(b"YAPP-RX OK\r");
        t.e.rx_stream(t.id, &at);
        let ev = t.events();
        // Link-Fenster 4 Frames (ohne Bestätigungen): ET bleibt im Link-Puffer.
        assert_eq!(iframe_infos(&ev), vec![DT_PLAIN.to_vec(), EF.to_vec()]);
        assert!(t.e.sessions[&t.id].link.has_pending_data());
        assert_eq!(
            states(&ev),
            vec![TransferState::Running, TransferState::Done]
        );
        assert_eq!(text_of(&ev), "YAPP-RX OK\n");
        assert!(t.e.sessions[&t.id].xfer.is_none());
    }

    fn unpacked(ev: &[crate::engine::Event]) -> Vec<Vec<u8>> {
        iframe_infos(ev)
            .into_iter()
            .map(|i| crate::transfer::huffman::decompress(&i).unwrap_or(i))
            .collect()
    }

    #[tokio::test]
    async fn tx_huffman_comp_toggles() {
        for finish in [true, false] {
            let mut t = engine(true);
            let src = t.dir.path().join("A.TXT");
            std::fs::write(&src, b"Hi\n").unwrap();
            t.e.send_file(t.id, &src, TxCompression::Huffman, TransferProtocol::Yapp)
                .unwrap();
            assert!(t.e.sessions[&t.id].comp);
            let ev = t.events();
            // `//COMP 1` ungepackt, danach SI gepackt als eigener Frame.
            let infos = iframe_infos(&ev);
            assert_eq!(infos.len(), 2);
            assert_eq!(infos[0], b"//COMP 1\r");
            assert_eq!(unpacked(&ev)[1], SI);
            t.e.rx_stream(t.id, &RR);
            t.e.rx_stream(t.id, &RT);
            let mut ev = t.events();
            // Das Link-Fenster (4 Frames, ohne Bestätigungen) hält spätere
            // Sendungen zurück, daher den Zustand prüfen.
            if finish {
                t.e.rx_stream(t.id, &AF);
                t.e.rx_stream(t.id, &AT);
                ev.extend(t.events());
                assert_eq!(states(&ev).last(), Some(&TransferState::Done));
                // `//COMP 0` ging (gepackt) an den Link: Nachlauf bis zu
                // seiner Bestätigung.
                let until = t.e.sessions[&t.id].comp_rx_until;
                assert!(until.is_some_and(|u| u != u64::MAX), "{until:?}");
            } else {
                t.e.abort_transfer(t.id).unwrap();
                ev.extend(t.events());
                assert_eq!(states(&ev).last(), Some(&TransferState::Aborted));
                // Nur hier aus, kein `//COMP 0` an die Gegenstelle.
                assert_eq!(t.e.sessions[&t.id].comp_rx_until, Some(u64::MAX));
            }
            assert!(!t.e.sessions[&t.id].comp);
            assert!(!matches!(t.e.sessions[&t.id].xfer, Some(Xfer::Proto(_))));
        }
    }
}
