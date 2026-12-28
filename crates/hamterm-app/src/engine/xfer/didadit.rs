//! DIDADIT-Empfang als Zustandsautomat (Spec 0.9.1, OpenBCM-kompatibel;
//! Protokollwerte siehe `docs/protokolle/didadit.md`).
//!
//! Ablauf: Nach der Zeile `#DIDADIT#` gehören alle Empfangsbytes dem
//! Automaten. INFO → `#OK#` + START (mit Fortsetzen einer passenden
//! Teildatei), DATA lückenlos in `<Name>.part` (Stücke hinter einer Lücke
//! warten im Speicher), FIN → FINACK bzw. REQ für die fehlenden Bereiche,
//! solange jede Runde etwas bringt. Nach Abbruch, Fehler, Zeitablauf oder
//! Verbindungsende bleiben `.part` und `.part.json` liegen (`resumable`).

use std::collections::{BTreeMap, VecDeque};
use std::fs::File;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

use super::autobin::{parse_answer, Answer, LineScan};
use super::{
    Drain, Machine, Out, Progress, Step, TransferDirection, TransferInfo, TransferProtocol,
    TransferState, TxPrep, Window, MAX_RECEIVE_BYTES, WINDOW_BYTES,
};
use crate::transfer::didadit::{
    data_payload, encode_block, md5_bytes, parse_data, parse_req, req_payload, Block, BlockReader,
    BlockType, Info, Md5Stream, Start, FEND,
};
use crate::transfer::files::{self, OpenParts, PartClaim, PartMeta};

/// Größte Blockgröße, die wir im START zusagen.
const MAX_BLOCKSIZE: u32 = 4096;
/// Verfahrensname in der Begleitdatei.
const META_PROTOCOL: &str = "didadit";
/// Nach Abbruch/Fehler: so lange ohne Bytes, bis wieder Text gilt (ms).
const DRAIN_QUIET_MS: u64 = 5000;
/// Beim Empfang: OpenBCM sendet nach ABORT die Datei zu Ende, über Funk mit
/// Pausen von 5–10 s zwischen den Daten (Lücke, Wiederholung). Regulär endet
/// das Schlucken am ERR-Block der Box (`Drain::until_end`); jeder Frame der
/// Gegenstelle (auch Abfragen) verlängert die Frist.
const RX_DRAIN_QUIET_MS: u64 = 6_000;
/// Zuschlag zum Schluck-Budget (Protokollblöcke, Wiederholungen).
const DRAIN_EXTRA: u64 = 65_536;
/// Wartezeit auf den INFO-Block nach `#DIDADIT#` (ms); danach war die
/// Zeile nur Text (z. B. zitiert) und die Bytes gehen ans Terminal. Lang
/// genug für Wiederholungen auf schlechter Strecke.
const INFO_WAIT_MS: u64 = 60_000;
/// Folgt Text, ohne dass ein Block beginnt: nur so lange ab dem ersten Text.
const TEXT_WAIT_MS: u64 = 10_000;
/// Höchstens so viele Bytes vor dem INFO-Block zurückhalten.
const MAX_HELD: usize = 16 * 1024;
/// Höchstens so viele getrennte Stücke hinter Lücken merken; weitere werden
/// verworfen und später nachgefordert (Schutz vor vielen winzigen Blöcken).
const MAX_AHEAD: usize = 1024;
/// Höchstens so viele Bereiche je REQ (8 Bytes je Bereich). Bei mehr Lücken
/// werden die nächstgelegenen zusammengefasst: Ein REQ deckt immer alles
/// Fehlende ab, denn Sender geben nach wenigen Runden auf (hamterm nach 3).
const MAX_REQ_RANGES: usize = 128;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Phase {
    /// Warten auf den INFO-Block.
    WaitInfo,
    /// START gesendet, DATA/FIN erwartet.
    Receiving,
    /// Beendet (Erfolg oder Fehler).
    Done,
}

pub(in crate::engine) struct DidaditRx {
    info: TransferInfo,
    dir: PathBuf,
    timeout: u64,
    deadline: u64,
    /// Späteste Frist für den INFO-Block.
    info_until: u64,
    /// Erster Text nach `#DIDADIT#`, solange kein Block begonnen hat.
    text_since: Option<u64>,
    phase: Phase,
    reader: BlockReader,
    /// Teildatei (`<Ziel>.part`) und offene Datei.
    part: Option<PathBuf>,
    file: Option<File>,
    /// Bisher geschriebene Bytes (= nächster erwarteter Offset).
    pos: u64,
    /// Stücke hinter einer Lücke (Offset → Bytes), ohne Überlappung. Sie
    /// kommen erst in die Teildatei, wenn die Lücke davor gefüllt ist: Die
    /// Teildatei hat nie Löcher, auch nicht nach einem Absturz.
    ahead: BTreeMap<u64, Vec<u8>>,
    md5: Md5Stream,
    /// MD5 laut INFO (Hex, klein; leer = keine Angabe).
    want_md5: String,
    /// Vorhandene Bytes beim letzten REQ.
    req_have: Option<u64>,
    /// Gebundene, noch unbestätigte Sende-Ids.
    ids: Vec<u64>,
    progress: Progress,
    /// Bytes vor dem INFO-Block (gehen bei stillem Ende als Text zurück).
    held: Vec<u8>,
    /// Bereinigter Name laut INFO (Grundlage für Ausweichnamen).
    base_name: String,
    /// Offene Teildateien aller Empfänge; `claim` belegt die eigene.
    open: OpenParts,
    claim: Option<PartClaim>,
}

/// Hex-MD5 (32 Zeichen) als 16 Bytes.
fn md5_from_hex(s: &str) -> Option<[u8; 16]> {
    if s.len() != 32 || !s.is_ascii() {
        return None;
    }
    let mut m = [0u8; 16];
    for (i, b) in m.iter_mut().enumerate() {
        *b = u8::from_str_radix(&s[2 * i..2 * i + 2], 16).ok()?;
    }
    Some(m)
}

fn with_suffix(p: &Path, suffix: &str) -> PathBuf {
    let mut s = p.as_os_str().to_owned();
    s.push(suffix);
    PathBuf::from(s)
}

/// Längster übernommener ERR-Text der Gegenstelle (Zeichen, Spec: 80 Byte).
const MAX_ERR_TEXT: usize = 80;

/// Meldung zu ABORT/ERR der Gegenstelle: bei ERR mit Text (Latin-1,
/// Steuerzeichen als Leerzeichen, Rand getrimmt, höchstens 80 Zeichen).
fn peer_stop_msg(b: &Block) -> String {
    const WHAT: &str = "Gegenstelle bricht ab";
    if b.typ != BlockType::Err as u16 {
        return WHAT.to_string();
    }
    let text: String = b
        .data
        .iter()
        .map(|&x| char::from(x))
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    let text: String = text.trim().chars().take(MAX_ERR_TEXT).collect();
    let text = text.trim_end();
    if text.is_empty() {
        WHAT.to_string()
    } else {
        format!("{WHAT}: {text}")
    }
}

fn end_step(state: TransferState, msg: impl Into<String>) -> Step {
    Step {
        end: Some((state, Some(msg.into()))),
        ..Step::default()
    }
}

/// Neue oder fortgesetzte Teildatei: (Teildatei, Ziel, offene Datei,
/// vorhandene Bytes, MD5-Strom über die vorhandenen Bytes).
type Opened = (PathBuf, PathBuf, File, u64, Md5Stream);

impl DidaditRx {
    /// Empfang ab der Zeile `#DIDADIT#`; Dateien landen in `dir`.
    pub fn new(dir: PathBuf, now: u64, timeout: u64, open: OpenParts) -> DidaditRx {
        DidaditRx {
            info: TransferInfo {
                protocol: TransferProtocol::Didadit,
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
            deadline: now + timeout.min(INFO_WAIT_MS),
            info_until: now + timeout.min(INFO_WAIT_MS),
            text_since: None,
            phase: Phase::WaitInfo,
            reader: BlockReader::default(),
            part: None,
            file: None,
            pos: 0,
            ahead: BTreeMap::new(),
            md5: Md5Stream::new(),
            want_md5: String::new(),
            req_have: None,
            ids: Vec::new(),
            progress: Progress::default(),
            held: Vec::new(),
            base_name: String::new(),
            open,
            claim: None,
        }
    }

    /// Vor dem INFO-Block: still enden (kein Ereignis, keine Antwort), die
    /// zurückgehaltenen Bytes werden wieder Text.
    fn release(&mut self, why: &str) -> Step {
        self.phase = Phase::Done;
        Step {
            end: Some((TransferState::Failed, Some(why.into()))),
            release: Some(std::mem::take(&mut self.held)),
            ..Step::default()
        }
    }

    /// MD5-Feld eigener Blöcke (REQ, ABORT): MD5 laut INFO, sonst Nullen.
    fn md5_field(&self) -> [u8; 16] {
        md5_from_hex(&self.want_md5).unwrap_or([0; 16])
    }

    fn abort_block(&self) -> Vec<u8> {
        encode_block(BlockType::Abort, Some(&self.md5_field()), &[])
    }

    /// Ende mit `state`; Teildatei bleibt (Datei wird geschlossen).
    fn stop(&mut self, state: TransferState, msg: impl Into<String>) -> Step {
        self.close();
        end_step(state, msg)
    }

    /// Ende: Datei schließen; Stücke hinter einer Lücke gehen verloren,
    /// fortgesetzt wird ab der ersten Lücke.
    fn close(&mut self) {
        self.phase = Phase::Done;
        self.file = None;
        self.claim = None;
        self.ahead.clear();
        self.info.done = self.pos;
    }

    /// Wie `stop`, mit ABORT an die Gegenstelle und Schlucken der
    /// nachlaufenden Daten.
    fn stop_abort(&mut self, state: TransferState, msg: Option<String>) -> Step {
        let abort = self.abort_block();
        let left = self.info.size.saturating_sub(self.pos);
        self.close();
        Step {
            out: vec![Out::Raw(abort)],
            end: Some((state, msg)),
            drain: Some(Drain {
                budget: left * 2 + DRAIN_EXTRA,
                quiet_ms: RX_DRAIN_QUIET_MS,
                block_end: false,
                until_end: true,
            }),
            ..Step::default()
        }
    }

    /// Teildatei suchen (Fortsetzen) oder neu anlegen.
    fn open_part(&self, name: &str, size: u64, md5: Option<&str>) -> Result<Opened, String> {
        std::fs::create_dir_all(&self.dir)
            .map_err(|e| format!("Ordner {} nicht anlegbar: {e}", self.dir.display()))?;
        if let Some((part, have)) =
            files::find_resume(&self.dir, name, META_PROTOCOL, size, md5, &self.open)
        {
            let mut md5s = Md5Stream::new();
            let mut f = std::fs::OpenOptions::new()
                .read(true)
                .append(true)
                .open(&part)
                .map_err(|e| format!("Teildatei {} nicht lesbar: {e}", part.display()))?;
            let mut buf = vec![0u8; 64 * 1024];
            let mut read = 0u64;
            loop {
                let n = f
                    .read(&mut buf)
                    .map_err(|e| format!("Teildatei {} nicht lesbar: {e}", part.display()))?;
                if n == 0 {
                    break;
                }
                md5s.update(&buf[..n]);
                read += n as u64;
            }
            if read == have {
                // `find_resume` liefert nur `<Ziel>.part`.
                let target = part.with_extension("");
                return Ok((part, target, f, have, md5s));
            }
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
            md5: md5.map(str::to_string),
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
        Ok((part, path, f, 0, Md5Stream::new()))
    }

    /// INFO: Größe prüfen, Teildatei öffnen, `#OK#` + START.
    fn on_info(&mut self, data: &[u8]) -> Step {
        let Some(i) = Info::parse(data) else {
            // Unlesbarer INFO-Block: wie ein ungültiger Block verwerfen.
            return Step::default();
        };
        let name = files::safe_name(&i.filename);
        self.info.name = name.clone();
        self.info.size = i.size;
        let refuse = if i.size == 0 {
            Some("Angekündigte Größe 0 Bytes (leere Datei)".to_string())
        } else if i.size > MAX_RECEIVE_BYTES {
            Some(format!(
                "Angekündigte Größe {} Bytes über der Grenze von {} MB",
                i.size,
                MAX_RECEIVE_BYTES / (1024 * 1024)
            ))
        } else {
            None
        };
        let opened = match refuse {
            Some(msg) => Err(msg),
            None => {
                let md5 = (!i.md5.is_empty()).then_some(i.md5.as_str());
                self.open_part(&name, i.size, md5)
            }
        };
        let (part, target, file, have, md5s) = match opened {
            Ok(v) => v,
            Err(msg) => {
                let mut st = self.stop(TransferState::Failed, msg);
                st.out.push(Out::Text("#ABORT#\n".into()));
                return st;
            }
        };
        self.want_md5 = i.md5;
        self.base_name = name.clone();
        self.info.name = target
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or(name);
        self.info.path = target.to_string_lossy().into_owned();
        self.info.done = have;
        self.info.resumable = true;
        self.pos = have;
        self.md5 = md5s;
        self.claim = Some(self.open.claim(&part));
        self.part = Some(part);
        self.file = Some(file);
        self.phase = Phase::Receiving;
        let start = Start {
            offset: have,
            blocksize: (i.blocksize > 0).then(|| i.blocksize.min(MAX_BLOCKSIZE)),
        };
        Step {
            out: vec![
                Out::Text("#OK#\n".into()),
                Out::Raw(encode_block(BlockType::Start, None, &start.to_data())),
            ],
            emit: true,
            ..Step::default()
        }
    }

    fn on_data(&mut self, now: u64, payload: &[u8]) -> Step {
        let Some((off, chunk)) = parse_data(payload) else {
            return Step::default();
        };
        let off = u64::from(off);
        let end = off + chunk.len() as u64;
        if end <= self.pos || chunk.is_empty() {
            // Schon vorhanden (Wiederholung): ignorieren.
            return Step::default();
        }
        if end > self.info.size {
            return self.stop_abort(
                TransferState::Failed,
                Some("Daten über die angekündigte Größe hinaus".into()),
            );
        }
        if let Err(e) = self.store(off, chunk) {
            return self.stop_abort(
                TransferState::Failed,
                Some(format!("Datei nicht beschreibbar: {e}")),
            );
        }
        self.info.done = self.have();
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

    /// Nimmt ein Stück auf, dessen Ende hinter `pos` liegt: in die Datei,
    /// wenn es anschließt, sonst merken. Überlappt es Vorhandenes, zählt
    /// nur das Neue.
    fn store(&mut self, off: u64, chunk: &[u8]) -> std::io::Result<()> {
        if off > self.pos {
            self.hold(off, chunk);
            return Ok(());
        }
        self.append(&chunk[(self.pos - off) as usize..])?;
        // Gemerkte Stücke, die jetzt anschließen.
        while let Some(e) = self.ahead.first_entry() {
            if *e.key() > self.pos {
                break;
            }
            let (o, held) = e.remove_entry();
            if let Some(rest) = held.get((self.pos - o) as usize..) {
                self.append(rest)?;
            }
        }
        Ok(())
    }

    /// Schreibt an das Ende der Teildatei.
    fn append(&mut self, chunk: &[u8]) -> std::io::Result<()> {
        if let Some(f) = self.file.as_mut() {
            f.write_all(chunk)?;
        }
        self.md5.update(chunk);
        self.pos += chunk.len() as u64;
        Ok(())
    }

    /// Merkt von einem Stück hinter einer Lücke, was noch fehlt.
    fn hold(&mut self, mut off: u64, mut chunk: &[u8]) {
        while !chunk.is_empty() {
            // Vom Stück davor schon abgedeckt?
            let before = self.ahead.range(..=off).next_back();
            let before_end = before.map(|(o, d)| o + d.len() as u64);
            let known = before_end.map_or(0, |e| e.saturating_sub(off));
            let known = known.min(chunk.len() as u64);
            off += known;
            chunk = &chunk[known as usize..];
            // Neu ist alles bis zum nächsten gemerkten Stück.
            let next = self.ahead.range(off..).next().map(|(o, _)| o - off);
            let n = next.map_or(chunk.len(), |g| (g as usize).min(chunk.len()));
            if n == 0 {
                continue;
            }
            let (new, rest) = chunk.split_at(n);
            let full = self.ahead.len() >= MAX_AHEAD;
            match self.ahead.range_mut(..off).next_back() {
                Some((o, d)) if o + d.len() as u64 == off => d.extend_from_slice(new),
                _ if full => return,
                _ => {
                    self.ahead.insert(off, new.to_vec());
                }
            }
            off += n as u64;
            chunk = rest;
        }
    }

    /// Vorhandene Bytes: Teildatei und Stücke hinter Lücken.
    fn have(&self) -> u64 {
        self.pos + self.ahead.values().map(|d| d.len() as u64).sum::<u64>()
    }

    /// Fehlende Bereiche (Offset, Länge), höchstens `MAX_REQ_RANGES`; dafür
    /// notfalls mit den kürzesten vorhandenen Stücken dazwischen.
    fn missing(&self) -> Vec<(u32, u32)> {
        let mut at = self.pos;
        let mut gaps = Vec::new();
        let ends = self.ahead.iter().map(|(o, d)| (*o, o + d.len() as u64));
        for (from, to) in ends.chain([(self.info.size, self.info.size)]) {
            if from > at {
                // Größen sind durch MAX_RECEIVE_BYTES begrenzt (passen in u32).
                gaps.push((at as u32, (from - at) as u32));
            }
            at = to;
        }
        let extra = gaps.len().saturating_sub(MAX_REQ_RANGES);
        if extra == 0 {
            return gaps;
        }
        // Vor welchen Lücken das vorhandene Stück am kürzesten ist.
        let mut join: Vec<usize> = (1..gaps.len()).collect();
        join.sort_by_key(|&i| gaps[i].0 - (gaps[i - 1].0 + gaps[i - 1].1));
        join.truncate(extra);
        join.sort_unstable();
        let mut merged: Vec<(u32, u32)> = Vec::with_capacity(MAX_REQ_RANGES);
        for (i, &(o, l)) in gaps.iter().enumerate() {
            match merged.last_mut() {
                Some(m) if join.binary_search(&i).is_ok() => m.1 = o + l - m.0,
                _ => merged.push((o, l)),
            }
        }
        merged
    }

    fn on_fin(&mut self) -> Step {
        let missing = self.missing();
        if !missing.is_empty() {
            let have = self.have();
            // Hat das letzte REQ nichts gebracht, bringt ein weiteres auch nichts.
            if self.req_have.replace(have) == Some(have) {
                let msg = format!("Datei unvollständig ({have} von {} Bytes)", self.info.size);
                return self.stop_abort(TransferState::Failed, Some(msg));
            }
            let req = req_payload(&missing);
            return Step {
                out: vec![Out::Raw(encode_block(
                    BlockType::Req,
                    Some(&self.md5_field()),
                    &req,
                ))],
                ..Step::default()
            };
        }
        self.finish()
    }

    /// Alles da: FINACK, MD5 prüfen, umbenennen, Begleitdatei weg.
    fn finish(&mut self) -> Step {
        let md5 = std::mem::take(&mut self.md5).finish();
        let finack = Out::Raw(encode_block(BlockType::FinAck, Some(&md5), &[]));
        let synced = match self.file.take() {
            Some(f) => f.sync_all().map_err(|e| e.to_string()),
            None => Ok(()),
        };
        let Some(part) = self.part.clone() else {
            return self.stop(TransferState::Failed, "Keine Teildatei");
        };
        let target = PathBuf::from(&self.info.path);
        let target = if target.exists() {
            // Vom ursprünglichen Namen aus, sonst entstünde `x (2) (2).txt`.
            files::unique_path(&self.dir, &self.base_name)
        } else {
            target
        };
        let renamed = synced.and_then(|()| {
            std::fs::rename(&part, &target).map_err(|e| format!("Umbenennen fehlgeschlagen: {e}"))
        });
        if let Err(e) = renamed {
            let mut st = self.stop(
                TransferState::Failed,
                format!("Datei nicht gespeichert: {e}"),
            );
            st.out.push(finack);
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
        self.info.crc_ok = (!self.want_md5.is_empty()).then(|| {
            let got: String = md5.iter().map(|x| format!("{x:02x}")).collect();
            got == self.want_md5
        });
        self.phase = Phase::Done;
        let msg = (self.info.crc_ok == Some(false))
            .then(|| "MD5-Fehler – Datei trotzdem gespeichert".to_string());
        Step {
            out: vec![finack],
            end: Some((TransferState::Done, msg)),
            ..Step::default()
        }
    }

    fn on_block(&mut self, now: u64, b: Block) -> Step {
        let typ = b.typ;
        match (self.phase, typ) {
            (_, t) if t == BlockType::EchoReq as u16 => Step {
                out: vec![Out::Raw(encode_block(BlockType::EchoRep, None, &b.data))],
                ..Step::default()
            },
            (Phase::WaitInfo, t) if t == BlockType::Abort as u16 || t == BlockType::Err as u16 => {
                self.release("Gegenstelle bricht vor dem INFO-Block ab")
            }
            (_, t) if t == BlockType::Abort as u16 || t == BlockType::Err as u16 => {
                self.stop(TransferState::Failed, peer_stop_msg(&b))
            }
            (Phase::WaitInfo, t) if t == BlockType::Info as u16 => self.on_info(&b.data),
            (Phase::Receiving, t) if t == BlockType::Data as u16 => self.on_data(now, &b.data),
            (Phase::Receiving, t) if t == BlockType::Fin as u16 => self.on_fin(),
            // Unerwartete Blöcke (z. B. INFO doppelt): ignorieren.
            _ => Step::default(),
        }
    }
}

impl Machine for DidaditRx {
    fn info(&self) -> &TransferInfo {
        &self.info
    }

    fn deadline(&self) -> Option<u64> {
        (self.phase != Phase::Done).then_some(self.deadline)
    }

    fn binary_rx(&self) -> bool {
        true
    }

    fn blocks_send(&self) -> bool {
        true
    }

    /// Verarbeitet höchstens einen Block je Aufruf, damit jede Meldung
    /// (`emit`) einzeln ankommt; die Engine ruft mit dem Rest erneut auf.
    fn on_bytes(&mut self, now: u64, data: &[u8]) -> (usize, Step) {
        let (n, block) = self.reader.feed_one(data);
        if self.phase == Phase::WaitInfo {
            // Frist läuft ab `#DIDADIT#`, Text davor verlängert sie nicht.
            self.held.extend_from_slice(&data[..n]);
            self.deadline = if self.held.contains(&FEND) {
                self.info_until
            } else if self.held.iter().all(u8::is_ascii_whitespace) {
                self.deadline
            } else {
                let since = *self.text_since.get_or_insert(now);
                self.info_until.min(since + TEXT_WAIT_MS)
            };
            let step = match block {
                Some(b) => self.on_block(now, b),
                None => Step::default(),
            };
            match self.phase {
                Phase::WaitInfo if self.held.len() > MAX_HELD => {
                    return (n, self.release("kein INFO-Block nach #DIDADIT#"));
                }
                Phase::WaitInfo => {}
                _ => {
                    self.held = Vec::new();
                    self.deadline = now + self.timeout;
                }
            }
            return (n, step);
        }
        self.deadline = now + self.timeout;
        let step = match block {
            Some(b) => self.on_block(now, b),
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
        if self.phase == Phase::WaitInfo {
            return self.release("kein INFO-Block nach #DIDADIT#");
        }
        let secs = self.timeout / 1000;
        let mut st = self.stop(TransferState::Failed, format!("Keine Daten seit {secs} s"));
        // Gegenstelle ebenfalls beenden (OpenBCM wartet sonst unbegrenzt).
        st.out.push(Out::Raw(self.abort_block()));
        st
    }

    fn on_abort(&mut self, _now: u64) -> Step {
        if self.phase == Phase::WaitInfo {
            return self.release("abgebrochen vor dem INFO-Block");
        }
        self.stop_abort(TransferState::Aborted, None)
    }

    fn on_close(&mut self, why: &str) -> Step {
        if self.phase == Phase::WaitInfo {
            return self.release(why);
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

/// Sendeblockgröße (Nutzdaten je DATA-Block).
const TX_BLOCK: usize = 2048;
/// START-Blockgröße wird nur unterhalb davon übernommen (wie OpenBCM).
const TX_BLOCK_LIMIT: u32 = 4096;
/// Längster Dateiname im INFO-Block (OpenBCM `FNAMELEN`).
const MAX_TX_NAME: usize = 50;
/// Höchstzahl der REQ-Runden nach FIN.
const MAX_REQ_ROUNDS: u32 = 3;
/// Nach eigenem Abbruch (Warten auf START bzw. FINACK) nachlaufende
/// Antwortblöcke schlucken: höchstens so viele Bytes.
const TX_DRAIN_BYTES: u64 = 1024;
/// Abbruch beim Warten auf `#OK#`: höchstens so viele Bytes schlucken (plus
/// Rest eines angefangenen Blocks) …
const OK_DRAIN_BYTES: u64 = 256;
/// … bis so lange Ruhe ist (ms); danach wieder Text.
const OK_DRAIN_QUIET_MS: u64 = 2000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TxPhase {
    /// INFO gesendet, Warten auf die Zeile `#OK#` (Textmodus).
    WaitOk,
    /// Warten auf den START-Block.
    WaitStart,
    /// DATA-Blöcke gehen hinaus.
    Sending,
    /// FIN gesendet, Warten auf FINACK bzw. REQ.
    WaitFinAck,
    Done,
}

/// DIDADIT-Senden: `#DIDADIT#` + INFO → `#OK#` → START → DATA … FIN →
/// FINACK (bzw. REQ → Bereiche erneut + FIN). Keine Wiederholungen (OpenBCM
/// macht keine), nur Fristen.
pub(in crate::engine) struct DidaditTx {
    info: TransferInfo,
    data: Vec<u8>,
    /// Temp-Ordner mit dem ZIP (beim Ende gelöscht).
    temp: Option<tempfile::TempDir>,
    timeout: u64,
    deadline: u64,
    phase: TxPhase,
    scan: LineScan,
    reader: BlockReader,
    /// MD5-Feld eigener Blöcke: immer über die ganze Datei, auch beim
    /// Fortsetzen (Spec; Paxon verwirft DATA mit anderem MD5-Feld).
    md5: [u8; 16],
    /// Startpunkt laut START.
    offset: u64,
    blocksize: usize,
    /// Noch zu sendende Bereiche (Offset, Länge) in Reihenfolge.
    todo: VecDeque<(u64, u64)>,
    window: Window,
    /// Art der Rohausgaben ohne Sende-Id, in Reihenfolge (`true` = DATA im
    /// Fenster).
    unbound: VecDeque<bool>,
    /// Gebundene Ids außerhalb des Fensters (INFO, FIN, ECHOREP …).
    others: Vec<u64>,
    /// Bestätigte DATA-Bytes seit START.
    acked: u64,
    rounds: u32,
    progress: Progress,
}

/// Änderungszeit als Unix-Sekunden, sonst jetzt.
fn unix_time(meta: &std::fs::Metadata) -> u64 {
    meta.modified()
        .unwrap_or_else(|_| std::time::SystemTime::now())
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

impl DidaditTx {
    /// Beginnt das Senden: `#DIDADIT#` und INFO-Block (Stand `Waiting`).
    pub fn new(prep: TxPrep, now: u64, timeout: u64) -> (DidaditTx, Step) {
        let TxPrep {
            path,
            name,
            data,
            meta,
            temp,
            ..
        } = prep;
        // INFO enthält den Namen ungeschützt: bereinigt (ohne CR/LF), kurz.
        let name = files::fit_name(&files::safe_name(&name), MAX_TX_NAME);
        let md5 = md5_bytes(&data);
        let info_block = Info {
            filename: name.clone(),
            path: String::new(),
            size: data.len() as u64,
            md5: md5.iter().map(|x| format!("{x:02x}")).collect(),
            time: unix_time(&meta),
            blocksize: TX_BLOCK as u32,
        };
        let m = DidaditTx {
            info: TransferInfo {
                protocol: TransferProtocol::Didadit,
                direction: TransferDirection::Tx,
                name,
                path: path.to_string_lossy().into_owned(),
                size: data.len() as u64,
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
            phase: TxPhase::WaitOk,
            scan: LineScan::default(),
            reader: BlockReader::default(),
            md5,
            offset: 0,
            blocksize: TX_BLOCK,
            todo: VecDeque::new(),
            window: Window::new(WINDOW_BYTES),
            unbound: VecDeque::from([false]),
            others: Vec::new(),
            acked: 0,
            rounds: 0,
            progress: Progress::default(),
        };
        let step = Step {
            out: vec![
                Out::Text("#DIDADIT#\n".into()),
                Out::Raw(encode_block(BlockType::Info, None, &info_block.to_data())),
            ],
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

    /// DATA-Blöcke, solange das Fenster Platz hat; nach dem letzten FIN.
    fn pump(&mut self, now: u64, out: &mut Vec<Out>) {
        while self.phase == TxPhase::Sending && self.window.has_room() {
            let Some((off, len)) = self.todo.pop_front() else {
                let fin = encode_block(BlockType::Fin, Some(&self.md5), &[]);
                self.raw(out, fin);
                self.phase = TxPhase::WaitFinAck;
                self.deadline = now + self.timeout;
                return;
            };
            let n = len.min(self.blocksize as u64);
            if len > n {
                self.todo.push_front((off + n, len - n));
            }
            let chunk = &self.data[off as usize..(off + n) as usize];
            // Offsets sind durch MAX_SEND_BYTES begrenzt (passen in u32).
            let block = encode_block(
                BlockType::Data,
                Some(&self.md5),
                &data_payload(off as u32, chunk),
            );
            self.window.queue(n as usize);
            self.unbound.push_back(true);
            out.push(Out::Raw(block));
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

    /// Wie `stop`, mit ABORT-Block (mit MD5) an die Gegenstelle; in den
    /// Wartezuständen werden nachlaufende Antwortblöcke geschluckt. Beim
    /// Warten auf `#OK#` nur kurz (eine schon gesendete `#OK#`-Zeile samt
    /// START-Block, dieser bis zu seinem Ende).
    fn stop_abort(&mut self, state: TransferState, msg: Option<String>) -> Step {
        let drain = match self.phase {
            TxPhase::WaitStart | TxPhase::WaitFinAck => Some(Drain {
                budget: TX_DRAIN_BYTES,
                quiet_ms: DRAIN_QUIET_MS,
                block_end: false,
                until_end: false,
            }),
            TxPhase::WaitOk => Some(Drain {
                budget: OK_DRAIN_BYTES,
                quiet_ms: OK_DRAIN_QUIET_MS,
                block_end: true,
                until_end: false,
            }),
            TxPhase::Sending | TxPhase::Done => None,
        };
        let abort = encode_block(BlockType::Abort, Some(&self.md5), &[]);
        let mut st = self.stop(state, msg);
        self.raw(&mut st.out, abort);
        st.drain = drain;
        st
    }

    fn on_start(&mut self, now: u64, data: &[u8]) -> Step {
        let start = match Start::parse(data) {
            Some(s) if s.offset <= self.info.size => s,
            Some(s) => {
                let msg = format!(
                    "START-Offset {} über der Dateigröße {}",
                    s.offset, self.info.size
                );
                return self.stop_abort(TransferState::Failed, Some(msg));
            }
            None => {
                return self
                    .stop_abort(TransferState::Failed, Some("Ungültiger START-Block".into()))
            }
        };
        self.offset = start.offset;
        self.blocksize = match start.blocksize {
            Some(b) if b > 0 && b < TX_BLOCK_LIMIT => (b as usize).min(TX_BLOCK),
            _ => TX_BLOCK,
        };
        if self.offset < self.info.size {
            self.todo
                .push_back((self.offset, self.info.size - self.offset));
        }
        self.phase = TxPhase::Sending;
        self.info.state = TransferState::Running;
        self.info.done = self.offset;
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

    fn on_req(&mut self, now: u64, data: &[u8]) -> Step {
        let ranges = parse_req(data);
        let size = self.info.size;
        let valid = !ranges.is_empty()
            && ranges
                .iter()
                .all(|&(o, l)| l > 0 && u64::from(o) + u64::from(l) <= size);
        if !valid {
            let err = encode_block(BlockType::Err, Some(&self.md5), b"101 REQ out of range");
            let mut st = self.stop(
                TransferState::Failed,
                Some("Gegenstelle fordert Daten außerhalb der Datei an".into()),
            );
            self.raw(&mut st.out, err);
            return st;
        }
        self.rounds += 1;
        if self.rounds > MAX_REQ_ROUNDS {
            return self.stop_abort(
                TransferState::Failed,
                Some(format!(
                    "Datei nach {MAX_REQ_ROUNDS} Wiederholungen unvollständig"
                )),
            );
        }
        self.todo = ranges
            .iter()
            .map(|&(o, l)| (u64::from(o), u64::from(l)))
            .collect();
        self.phase = TxPhase::Sending;
        let mut out = Vec::new();
        self.pump(now, &mut out);
        Step {
            out,
            ..Step::default()
        }
    }

    fn on_block(&mut self, now: u64, b: Block) -> Step {
        let t = b.typ;
        if t == BlockType::EchoReq as u16 {
            let mut out = Vec::new();
            self.raw(&mut out, encode_block(BlockType::EchoRep, None, &b.data));
            return Step {
                out,
                ..Step::default()
            };
        }
        if t == BlockType::Abort as u16 || t == BlockType::Err as u16 {
            return self.stop(TransferState::Failed, Some(peer_stop_msg(&b)));
        }
        match self.phase {
            TxPhase::WaitStart if t == BlockType::Start as u16 => self.on_start(now, &b.data),
            TxPhase::WaitFinAck if t == BlockType::FinAck as u16 => {
                self.info.done = self.info.size;
                self.stop(TransferState::Done, None)
            }
            TxPhase::WaitFinAck if t == BlockType::Req as u16 => self.on_req(now, &b.data),
            // Unerwartete Blöcke: ignorieren.
            _ => Step::default(),
        }
    }
}

impl Machine for DidaditTx {
    fn info(&self) -> &TransferInfo {
        &self.info
    }

    fn deadline(&self) -> Option<u64> {
        (self.phase != TxPhase::Done).then_some(self.deadline)
    }

    fn binary_rx(&self) -> bool {
        matches!(
            self.phase,
            TxPhase::WaitStart | TxPhase::Sending | TxPhase::WaitFinAck
        )
    }

    fn blocks_send(&self) -> bool {
        true
    }

    /// Warten auf `#OK#`: Zeilen mit eigenem `LineScan`; ab der Zeile
    /// gehört der Rest des Frames dem Automaten (START-Block).
    fn on_text(&mut self, now: u64, data: &[u8]) -> Option<(usize, Step)> {
        if self.phase != TxPhase::WaitOk {
            return None;
        }
        let mut pos = 0;
        while pos < data.len() {
            let (n, line) = self.scan.feed(&data[pos..]);
            pos += n;
            let Some((line, cr)) = line else {
                continue;
            };
            let Some(answer) = parse_answer(&line) else {
                continue;
            };
            // CR LF: LF gehört zur Zeile.
            if cr && data.get(pos) == Some(&b'\n') {
                pos += 1;
            }
            let step = match answer {
                Answer::Ok => {
                    self.phase = TxPhase::WaitStart;
                    self.deadline = now + self.timeout;
                    Step::default()
                }
                Answer::No => self.stop(
                    TransferState::Failed,
                    Some("Gegenstelle lehnt ab (#NO#)".into()),
                ),
                Answer::Abort => self.stop(
                    TransferState::Failed,
                    Some("Gegenstelle bricht ab (#ABORT#)".into()),
                ),
            };
            return Some((pos, step));
        }
        None
    }

    fn on_bytes(&mut self, now: u64, data: &[u8]) -> (usize, Step) {
        let (n, block) = self.reader.feed_one(data);
        let step = match block {
            Some(b) => self.on_block(now, b),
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
            self.info.done = (self.offset + self.acked).min(self.info.size);
            // FIN folgt direkt dem letzten DATA-Block: Die Frist auf FINACK
            // läuft erst ab der letzten Zustellung.
            self.deadline = now + self.timeout;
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

    fn on_tick(&mut self, _now: u64) -> Step {
        let secs = self.timeout / 1000;
        match self.phase {
            TxPhase::WaitOk => self.stop(
                TransferState::Failed,
                Some(format!("Keine Antwort (#OK#) innerhalb von {secs} s")),
            ),
            _ => self.stop_abort(
                TransferState::Failed,
                Some(format!("Keine Antwort seit {secs} s")),
            ),
        }
    }

    fn on_abort(&mut self, _now: u64) -> Step {
        self.stop_abort(TransferState::Aborted, None)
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
        false
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::super::testkit::*;
    use super::super::{Drain, Out, Xfer, MAX_RECEIVE_BYTES};
    use super::*;
    use crate::transfer::didadit::{
        data_payload, encode_block, md5_bytes, req_payload, BlockType, Info,
    };
    use crate::transfer::files::{read_meta, write_meta, PartMeta};

    const HELLO_MD5: &str = "5d41402abc4b2a76b9719d911017c592";
    const T: u64 = 120_000;

    fn unhex(s: &str) -> Vec<u8> {
        (0..s.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap())
            .collect()
    }

    fn md5() -> [u8; 16] {
        md5_bytes(b"hello")
    }

    fn info_block(size: u64, md5: &str, blocksize: u32) -> Vec<u8> {
        let i = Info {
            filename: "hello.txt".into(),
            path: String::new(),
            size,
            md5: md5.into(),
            time: 1_000_000_000,
            blocksize,
        };
        encode_block(BlockType::Info, None, &i.to_data())
    }

    fn hello_info() -> Vec<u8> {
        info_block(5, HELLO_MD5, 4096)
    }

    fn data(off: u32, chunk: &[u8]) -> Vec<u8> {
        encode_block(BlockType::Data, Some(&md5()), &data_payload(off, chunk))
    }

    fn fin() -> Vec<u8> {
        unhex(&format!("c00500{HELLO_MD5}f8e8c0"))
    }

    fn finack() -> Vec<u8> {
        unhex(&format!("c00700{HELLO_MD5}91a8c0"))
    }

    fn start(offset: u64) -> Vec<u8> {
        encode_block(
            BlockType::Start,
            None,
            format!("OFFSET={offset}\rBLOCKSIZE=4096\rVERSION=0.9.1\r").as_bytes(),
        )
    }

    fn rx(dir: &Path) -> DidaditRx {
        DidaditRx::new(dir.to_path_buf(), 0, T, OpenParts::default())
    }

    /// Alle Bytes an den Automaten (bis zum Ende); liefert die Schritte.
    fn feed(m: &mut DidaditRx, now: u64, bytes: &[u8]) -> Vec<Step> {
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
            .filter_map(|o| match o {
                Out::Raw(b) => Some(b.clone()),
                Out::Text(_) => None,
            })
            .collect()
    }

    fn texts(steps: &[Step]) -> Vec<String> {
        steps
            .iter()
            .flat_map(|s| s.out.iter())
            .filter_map(|o| match o {
                Out::Text(t) => Some(t.clone()),
                Out::Raw(_) => None,
            })
            .collect()
    }

    fn end(steps: &[Step]) -> Option<(TransferState, Option<String>)> {
        steps.iter().find_map(|s| s.end.clone())
    }

    fn meta(size: u64, md5: &str) -> PartMeta {
        PartMeta {
            protocol: "didadit".into(),
            size,
            md5: Some(md5.into()),
            ..PartMeta::default()
        }
    }

    #[tokio::test]
    async fn rx_info_in_same_frame_as_marker() {
        let mut t = engine(true);
        let mut frame = b"Starte\n#DIDADIT#\n".to_vec();
        frame.extend(hello_info());
        t.e.rx_stream(t.id, &frame);
        let ev = t.events();
        assert_eq!(text_of(&ev), "Starte\n#DIDADIT#\n");
        let tx = sent(&ev);
        assert_eq!(tx.len(), 2, "{tx:?}");
        assert_eq!(tx[0], "#OK#\n");
        assert_eq!(states(&ev), vec![TransferState::Waiting]);
        let ti = transfers(&ev).pop().unwrap();
        assert_eq!(ti.protocol, TransferProtocol::Didadit);
        assert_eq!(ti.name, "hello.txt");
        assert!(ti.resumable);
        assert!(matches!(
            t.e.sessions[&t.id].xfer,
            Some(Xfer::Proto(ref m)) if m.info().size == 5
        ));
        assert!(t.dir.path().join("hello.txt.part").exists());
    }

    #[test]
    fn rx_replies_ok_and_start() {
        let tmp = tempfile::tempdir().unwrap();
        let mut m = rx(tmp.path());
        assert!(m.binary_rx() && m.blocks_send());
        let st = feed(&mut m, 0, &hello_info());
        assert_eq!(texts(&st), vec!["#OK#\n".to_string()]);
        assert_eq!(raws(&st), vec![start(0)]);
        // Byte-Vergleich mit dem START-Vektor aus der Protokollreferenz.
        assert_eq!(
            start(0),
            unhex("c002004f46465345543d300d424c4f434b53495a453d343039360d56455253494f4e3d302e392e310d74d0c0")
        );
        assert!(st.iter().any(|s| s.emit));
        assert!(end(&st).is_none());
        let i = m.info();
        assert_eq!(i.state, TransferState::Waiting);
        assert!(i.resumable);
        assert_eq!((i.name.as_str(), i.size, i.done), ("hello.txt", 5, 0));
        assert_eq!(i.path, tmp.path().join("hello.txt").to_string_lossy());
        let part = tmp.path().join("hello.txt.part");
        assert!(part.exists());
        assert_eq!(read_meta(&part), Some(meta(5, HELLO_MD5)));
        assert_eq!(m.deadline(), Some(T));
    }

    #[test]
    fn rx_blocksize_is_min_of_info_and_4096() {
        for (bs, want) in [(8192, 4096), (1000, 1000)] {
            let tmp = tempfile::tempdir().unwrap();
            let mut m = rx(tmp.path());
            let st = feed(&mut m, 0, &info_block(5, HELLO_MD5, bs));
            let s = format!("OFFSET=0\rBLOCKSIZE={want}\rVERSION=0.9.1\r");
            assert_eq!(
                raws(&st),
                vec![encode_block(BlockType::Start, None, s.as_bytes())]
            );
        }
    }

    #[test]
    fn rx_full_file_md5_ok() {
        let tmp = tempfile::tempdir().unwrap();
        let mut m = rx(tmp.path());
        feed(&mut m, 0, &hello_info());
        let dv = unhex(&format!("c00400{HELLO_MD5}00000000050068656c6c6f1485c0"));
        let st = feed(&mut m, 10, &dv);
        assert_eq!(m.info().state, TransferState::Running);
        assert!(st.iter().any(|s| s.emit));
        let st = feed(&mut m, 20, &fin());
        assert_eq!(raws(&st), vec![finack()]);
        assert_eq!(end(&st).unwrap().0, TransferState::Done);
        let i = m.info();
        assert_eq!(i.crc_ok, Some(true));
        assert_eq!(i.done, 5);
        assert!(!i.resumable);
        assert_eq!(
            std::fs::read(tmp.path().join("hello.txt")).unwrap(),
            b"hello"
        );
        assert!(!tmp.path().join("hello.txt.part").exists());
        assert!(!tmp.path().join("hello.txt.part.json").exists());
    }

    #[test]
    fn rx_md5_mismatch_keeps_file() {
        let tmp = tempfile::tempdir().unwrap();
        let mut m = rx(tmp.path());
        let wrong = "00000000000000000000000000000000";
        feed(&mut m, 0, &info_block(5, wrong, 4096));
        feed(&mut m, 0, &data(0, b"hello"));
        let st = feed(&mut m, 0, &fin());
        // FINACK trägt die MD5 der empfangenen Datei.
        assert_eq!(raws(&st), vec![finack()]);
        let (state, msg) = end(&st).unwrap();
        assert_eq!(state, TransferState::Done);
        assert_eq!(
            msg.as_deref(),
            Some("MD5-Fehler – Datei trotzdem gespeichert")
        );
        assert_eq!(m.info().crc_ok, Some(false));
        assert_eq!(
            std::fs::read(tmp.path().join("hello.txt")).unwrap(),
            b"hello"
        );
    }

    #[test]
    fn rx_duplicate_data_ignored() {
        let tmp = tempfile::tempdir().unwrap();
        let mut m = rx(tmp.path());
        let mut all = hello_info();
        all.extend(data(0, b"hel"));
        all.extend(data(0, b"hel"));
        all.extend(data(1, b"el"));
        all.extend(data(3, b"lo"));
        all.extend(fin());
        let st = feed(&mut m, 0, &all);
        assert_eq!(end(&st).unwrap().0, TransferState::Done);
        assert_eq!(m.info().crc_ok, Some(true));
        assert_eq!(
            std::fs::read(tmp.path().join("hello.txt")).unwrap(),
            b"hello"
        );
    }

    #[test]
    fn rx_gap_is_requested_and_filled() {
        let tmp = tempfile::tempdir().unwrap();
        let mut m = rx(tmp.path());
        feed(&mut m, 0, &hello_info());
        feed(&mut m, 0, &data(0, b"h"));
        // Block mit „e“ fehlt.
        let st = feed(&mut m, 0, &data(2, b"llo"));
        assert!(end(&st).is_none());
        assert_eq!(m.info().done, 4);
        // Die Teildatei hat keine Löcher.
        let part = tmp.path().join("hello.txt.part");
        assert_eq!(std::fs::read(&part).unwrap(), b"h");
        // REQ nur für die Lücke.
        let st = feed(&mut m, 0, &fin());
        assert_eq!(raws(&st), vec![req(&[(1, 1)])]);
        feed(&mut m, 0, &data(1, b"e"));
        let st = feed(&mut m, 0, &fin());
        assert_eq!(raws(&st), vec![finack()]);
        assert_eq!(end(&st).unwrap().0, TransferState::Done);
        assert_eq!(m.info().crc_ok, Some(true));
        let file = tmp.path().join("hello.txt");
        assert_eq!(std::fs::read(file).unwrap(), b"hello");
    }

    #[test]
    fn rx_gap_end_resumes_at_first_gap() {
        let tmp = tempfile::tempdir().unwrap();
        let mut m = rx(tmp.path());
        feed(&mut m, 0, &hello_info());
        feed(&mut m, 0, &data(0, b"h"));
        feed(&mut m, 0, &data(2, b"llo"));
        m.on_close("weg");
        assert_eq!(m.info().done, 1);
        assert!(m.info().resumable);
        let part = tmp.path().join("hello.txt.part");
        assert_eq!(std::fs::read(&part).unwrap(), b"h");
        assert!(read_meta(&part).is_some());
        drop(m);
        let mut m = rx(tmp.path());
        let st = feed(&mut m, 0, &hello_info());
        assert_eq!(raws(&st), vec![start(1)]);
    }

    #[test]
    fn rx_req_repeats_while_rounds_bring_data() {
        let tmp = tempfile::tempdir().unwrap();
        let mut m = rx(tmp.path());
        feed(&mut m, 0, &hello_info());
        feed(&mut m, 0, &data(1, b"e"));
        feed(&mut m, 0, &data(3, b"l"));
        let st = feed(&mut m, 0, &fin());
        assert_eq!(raws(&st), vec![req(&[(0, 1), (2, 1), (4, 1)])]);
        feed(&mut m, 0, &data(2, b"l"));
        let st = feed(&mut m, 0, &fin());
        assert_eq!(raws(&st), vec![req(&[(0, 1), (4, 1)])]);
        // Eine Runde ohne neue Daten: Ende.
        let st = feed(&mut m, 0, &fin());
        let (state, msg) = end(&st).unwrap();
        assert_eq!(state, TransferState::Failed);
        assert_eq!(msg.as_deref(), Some("Datei unvollständig (3 von 5 Bytes)"));
    }

    /// Stücke in beliebiger Reihenfolge und Überlappung ergeben die Datei.
    #[test]
    fn rx_pieces_in_any_order_and_overlap() {
        let content: Vec<u8> = (0..200u8).collect();
        let want = crate::transfer::didadit::md5_hex(&content);
        let mut seed = 1u32;
        let mut rnd = |n: u32| {
            seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12_345);
            (seed >> 16) % n
        };
        for _ in 0..200 {
            let tmp = tempfile::tempdir().unwrap();
            let mut m = rx(tmp.path());
            feed(&mut m, 0, &info_block(200, &want, 4096));
            let mut have = [false; 200];
            for _ in 0..rnd(20) {
                let from = rnd(200) as usize;
                let to = (from + 1 + rnd(40) as usize).min(200);
                have[from..to].fill(true);
                feed(&mut m, 0, &data(from as u32, &content[from..to]));
                let n = have.iter().filter(|x| **x).count();
                assert_eq!(m.info().done, n as u64);
            }
            for (off, len) in m.missing() {
                let r = off as usize..(off + len) as usize;
                assert!(have[r.clone()].iter().all(|x| !x));
                feed(&mut m, 0, &data(off, &content[r]));
            }
            let st = feed(&mut m, 0, &fin());
            assert_eq!(end(&st).unwrap().0, TransferState::Done);
            assert_eq!(m.info().crc_ok, Some(true));
        }
    }

    #[test]
    fn rx_limits_pieces_behind_gaps_and_ranges_per_req() {
        let size = 3 * MAX_AHEAD as u64;
        let tmp = tempfile::tempdir().unwrap();
        let mut m = rx(tmp.path());
        feed(&mut m, 0, &info_block(size, HELLO_MD5, 4096));
        for off in (1..size as u32).step_by(2) {
            feed(&mut m, 0, &data(off, b"x"));
        }
        assert_eq!(m.ahead.len(), MAX_AHEAD);
        let st = feed(&mut m, 0, &fin());
        assert!(end(&st).is_none());
        // Alle Stücke sind gleich kurz: Die ersten Lücken werden verbunden,
        // die letzte reicht über die nicht mehr gemerkten Stücke bis zum Ende.
        let gaps = MAX_AHEAD as u32 + 1;
        let joined = 2 * (gaps - MAX_REQ_RANGES as u32) + 1;
        let last = 2 * (gaps - 1);
        let mut want = vec![(0, joined)];
        want.extend((joined + 1..last).step_by(2).map(|o| (o, 1)));
        want.push((last, size as u32 - last));
        assert_eq!(want.len(), MAX_REQ_RANGES);
        assert_eq!(raws(&st), vec![req(&want)]);
        // Fortlaufende Daten hinter einer Lücke sind nur ein Stück.
        let tmp = tempfile::tempdir().unwrap();
        let mut m = rx(tmp.path());
        feed(&mut m, 0, &info_block(size, HELLO_MD5, 4096));
        for off in 1..size as u32 {
            feed(&mut m, 0, &data(off, b"x"));
        }
        assert_eq!(m.ahead.len(), 1);
        assert_eq!(m.missing(), vec![(0, 1)]);
    }

    #[test]
    fn missing_joins_gaps_at_the_shortest_pieces() {
        let tmp = tempfile::tempdir().unwrap();
        let mut m = rx(tmp.path());
        feed(&mut m, 0, &info_block(100_000, HELLO_MD5, 4096));
        // 130 Lücken zu 1 Byte vor je 10 Bytes, zwei Stücke sind kürzer.
        let mut off = 0;
        let mut starts = Vec::new();
        for i in 0..130u32 {
            starts.push(off);
            let n = if i == 7 || i == 90 { 3 } else { 10 };
            feed(&mut m, 0, &data(off + 1, &vec![b'x'; n]));
            off += 1 + n as u32;
        }
        let mut want: Vec<_> = starts.iter().map(|&o| (o, 1)).collect();
        want.push((off, 100_000 - off));
        // 131 Lücken: 7/8, 90/91 und (alle gleich lang) 0/1 verbunden.
        want[90].1 = 5;
        want[7].1 = 5;
        want[0].1 = 12;
        for i in [91, 8, 1] {
            want.remove(i);
        }
        assert_eq!(m.missing(), want);
    }

    /// Sender und Empfänger gegeneinander, unterwegs geht ein Block verloren.
    #[test]
    fn lost_block_is_repeated_by_our_sender() {
        assert_eq!(rounds_with_losses(10_000, |n| n == 2), 1);
    }

    /// Mehr Lücken, als in drei REQ zu je `MAX_REQ_RANGES` passen.
    #[test]
    fn many_lost_blocks_need_one_round() {
        let blocks = 2 * (4 * MAX_REQ_RANGES + 1);
        let lost = |n| n <= blocks && n % 2 == 1;
        assert_eq!(rounds_with_losses(blocks * TX_BLOCK, lost), 1);
    }

    /// Überträgt `len` Bytes; `lost` sagt, welche Blöcke des Senders (ab 1,
    /// ohne INFO) verloren gehen. Liefert die Zahl der REQ-Runden.
    fn rounds_with_losses(len: usize, lost: impl Fn(usize) -> bool) -> u32 {
        let content: Vec<u8> = (0..len).map(|i| (i % 251) as u8).collect();
        let (from, to) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let (mut s, st) = tx(from.path(), &content);
        let mut r = rx(to.path());
        let mut next = 2;
        let mut answers = raws(&feed(&mut r, 0, &raws(&[st]).concat()));
        tx_feed(&mut s, 0, b"#OK#\r", &mut next);
        let mut blocks = 0;
        for _ in 0..100 + len / 100 {
            let mut out = raws(&tx_feed(&mut s, 0, &answers.concat(), &mut next));
            // Zustellungen öffnen das Fenster wieder.
            let ids: Vec<u64> = s.window.inflight.iter().map(|(i, _)| *i).collect();
            for id in ids {
                let Some(st) = s.on_delivered(0, id) else {
                    continue;
                };
                bind_all(&mut s, &st, &mut next);
                out.extend(raws(&[st]));
            }
            answers.clear();
            for b in out {
                blocks += 1;
                if !lost(blocks) {
                    answers.extend(raws(&feed(&mut r, 0, &b)));
                }
            }
            if s.phase == TxPhase::Done {
                break;
            }
        }
        assert_eq!(s.info().done, content.len() as u64);
        assert_eq!(r.info().crc_ok, Some(true));
        s.rounds
    }

    #[test]
    fn rx_beyond_size_fails() {
        let tmp = tempfile::tempdir().unwrap();
        let mut m = rx(tmp.path());
        feed(&mut m, 0, &hello_info());
        let st = feed(&mut m, 0, &data(0, b"hello!"));
        assert_eq!(end(&st).unwrap().0, TransferState::Failed);
        assert!(!tmp.path().join("hello.txt").exists());
    }

    #[test]
    fn rx_fin_with_gap_sends_req_once() {
        let tmp = tempfile::tempdir().unwrap();
        let mut m = rx(tmp.path());
        feed(&mut m, 0, &hello_info());
        feed(&mut m, 0, &data(0, b"hel"));
        let st = feed(&mut m, 0, &fin());
        assert!(end(&st).is_none());
        assert_eq!(
            raws(&st),
            vec![encode_block(
                BlockType::Req,
                Some(&md5()),
                &req_payload(&[(3, 2)])
            )]
        );
        let st = feed(&mut m, 0, &fin());
        assert_eq!(end(&st).unwrap().0, TransferState::Failed);
        assert!(m.info().resumable);
        assert!(tmp.path().join("hello.txt.part").exists());
    }

    #[test]
    fn rx_req_then_rest_completes() {
        let tmp = tempfile::tempdir().unwrap();
        let mut m = rx(tmp.path());
        feed(&mut m, 0, &hello_info());
        feed(&mut m, 0, &data(0, b"hel"));
        feed(&mut m, 0, &fin());
        feed(&mut m, 0, &data(3, b"lo"));
        let st = feed(&mut m, 0, &fin());
        assert_eq!(end(&st).unwrap().0, TransferState::Done);
        assert_eq!(
            std::fs::read(tmp.path().join("hello.txt")).unwrap(),
            b"hello"
        );
    }

    #[test]
    fn rx_resume_offset() {
        let tmp = tempfile::tempdir().unwrap();
        let part = tmp.path().join("hello.txt.part");
        std::fs::write(&part, b"hel").unwrap();
        write_meta(&part, &meta(5, HELLO_MD5)).unwrap();
        let mut m = rx(tmp.path());
        let st = feed(&mut m, 0, &hello_info());
        assert_eq!(raws(&st), vec![start(3)]);
        assert_eq!(m.info().done, 3);
        assert_eq!(m.info().name, "hello.txt");
        let mut rest = data(3, b"lo");
        rest.extend(fin());
        let st = feed(&mut m, 0, &rest);
        assert_eq!(raws(&st), vec![finack()]);
        assert_eq!(end(&st).unwrap().0, TransferState::Done);
        assert_eq!(m.info().crc_ok, Some(true));
        assert_eq!(
            std::fs::read(tmp.path().join("hello.txt")).unwrap(),
            b"hello"
        );
        assert!(!part.exists());
        assert!(!tmp.path().join("hello.txt.part.json").exists());
    }

    #[test]
    fn rx_open_part_is_not_resumed_by_second_receive() {
        // Zwei Sitzungen empfangen gleichzeitig dieselbe Datei: Die zweite
        // hängt nie an die Teildatei der ersten an.
        let tmp = tempfile::tempdir().unwrap();
        let open = OpenParts::default();
        let new = |o: &OpenParts| DidaditRx::new(tmp.path().to_path_buf(), 0, T, o.clone());
        let mut a = new(&open);
        let st = feed(&mut a, 0, &hello_info());
        assert_eq!(raws(&st), vec![start(0)]);
        feed(&mut a, 0, &data(0, b"hel"));
        let mut b = new(&open);
        let st = feed(&mut b, 0, &hello_info());
        assert_eq!(raws(&st), vec![start(0)], "B darf nicht fortsetzen");
        assert_eq!(b.info().name, "hello (2).txt");
        // Auch eine fortgesetzte Teildatei ist belegt.
        let st = a.on_close("Verbindung getrennt");
        assert_eq!(st.end.unwrap().0, TransferState::Failed);
        drop(a);
        let mut c = new(&open);
        let st = feed(&mut c, 0, &hello_info());
        assert_eq!(raws(&st), vec![start(3)]);
        let mut d = new(&open);
        let st = feed(&mut d, 0, &hello_info());
        assert_eq!(raws(&st), vec![start(0)]);
        assert_eq!(d.info().name, "hello (3).txt");
        // B schreibt in seine eigene Teildatei.
        let mut rest = data(0, b"hello");
        rest.extend(fin());
        let st = feed(&mut b, 0, &rest);
        assert_eq!(end(&st).unwrap().0, TransferState::Done);
        assert_eq!(
            std::fs::read(tmp.path().join("hello (2).txt")).unwrap(),
            b"hello"
        );
        assert_eq!(
            std::fs::read(tmp.path().join("hello.txt.part")).unwrap(),
            b"hel"
        );
    }

    #[test]
    fn rx_resume_rejected_on_size_or_md5_mismatch() {
        for bad in [
            meta(6, HELLO_MD5),
            meta(5, "ffffffffffffffffffffffffffffffff"),
        ] {
            let tmp = tempfile::tempdir().unwrap();
            let part = tmp.path().join("hello.txt.part");
            std::fs::write(&part, b"hel").unwrap();
            write_meta(&part, &bad).unwrap();
            let mut m = rx(tmp.path());
            let st = feed(&mut m, 0, &hello_info());
            assert_eq!(raws(&st), vec![start(0)]);
            assert_eq!(m.info().name, "hello (2).txt");
            let mut rest = data(0, b"hello");
            rest.extend(fin());
            let st = feed(&mut m, 0, &rest);
            assert_eq!(end(&st).unwrap().0, TransferState::Done);
            assert_eq!(
                std::fs::read(tmp.path().join("hello (2).txt")).unwrap(),
                b"hello"
            );
            // Fremde Teildatei unberührt.
            assert_eq!(std::fs::read(&part).unwrap(), b"hel");
            assert_eq!(read_meta(&part), Some(bad));
        }
    }

    #[test]
    fn rx_offset_equals_size_waits_for_fin() {
        let tmp = tempfile::tempdir().unwrap();
        let part = tmp.path().join("hello.txt.part");
        std::fs::write(&part, b"hello").unwrap();
        write_meta(&part, &meta(5, HELLO_MD5)).unwrap();
        let mut m = rx(tmp.path());
        let st = feed(&mut m, 0, &hello_info());
        assert_eq!(raws(&st), vec![start(5)]);
        assert!(end(&st).is_none());
        let st = feed(&mut m, 0, &fin());
        assert_eq!(raws(&st), vec![finack()]);
        assert_eq!(end(&st).unwrap().0, TransferState::Done);
        assert_eq!(m.info().crc_ok, Some(true));
        assert_eq!(
            std::fs::read(tmp.path().join("hello.txt")).unwrap(),
            b"hello"
        );
    }

    #[test]
    fn rx_too_big_aborts_with_text() {
        for size in [MAX_RECEIVE_BYTES + 1, 0] {
            let tmp = tempfile::tempdir().unwrap();
            let mut m = rx(tmp.path());
            let st = feed(&mut m, 0, &info_block(size, HELLO_MD5, 4096));
            assert_eq!(texts(&st), vec!["#ABORT#\n".to_string()]);
            assert!(raws(&st).is_empty());
            let (state, msg) = end(&st).unwrap();
            assert_eq!(state, TransferState::Failed);
            assert!(msg.unwrap().contains(&size.to_string()));
            assert!(!m.info().resumable);
            assert_eq!(std::fs::read_dir(tmp.path()).unwrap().count(), 0);
        }
    }

    #[test]
    fn rx_abort_by_user_keeps_part_and_drains() {
        let tmp = tempfile::tempdir().unwrap();
        let mut m = rx(tmp.path());
        feed(&mut m, 0, &hello_info());
        feed(&mut m, 0, &data(0, b"he"));
        let st = m.on_abort(0);
        assert_eq!(
            raws(std::slice::from_ref(&st)),
            vec![unhex(&format!("c00b00{HELLO_MD5}c639c0"))]
        );
        assert_eq!(st.end.as_ref().unwrap().0, TransferState::Aborted);
        let Some(Drain {
            budget,
            quiet_ms,
            until_end,
            ..
        }) = st.drain
        else {
            panic!("drain erwartet");
        };
        assert_eq!((budget, quiet_ms, until_end), (3 * 2 + 65536, 6_000, true));
        assert!(m.info().resumable);
        let part = tmp.path().join("hello.txt.part");
        assert_eq!(std::fs::read(&part).unwrap(), b"he");
        assert!(read_meta(&part).is_some());
    }

    #[test]
    fn rx_timeout_keeps_part() {
        let tmp = tempfile::tempdir().unwrap();
        let mut m = rx(tmp.path());
        feed(&mut m, 0, &hello_info());
        feed(&mut m, 1000, &data(0, b"he"));
        assert_eq!(m.deadline(), Some(1000 + T));
        let st = m.on_tick(1000 + T);
        let (state, msg) = st.end.clone().unwrap();
        assert_eq!(state, TransferState::Failed);
        assert_eq!(msg.as_deref(), Some("Keine Daten seit 120 s"));
        assert!(m.info().resumable);
        assert!(tmp.path().join("hello.txt.part").exists());
    }

    #[test]
    fn rx_echoreq_answered() {
        let tmp = tempfile::tempdir().unwrap();
        let mut m = rx(tmp.path());
        feed(&mut m, 0, &hello_info());
        let st = feed(&mut m, 0, &unhex("c009000009c0"));
        assert_eq!(raws(&st), vec![encode_block(BlockType::EchoRep, None, &[])]);
        assert!(end(&st).is_none());
    }

    #[test]
    fn rx_peer_abort_or_err_keeps_part() {
        for (blk, want) in [
            (
                unhex(&format!("c00b00{HELLO_MD5}c639c0")),
                "Gegenstelle bricht ab",
            ),
            (
                encode_block(BlockType::Abort, None, &[]),
                "Gegenstelle bricht ab",
            ),
            (
                encode_block(BlockType::Err, Some(&md5()), b"100 x"),
                "Gegenstelle bricht ab: 100 x",
            ),
            // Latin-1, Leerraum/Steuerzeichen am Rand weg.
            (
                encode_block(BlockType::Err, Some(&md5()), b" 300 Datei f\xfcr x\r\n\0"),
                "Gegenstelle bricht ab: 300 Datei für x",
            ),
            // Leerer Text: ohne Doppelpunkt.
            (
                encode_block(BlockType::Err, Some(&md5()), b" \r\n"),
                "Gegenstelle bricht ab",
            ),
        ] {
            let tmp = tempfile::tempdir().unwrap();
            let mut m = rx(tmp.path());
            feed(&mut m, 0, &hello_info());
            feed(&mut m, 0, &data(0, b"he"));
            let st = feed(&mut m, 0, &blk);
            let (state, msg) = end(&st).unwrap();
            assert_eq!(state, TransferState::Failed);
            assert_eq!(msg.as_deref(), Some(want));
            assert!(raws(&st).is_empty());
            assert!(tmp.path().join("hello.txt.part").exists());
        }
    }

    #[test]
    fn rx_close_keeps_part_and_ids_are_claimed() {
        let tmp = tempfile::tempdir().unwrap();
        let mut m = rx(tmp.path());
        feed(&mut m, 0, &hello_info());
        m.bound(7);
        m.bound(8);
        assert!(m.on_delivered(0, 9).is_none());
        assert!(m.on_delivered(0, 7).is_some());
        assert_eq!(m.pending_ids(), vec![8]);
        let st = m.on_close("Verbindung getrennt");
        assert_eq!(st.end.unwrap().0, TransferState::Failed);
        assert!(m.info().resumable);
        assert!(tmp.path().join("hello.txt.part").exists());
    }

    #[test]
    fn rx_without_info_times_out_quietly() {
        let tmp = tempfile::tempdir().unwrap();
        let mut m = rx(tmp.path());
        assert_eq!(m.deadline(), Some(60_000));
        let st = feed(&mut m, 500, b"Weiter im Text\r");
        assert!(end(&st).is_none());
        // Text ohne Block verkürzt die Frist.
        assert_eq!(m.deadline(), Some(10_500));
        let st = m.on_tick(10_500);
        assert!(st.end.is_some());
        assert!(raws(std::slice::from_ref(&st)).is_empty());
        assert!(texts(std::slice::from_ref(&st)).is_empty());
        assert_eq!(st.release.as_deref(), Some(&b"Weiter im Text\r"[..]));
        assert!(st.drain.is_none());
        assert_eq!(std::fs::read_dir(tmp.path()).unwrap().count(), 0);
    }

    #[test]
    fn rx_info_wait_uses_shorter_test_timeout() {
        let tmp = tempfile::tempdir().unwrap();
        let m = DidaditRx::new(tmp.path().to_path_buf(), 100, 1500, OpenParts::default());
        assert_eq!(m.deadline(), Some(1600));
    }

    #[test]
    fn rx_too_much_text_before_info_is_released() {
        let tmp = tempfile::tempdir().unwrap();
        let mut m = rx(tmp.path());
        let text = vec![b'x'; 20_000];
        let st = feed(&mut m, 0, &text);
        let last = st.last().unwrap();
        assert!(last.end.is_some());
        let rel = last.release.clone().unwrap();
        assert!(
            rel.len() > 16 * 1024 && text.starts_with(&rel),
            "{}",
            rel.len()
        );
        assert!(raws(&st).is_empty());
    }

    #[test]
    fn rx_abort_or_close_before_info_is_quiet() {
        let tmp = tempfile::tempdir().unwrap();
        let mut m = rx(tmp.path());
        feed(&mut m, 0, b"abc");
        let st = m.on_abort(0);
        assert_eq!(st.release.as_deref(), Some(&b"abc"[..]));
        assert!(st.out.is_empty() && st.drain.is_none());
        let mut m = rx(tmp.path());
        let st = m.on_close("weg");
        assert_eq!(st.release.as_deref(), Some(&b""[..]));
    }

    #[tokio::test(start_paused = true)]
    async fn rx_stray_marker_releases_text_after_10s() {
        let mut t = engine(true);
        t.e.rx_stream(t.id, b"Zitat:\r#DIDADIT#\rWeiter im Text\r");
        let ev = t.events();
        assert_eq!(text_of(&ev), "Zitat:\n#DIDADIT#\n");
        t.e.rx_stream(t.id, b"Noch mehr\r");
        assert_eq!(text_of(&t.events()), "");
        tokio::time::advance(std::time::Duration::from_millis(10_001)).await;
        t.e.tick();
        assert!(t.e.sessions[&t.id].xfer.is_none());
        let ev = t.events();
        assert_eq!(text_of(&ev), "Weiter im Text\nNoch mehr\n");
        assert!(transfers(&ev).is_empty(), "kein Transfer-Ereignis");
        assert!(sent(&ev).is_empty(), "kein ABORT");
        assert!(ev
            .iter()
            .any(|e| matches!(e, crate::engine::Event::Monitor(m) if m.text.contains("DIDADIT"))));
        // Danach normal: Senden frei, Text bleibt Text.
        assert!(t.e.send_user(t.id, "x\n").is_ok());
        t.e.rx_stream(t.id, b"Ende\r");
        assert_eq!(text_of(&t.events()), "Ende\n");
    }

    #[test]
    fn rx_waits_a_minute_for_info_but_text_only_10s() {
        let tmp = tempfile::tempdir().unwrap();
        // Nichts oder nur Leerraum: langsame Strecke, lange warten.
        let mut m = rx(tmp.path());
        assert_eq!(m.deadline(), Some(60_000));
        feed(&mut m, 5_000, b"\r\n");
        assert_eq!(m.deadline(), Some(60_000));
        // Text: kurz ab dem ersten Text, mehr Text verlängert nicht.
        feed(&mut m, 20_000, b"Weiter im Text\r");
        feed(&mut m, 25_000, b"noch mehr\r");
        assert_eq!(m.deadline(), Some(30_000));
        // Begonnener Block: wieder die lange Frist, INFO zählt spät noch.
        let info = hello_info();
        feed(&mut m, 28_000, &info[..9]);
        assert_eq!(m.deadline(), Some(60_000));
        let st = feed(&mut m, 55_000, &info[9..]);
        assert_eq!(raws(&st), vec![start(0)]);
        // Später Text verlängert über die lange Frist nicht hinaus.
        let mut m = rx(tmp.path());
        feed(&mut m, 58_000, b"Text\r");
        assert_eq!(m.deadline(), Some(60_000));
    }

    #[test]
    fn rx_overlapping_data_uses_new_tail() {
        let tmp = tempfile::tempdir().unwrap();
        let mut m = rx(tmp.path());
        let mut all = hello_info();
        all.extend(data(0, b"hel"));
        all.extend(data(1, b"ello"));
        all.extend(fin());
        let st = feed(&mut m, 0, &all);
        assert_eq!(raws(&st).last(), Some(&finack()));
        assert_eq!(end(&st).unwrap().0, TransferState::Done);
        assert_eq!(
            std::fs::read(tmp.path().join("hello.txt")).unwrap(),
            b"hello"
        );
    }

    #[test]
    fn rx_fallback_name_derives_from_original() {
        let tmp = tempfile::tempdir().unwrap();
        std::fs::write(tmp.path().join("hello.txt"), b"alt").unwrap();
        let mut m = rx(tmp.path());
        feed(&mut m, 0, &hello_info());
        assert_eq!(m.info().name, "hello (2).txt");
        feed(&mut m, 0, &data(0, b"hello"));
        // Ziel wird während des Empfangs belegt.
        std::fs::write(tmp.path().join("hello (2).txt"), b"fremd").unwrap();
        let st = feed(&mut m, 0, &fin());
        assert_eq!(end(&st).unwrap().0, TransferState::Done);
        assert_eq!(m.info().name, "hello (3).txt");
        assert_eq!(
            std::fs::read(tmp.path().join("hello (3).txt")).unwrap(),
            b"hello"
        );
    }

    #[test]
    fn rx_garbage_before_info_is_ignored() {
        let tmp = tempfile::tempdir().unwrap();
        let mut m = rx(tmp.path());
        let mut all = b"\r\nnoch Text\r".to_vec();
        all.extend(hello_info());
        let st = feed(&mut m, 0, &all);
        assert_eq!(raws(&st), vec![start(0)]);
    }

    // --- Senden ---

    use super::super::{TransferProtocol, TxCompression, TxPrep};
    use crate::transfer::didadit::{md5_hex, parse_data, BlockReader};

    /// Änderungszeit der Testdateien (Unix-Sekunden).
    const MTIME: u64 = 1_000_000_000;

    fn tx_prep(dir: &Path, name: &str, data: &[u8]) -> TxPrep {
        let path = dir.join(files::safe_name(name));
        std::fs::write(&path, data).unwrap();
        let f = std::fs::File::options().write(true).open(&path).unwrap();
        f.set_modified(std::time::UNIX_EPOCH + std::time::Duration::from_secs(MTIME))
            .unwrap();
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

    /// Sender wie in der Engine: INFO gebunden (Id 1).
    fn tx(dir: &Path, data: &[u8]) -> (DidaditTx, Step) {
        let (mut m, st) = DidaditTx::new(tx_prep(dir, "hello.txt", data), 0, T);
        m.bound(1);
        (m, st)
    }

    /// Wie die Engine: im Textmodus `on_text`, danach Bytes; Ausgaben
    /// bekommen fortlaufende Sende-Ids ab `next`.
    fn tx_feed(m: &mut DidaditTx, now: u64, data: &[u8], next: &mut u64) -> Vec<Step> {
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

    fn bind_all(m: &mut DidaditTx, st: &Step, next: &mut u64) {
        for o in &st.out {
            if matches!(o, Out::Raw(_)) {
                m.bound(*next);
                *next += 1;
            }
        }
    }

    fn start_bs(offset: u64, bs: u32) -> Vec<u8> {
        encode_block(
            BlockType::Start,
            None,
            format!("OFFSET={offset}\rBLOCKSIZE={bs}\rVERSION=0.9.1\r").as_bytes(),
        )
    }

    fn ok_start(offset: u64) -> Vec<u8> {
        let mut v = b"\n#OK#\n".to_vec();
        v.extend(start_bs(offset, 2048));
        v
    }

    /// DATA-Blöcke aus Rohausgaben: (Offset, Länge).
    fn data_blocks(raw: &[Vec<u8>]) -> Vec<(u32, usize)> {
        raw.iter()
            .filter_map(|b| {
                let blk = BlockReader::default().feed_one(b).1?;
                (blk.typ == BlockType::Data as u16).then(|| {
                    let (off, c) = parse_data(&blk.data).unwrap();
                    (off, c.len())
                })
            })
            .collect()
    }

    fn fin_of(data: &[u8]) -> Vec<u8> {
        encode_block(BlockType::Fin, Some(&md5_bytes(data)), &[])
    }

    fn abort_hello() -> Vec<u8> {
        unhex(&format!("c00b00{HELLO_MD5}c639c0"))
    }

    #[test]
    fn tx_start_step() {
        let tmp = tempfile::tempdir().unwrap();
        let (m, st) = DidaditTx::new(tx_prep(tmp.path(), "hello.txt", b"hello"), 0, T);
        assert_eq!(st.out.len(), 2);
        assert!(matches!(&st.out[0], Out::Text(t) if t == "#DIDADIT#\n"));
        let want = Info {
            filename: "hello.txt".into(),
            path: String::new(),
            size: 5,
            md5: HELLO_MD5.into(),
            time: MTIME,
            blocksize: 2048,
        };
        let Out::Raw(info) = &st.out[1] else {
            panic!("INFO erwartet");
        };
        assert_eq!(info, &encode_block(BlockType::Info, None, &want.to_data()));
        // Byte-Vergleich mit dem INFO-Text laut Protokollreferenz (Blockgröße 2048).
        let blk = BlockReader::default().feed_one(info).1.unwrap();
        assert_eq!(
            blk.data,
            format!(
                "FILENAME=hello.txt\rPATH=\rSIZE=5\rMD5={HELLO_MD5}\rTIME=1000000000\rBLOCKSIZE=2048\rVERSION=0.9.1\r"
            )
            .as_bytes()
        );
        assert!(st.emit && st.end.is_none());
        let i = m.info();
        assert_eq!(i.protocol, TransferProtocol::Didadit);
        assert_eq!(i.direction, TransferDirection::Tx);
        assert_eq!(i.state, TransferState::Waiting);
        assert_eq!((i.name.as_str(), i.size, i.done), ("hello.txt", 5, 0));
        assert_eq!(i.path, tmp.path().join("hello.txt").to_string_lossy());
        assert!(!i.resumable);
        assert!(!m.binary_rx() && m.blocks_send());
        assert_eq!(m.deadline(), Some(T));

        // Langer Name: höchstens 50 Zeichen, Endung bleibt.
        let long = format!("{}.txt", "a".repeat(56));
        let (m, st) = DidaditTx::new(tx_prep(tmp.path(), &long, b"x"), 0, T);
        let name = &m.info().name;
        assert!(name.len() <= 50 && name.ends_with(".txt"), "{name}");
        let Out::Raw(info) = &st.out[1] else {
            panic!("INFO erwartet");
        };
        let blk = BlockReader::default().feed_one(info).1.unwrap();
        assert_eq!(Info::parse(&blk.data).unwrap().filename, *name);
    }

    #[test]
    fn tx_waits_for_ok_line_across_frames() {
        let tmp = tempfile::tempdir().unwrap();
        let (mut m, _) = tx(tmp.path(), b"hello");
        let mut next = 2;
        assert!(m.on_text(0, b"Hallo\r#O").is_none());
        assert!(!m.binary_rx());
        let mut frame = b"K#\n".to_vec();
        frame.extend(start_bs(0, 2048));
        let (n, st) = m.on_text(10, &frame).unwrap();
        assert_eq!(n, 3);
        assert!(st.end.is_none() && st.out.is_empty());
        assert!(m.binary_rx());
        let st = tx_feed(&mut m, 10, &frame[n..], &mut next);
        let raw = raws(&st);
        assert_eq!(
            raw[0],
            unhex(&format!("c00400{HELLO_MD5}00000000050068656c6c6f1485c0"))
        );
        assert_eq!(raw[1], fin());
        assert_eq!(m.info().state, TransferState::Running);
        assert!(st.iter().any(|s| s.emit));
    }

    #[test]
    fn tx_no_and_abort_fail() {
        for (line, word) in [(&b"#NO#\r"[..], "#NO#"), (b"\n#ABORT#\n", "#ABORT#")] {
            let tmp = tempfile::tempdir().unwrap();
            let (mut m, _) = tx(tmp.path(), b"hello");
            let (n, st) = m.on_text(0, line).unwrap();
            assert_eq!(n, line.len());
            let (state, msg) = st.end.unwrap();
            assert_eq!(state, TransferState::Failed);
            assert!(msg.unwrap().contains(word));
            assert!(st.out.is_empty());
        }
    }

    #[test]
    fn tx_start_offset_resumes() {
        let tmp = tempfile::tempdir().unwrap();
        let (mut m, _) = tx(tmp.path(), b"hello");
        let mut next = 2;
        let st = tx_feed(&mut m, 0, &ok_start(3), &mut next);
        // MD5-Feld: ganze Datei, nicht nur der Rest ab Offset.
        assert_eq!(raws(&st), vec![data(3, b"lo"), fin()]);
        assert_eq!(m.info().done, 3);
        assert_eq!(m.info().state, TransferState::Running);
        // START mit OFFSET = Größe: sofort FIN.
        let (mut m, _) = tx(tmp.path(), b"hello");
        let st = tx_feed(&mut m, 0, &ok_start(5), &mut next);
        assert_eq!(raws(&st), vec![fin()]);
        assert_eq!(m.info().done, 5);
    }

    #[test]
    fn tx_start_offset_beyond_size_aborts() {
        let tmp = tempfile::tempdir().unwrap();
        let (mut m, _) = tx(tmp.path(), b"hello");
        let mut next = 2;
        let st = tx_feed(&mut m, 0, &ok_start(6), &mut next);
        assert_eq!(raws(&st), vec![abort_hello()]);
        assert_eq!(end(&st).unwrap().0, TransferState::Failed);
    }

    #[test]
    fn tx_blocksize_from_start() {
        let data = vec![7u8; 5000];
        for (bs, want) in [(1000, 1000), (8000, 2048), (4096, 2048), (0, 2048)] {
            let tmp = tempfile::tempdir().unwrap();
            let (mut m, _) = tx(tmp.path(), &data);
            let mut next = 2;
            let mut frame = b"#OK#\r".to_vec();
            frame.extend(start_bs(0, bs));
            let st = tx_feed(&mut m, 0, &frame, &mut next);
            let blocks = data_blocks(&raws(&st));
            assert!(!blocks.is_empty());
            assert_eq!(blocks[0], (0, want), "BLOCKSIZE={bs}");
            assert!(blocks.iter().all(|(_, l)| *l <= want));
        }
    }

    #[test]
    fn tx_window_limits_inflight() {
        let tmp = tempfile::tempdir().unwrap();
        let data = vec![1u8; 10_000];
        let (mut m, _) = tx(tmp.path(), &data);
        let mut next = 2;
        let st = tx_feed(&mut m, 0, &ok_start(0), &mut next);
        // 2 × 2048 = 4096 unbestätigt: Fenster voll.
        assert_eq!(data_blocks(&raws(&st)), vec![(0, 2048), (2048, 2048)]);
        // Fremde Id: nicht beansprucht.
        assert!(m.on_delivered(0, 99).is_none());
        // INFO-Zustellung: beansprucht, aber kein neuer Block.
        let st = m.on_delivered(0, 1).unwrap();
        assert!(st.out.is_empty());
        let st = m.on_delivered(600, 2).unwrap();
        assert_eq!(
            data_blocks(&raws(std::slice::from_ref(&st))),
            vec![(4096, 2048)]
        );
        assert_eq!(m.info().done, 2048);
    }

    #[test]
    fn tx_data_blocks_ascending_exact() {
        let tmp = tempfile::tempdir().unwrap();
        let mut data: Vec<u8> = (0..5000u32).map(|i| (i * 31 % 251) as u8).collect();
        data[10] = 0xC0;
        data[11] = 0xDB;
        let (mut m, _) = tx(tmp.path(), &data);
        let mut next = 2;
        let mut raw = raws(&tx_feed(&mut m, 0, &ok_start(0), &mut next));
        let st = m.on_delivered(0, 2).unwrap();
        bind_all(&mut m, &st, &mut next);
        raw.extend(raws(std::slice::from_ref(&st)));
        let md5 = md5_bytes(&data);
        let mut want: Vec<Vec<u8>> = [0usize, 2048, 4096]
            .iter()
            .map(|&o| {
                let c = &data[o..(o + 2048).min(data.len())];
                encode_block(BlockType::Data, Some(&md5), &data_payload(o as u32, c))
            })
            .collect();
        want.push(fin_of(&data));
        assert_eq!(raw, want);
    }

    #[test]
    fn tx_fin_then_finack_done() {
        let tmp = tempfile::tempdir().unwrap();
        let (mut m, _) = tx(tmp.path(), b"hello");
        let mut next = 2;
        let st = tx_feed(&mut m, 0, &ok_start(0), &mut next);
        assert!(end(&st).is_none());
        let st = tx_feed(&mut m, 0, &finack(), &mut next);
        let (state, _) = end(&st).unwrap();
        assert_eq!(state, TransferState::Done);
        assert_eq!(m.info().done, 5);
        assert!(raws(&st).is_empty());
        // Noch unbestätigte Ids gehen an die Engine.
        let mut ids = m.pending_ids();
        ids.sort();
        assert_eq!(ids, vec![1, 2, 3]);
    }

    #[test]
    fn tx_echoreq_answered() {
        let tmp = tempfile::tempdir().unwrap();
        let (mut m, _) = tx(tmp.path(), b"hello");
        let mut next = 2;
        tx_feed(&mut m, 0, b"#OK#\r", &mut next);
        let st = tx_feed(&mut m, 0, &unhex("c009000009c0"), &mut next);
        assert_eq!(raws(&st), vec![encode_block(BlockType::EchoRep, None, &[])]);
        assert!(end(&st).is_none());
    }

    fn req(ranges: &[(u32, u32)]) -> Vec<u8> {
        encode_block(BlockType::Req, Some(&md5()), &req_payload(ranges))
    }

    #[test]
    fn tx_req_resends_range_then_fin() {
        let tmp = tempfile::tempdir().unwrap();
        let (mut m, _) = tx(tmp.path(), b"hello");
        let mut next = 2;
        tx_feed(&mut m, 0, &ok_start(0), &mut next);
        // Vektor aus der Protokollreferenz: REQ offset=0, len=5.
        let r = unhex(&format!("c00600{HELLO_MD5}00000000050000002674c0"));
        assert_eq!(r, req(&[(0, 5)]));
        for _ in 0..3 {
            let st = tx_feed(&mut m, 0, &r, &mut next);
            assert!(end(&st).is_none());
            assert_eq!(
                raws(&st),
                vec![
                    unhex(&format!("c00400{HELLO_MD5}00000000050068656c6c6f1485c0")),
                    fin(),
                ]
            );
        }
        // Teilbereiche: nur diese werden gesendet.
        let tmp2 = tempfile::tempdir().unwrap();
        let (mut m2, _) = tx(tmp2.path(), b"hello");
        tx_feed(&mut m2, 0, &ok_start(0), &mut next);
        let st = tx_feed(&mut m2, 0, &req(&[(1, 2), (4, 1)]), &mut next);
        assert_eq!(raws(&st), vec![data(1, b"el"), data(4, b"o"), fin()]);
        // Vierte Runde: Abbruch.
        let st = tx_feed(&mut m, 0, &r, &mut next);
        assert_eq!(end(&st).unwrap().0, TransferState::Failed);
        assert_eq!(raws(&st), vec![abort_hello()]);
    }

    #[test]
    fn tx_req_out_of_range_sends_err_101() {
        for bad in [vec![(3u32, 10u32)], vec![(0, 0)], vec![(5, 1)], vec![]] {
            let tmp = tempfile::tempdir().unwrap();
            let (mut m, _) = tx(tmp.path(), b"hello");
            let mut next = 2;
            tx_feed(&mut m, 0, &ok_start(0), &mut next);
            let st = tx_feed(&mut m, 0, &req(&bad), &mut next);
            assert_eq!(
                raws(&st),
                vec![encode_block(
                    BlockType::Err,
                    Some(&md5()),
                    b"101 REQ out of range"
                )],
                "{bad:?}"
            );
            assert_eq!(end(&st).unwrap().0, TransferState::Failed);
        }
    }

    #[test]
    fn tx_peer_abort_or_err_fails() {
        let long = format!("102 {}", "y".repeat(200));
        for (blk, want) in [
            (abort_hello(), "Gegenstelle bricht ab".to_string()),
            (
                encode_block(BlockType::Abort, None, &[]),
                "Gegenstelle bricht ab".to_string(),
            ),
            (
                encode_block(BlockType::Err, Some(&md5()), b"300 x"),
                "Gegenstelle bricht ab: 300 x".to_string(),
            ),
            // Höchstens 80 Zeichen, Steuerzeichen innen werden Leerzeichen.
            (
                encode_block(BlockType::Err, Some(&md5()), long.as_bytes()),
                format!("Gegenstelle bricht ab: {}", &long[..80]),
            ),
            (
                encode_block(BlockType::Err, Some(&md5()), b"101 REQ\rout"),
                "Gegenstelle bricht ab: 101 REQ out".to_string(),
            ),
        ] {
            let tmp = tempfile::tempdir().unwrap();
            let (mut m, _) = tx(tmp.path(), b"hello");
            let mut next = 2;
            tx_feed(&mut m, 0, b"#OK#\r", &mut next);
            let st = tx_feed(&mut m, 0, &blk, &mut next);
            let (state, msg) = end(&st).unwrap();
            assert_eq!(state, TransferState::Failed);
            assert_eq!(msg.as_deref(), Some(want.as_str()));
            assert!(raws(&st).is_empty());
        }
    }

    #[test]
    fn tx_abort_sends_abort_block_with_md5() {
        let tmp = tempfile::tempdir().unwrap();
        // Vor `#OK#`: ABORT, kurzes Schlucken (eine schon gesendete
        // `#OK#`-Zeile samt START-Block bis zu dessen Ende).
        let (mut m, _) = tx(tmp.path(), b"hello");
        let st = m.on_abort(0);
        assert_eq!(raws(std::slice::from_ref(&st)), vec![abort_hello()]);
        assert_eq!(st.end.as_ref().unwrap().0, TransferState::Aborted);
        let d = st.drain.as_ref().unwrap();
        assert_eq!((d.budget, d.quiet_ms, d.block_end), (256, 2000, true));
        // Während des Sendens.
        let data = vec![3u8; 10_000];
        let (mut m, _) = tx(tmp.path(), &data);
        let mut next = 2;
        tx_feed(&mut m, 0, &ok_start(0), &mut next);
        let st = m.on_abort(0);
        assert_eq!(
            raws(std::slice::from_ref(&st)),
            vec![encode_block(BlockType::Abort, Some(&md5_bytes(&data)), &[])]
        );
        assert_eq!(st.end.as_ref().unwrap().0, TransferState::Aborted);
        assert_eq!(m.deadline(), None);
    }

    #[test]
    fn tx_timeout_without_ok() {
        let tmp = tempfile::tempdir().unwrap();
        let (mut m, _) = tx(tmp.path(), b"hello");
        let st = m.on_tick(T);
        let (state, msg) = st.end.clone().unwrap();
        assert_eq!(state, TransferState::Failed);
        assert_eq!(
            msg.as_deref(),
            Some("Keine Antwort (#OK#) innerhalb von 120 s")
        );
        assert!(st.out.is_empty());
    }

    #[test]
    fn tx_timeout_waiting_for_finack_aborts() {
        let tmp = tempfile::tempdir().unwrap();
        let (mut m, _) = tx(tmp.path(), b"hello");
        let mut next = 2;
        tx_feed(&mut m, 100, &ok_start(0), &mut next);
        assert_eq!(m.deadline(), Some(100 + T));
        let st = m.on_tick(100 + T);
        assert_eq!(st.end.clone().unwrap().0, TransferState::Failed);
        assert_eq!(raws(std::slice::from_ref(&st)), vec![abort_hello()]);
    }

    #[test]
    fn tx_zip_name_and_temp_removed() {
        for finish in [true, false] {
            let tmp = tempfile::tempdir().unwrap();
            let src = tmp.path().join("notiz.txt");
            std::fs::write(&src, b"73 73 73 73 73 73").unwrap();
            let zdir = tempfile::tempdir().unwrap();
            let zpath = zdir.path().to_path_buf();
            let zip = files::zip_file(&src, &zpath).unwrap();
            let zdata = std::fs::read(&zip).unwrap();
            let mut prep = tx_prep(tmp.path(), "notiz.txt.zip", &zdata);
            prep.path = src.clone();
            prep.compression = TxCompression::Zip;
            prep.temp = Some(zdir);
            let (mut m, st) = DidaditTx::new(prep, 0, T);
            m.bound(1);
            let Out::Raw(info) = &st.out[1] else {
                panic!("INFO erwartet");
            };
            let blk = BlockReader::default().feed_one(info).1.unwrap();
            let i = Info::parse(&blk.data).unwrap();
            assert_eq!(i.filename, "notiz.txt.zip");
            assert_eq!(i.size, zdata.len() as u64);
            assert_eq!(i.md5, md5_hex(&zdata));
            assert_eq!(m.info().path, src.to_string_lossy());
            assert!(zpath.exists());
            let mut next = 2;
            tx_feed(&mut m, 0, &ok_start(0), &mut next);
            let st = if finish {
                let fa = encode_block(BlockType::FinAck, Some(&md5_bytes(&zdata)), &[]);
                tx_feed(&mut m, 0, &fa, &mut next)
            } else {
                vec![m.on_abort(0)]
            };
            assert!(end(&st).is_some());
            assert!(!zpath.exists(), "Temp-Ordner gelöscht ({finish})");
        }
    }

    #[test]
    fn tx_close_fails_and_claims_ids() {
        let tmp = tempfile::tempdir().unwrap();
        let (mut m, _) = tx(tmp.path(), &[5u8; 9000]);
        let mut next = 2;
        tx_feed(&mut m, 0, &ok_start(0), &mut next);
        let st = m.on_close("Verbindung getrennt");
        assert_eq!(
            st.end,
            Some((TransferState::Failed, Some("Verbindung getrennt".into())))
        );
        assert!(st.out.is_empty());
        let mut ids = m.pending_ids();
        ids.sort();
        assert_eq!(ids, vec![1, 2, 3]);
        assert!(m.pending_ids().is_empty());
    }

    #[tokio::test]
    async fn tx_huffman_rejected() {
        let mut t = engine(true);
        let src = t.dir.path().join("h.txt");
        std::fs::write(&src, b"hello").unwrap();
        assert_eq!(
            t.e.send_file(
                t.id,
                &src,
                TxCompression::Huffman,
                TransferProtocol::Didadit
            ),
            Err("DIDADIT kennt kein //COMP".to_string())
        );
        assert!(t.e.sessions[&t.id].xfer.is_none());
        assert!(sent(&t.events()).is_empty());
    }

    #[tokio::test]
    async fn tx_send_file_starts_didadit() {
        let mut t = engine(true);
        let src = t.dir.path().join("hello.txt");
        std::fs::write(&src, b"hello").unwrap();
        t.e.send_file(t.id, &src, TxCompression::None, TransferProtocol::Didadit)
            .unwrap();
        let ev = t.events();
        let tx = sent(&ev);
        assert_eq!(tx.len(), 2, "{tx:?}");
        assert_eq!(tx[0], "#DIDADIT#\n");
        assert!(tx[1].contains("FILENAME=hello.txt"), "{:?}", tx[1]);
        let ti = transfers(&ev);
        assert_eq!(ti.len(), 1);
        assert_eq!(ti[0].protocol, TransferProtocol::Didadit);
        assert_eq!(ti[0].direction, TransferDirection::Tx);
        assert_eq!(ti[0].state, TransferState::Waiting);
        assert_eq!(
            t.e.send_user(t.id, "x\n"),
            Err(super::super::MSG_TX_BUSY.to_string())
        );
        // `#OK#` + START: DATA und FIN gehen hinaus, START nicht ins Terminal.
        let mut frame = b"\r#OK#\r".to_vec();
        frame.extend(start_bs(0, 2048));
        t.e.rx_stream(t.id, &frame);
        let ev = t.events();
        assert_eq!(text_of(&ev), "\n#OK#\n");
        assert_eq!(sent(&ev).len(), 2);
        assert_eq!(states(&ev), vec![TransferState::Running]);
        let mut fa = finack();
        fa.extend(b"Danach Text\r");
        t.e.rx_stream(t.id, &fa);
        let ev = t.events();
        assert_eq!(states(&ev), vec![TransferState::Done]);
        assert_eq!(text_of(&ev), "Danach Text\n");
        assert!(t.e.sessions[&t.id].xfer.is_none());
    }

    #[tokio::test(start_paused = true)]
    async fn tx_abort_before_ok_swallows_late_start_block() {
        for pad in [0usize, 240] {
            let mut t = engine(true);
            let src = t.dir.path().join("hello.txt");
            std::fs::write(&src, b"hello").unwrap();
            t.e.send_file(t.id, &src, TxCompression::None, TransferProtocol::Didadit)
                .unwrap();
            t.e.abort_transfer(t.id).unwrap();
            let ev = t.events();
            assert_eq!(
                states(&ev),
                vec![TransferState::Waiting, TransferState::Aborted]
            );
            // Die Box hatte schon geantwortet: `#OK#` + START; bei `pad`
            // endet das Budget (256 B) mitten im START-Block.
            let mut frame = b"x".repeat(pad);
            frame.extend(b"#OK#\r");
            frame.extend(start_bs(0, 2048));
            assert!(pad == 0 || frame.len() > 256);
            frame.extend(b"Hallo\r");
            t.e.rx_stream(t.id, &frame);
            let text = text_of(&t.events());
            assert!(!text.contains("OFFSET"), "pad {pad}: {text:?}");
            let want = if pad == 0 { "" } else { "Hallo\n" };
            assert_eq!(text, want, "pad {pad}");
            // Nach 2 s Ruhe wieder Text.
            tokio::time::advance(std::time::Duration::from_millis(2001)).await;
            t.e.tick();
            assert!(t.e.sessions[&t.id].xfer.is_none());
            t.e.rx_stream(t.id, b"Text\r");
            assert_eq!(text_of(&t.events()), "Text\n");
        }
    }
}
