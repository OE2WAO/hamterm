//! Datei-Kanal im hamterm-Modus: je Sitzung ein Sende- und ein
//! Empfangsplatz (gleichzeitig, also beide Richtungen auf einmal).
//!
//! Die Übertragung lebt im Modus (`Active`), nicht in `Session::xfer`: Sie
//! sperrt das Senden nicht, Chat bleibt möglich. Der Planer übergibt dem
//! Link so viele unbestätigte Dateiblöcke, wie in `FILE_AHEAD_MS` Sendezeit
//! passen (mindestens `FILE_WINDOW_BLOCKS`, höchstens das Link-Fenster
//! weniger eins); ein Chat-Block geht sofort an den Link, findet dort einen
//! freien Platz und wartet so höchstens hinter diesen.
//! Zustellungen der Dateiblöcke verbucht der Sendeplatz, die der übrigen
//! Nachrichten (Angebot, Annahme, …) werden verschluckt; die Oberfläche
//! sieht davon nie ein `Delivered`.
//!
//! Ab Modus-Version 2 sendet der Sender einen Strom: die Datei raw-Deflate
//! gepackt, wenn eine Probe am Anfang auf höchstens 90 % schrumpft, sonst
//! die Datei selbst. Der Empfänger schreibt den Strom in `<Ziel>.part`
//! (Begleitdatei `<Ziel>.part.json`) und setzt eine passende Teildatei
//! fort, auch aus einer früheren Verbindung (Annahme mit Offset).

use std::collections::VecDeque;
use std::io::{BufReader, BufWriter, Read, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;

use flate2::Compression;

use sha2::{Digest, Sha256};

use super::HState;
use crate::engine::state::Engine;
use crate::engine::xfer::{
    Progress, TransferDirection, TransferInfo, TransferProtocol, TransferState, TxCompression,
    TxPrep, MAX_RECEIVE_BYTES, MSG_TX_BUSY,
};
use crate::engine::{CommandReply, SessionId};
use crate::hmode::filemsg::{
    cut_chars, FileMsg, StreamInfo, MAX_NAME_BYTES, OFFER_HEAD, OFFER_HEAD_V2, VERSION_STREAM,
};
use crate::hmode::frame::{Block, MAX_PAYLOAD, OVERHEAD};
use crate::transfer::files::{self, PartClaim, PartMeta};
use crate::transfer::image;

/// Mindestens so viele Dateiblöcke dürfen beim Link unbestätigt sein
/// (auf langsamen Strecken, z. B. 1200 Baud, genau so viele).
pub const FILE_WINDOW_BLOCKS: usize = 2;
/// Sendezeit (ms), die unbestätigte Dateiblöcke einem Chat-Block höchstens
/// voraus sein sollen: bei 1200 Baud zwei volle Blöcke, auf schnellen
/// Strecken (9600 Baud, AXUDP) reicht sie für das ganze Link-Fenster.
const FILE_AHEAD_MS: u64 = 5_000;
/// Länge eines Frames ohne Info-Feld (Adressen, Steuerung, FCS).
const FRAME_OVERHEAD: u64 = 16;
/// `SendFile` mit Verfahren hamterm ohne aktiven Modus.
pub const MSG_NOT_IN_MODE: &str = "Gegenstelle ist nicht im hamterm-Modus";
/// `SendFile` mit einem anderen Verfahren im Modus.
pub const MSG_MODE_ONLY_HAMTERM: &str = "Im hamterm-Modus nur Verfahren hamterm";
/// `SendFile` mit einem anderen Verfahren, während der Modus abgesprochen wird.
pub const MSG_MODE_WAIT: &str = "hamterm-Modus wird gerade abgesprochen – bitte kurz warten";
/// `SendFile` hamterm mit Kompression (5a: nur ohne).
pub const MSG_MODE_NO_COMP: &str = "Verfahren hamterm sendet nur ohne Kompression";
/// Ablehnung, wenn der automatische Empfang aus ist.
pub const MSG_RX_OFF: &str = "Gegenstelle nimmt keine Dateien automatisch an";
/// Ablehnungen an die Gegenstelle (allgemein: keine Pfade, keine
/// Systemmeldungen über Funk; Einzelheiten nur lokal).
const REJ_BUSY: &str = "Empfang läuft schon";
const REJ_TOO_BIG: &str = "Datei zu groß";
const REJ_FAILED: &str = "Empfang nicht möglich";
/// Kleinster Platz für den Dateinamen im Angebot (Bytes).
const MIN_NAME_BYTES: usize = 8;
/// Verfahren in der Begleitdatei.
const META_PROTOCOL: &str = "hamterm";
/// So viele Byte vom Dateianfang probepacken (ganze Datei, wenn kleiner).
const PROBE_BYTES: usize = 64 * 1024;
/// Größter angenommener Strom: Deflate einer 10-MB-Datei bleibt darunter.
const MAX_STREAM_BYTES: u64 = 11 * 1024 * 1024;
/// Teildateien, deren Begleitdatei älter ist, löscht das nächste Angebot.
const PART_MAX_AGE: Duration = Duration::from_secs(7 * 24 * 3600);
/// Sender: Offset der Annahme hinter dem Stromende.
const MSG_NO_RESUME: &str = "Fortsetzen nicht möglich";

/// Sendeplatz.
pub(super) struct FileTx {
    info: TransferInfo,
    /// Gesendeter Strom (Version 1 und roh: die Datei).
    data: Vec<u8>,
    /// Bestätigte Bytes des Stroms (für `info.done` umgerechnet).
    acked: u64,
    /// An den Link übergebene Bytes.
    sent: usize,
    /// Unbestätigte Dateiblöcke beim Link (Sende-Id, Nutzbytes), Ende mit 0.
    inflight: VecDeque<(u64, usize)>,
    accepted: bool,
    /// Antwort (Annahme oder Ablehnung) auf das Angebot erhalten.
    answered: bool,
    /// Sende-Id des Endeblocks.
    end_sid: Option<u64>,
    deadline: u64,
    progress: Progress,
}

/// Empfangsplatz.
pub(super) struct FileRx {
    info: TransferInfo,
    /// Version 1: die Zieldatei; ab Version 2: die Teildatei.
    path: PathBuf,
    file: Option<BufWriter<std::fs::File>>,
    /// SHA-256 der empfangenen Bytes (nur Version 1).
    hasher: Sha256,
    expect: [u8; 32],
    deadline: u64,
    progress: Progress,
    /// Ab Version 2: Strom in die Teildatei.
    stream: Option<RxStream>,
}

/// Empfang eines Stroms (ab Version 2).
struct RxStream {
    si: StreamInfo,
    /// Zieldatei (ohne `.part`) und sicherer Name aus dem Angebot.
    target: PathBuf,
    base: String,
    /// Bytes des Stroms in der Teildatei.
    have: u64,
    /// Belegt die Teildatei, solange der Empfang läuft.
    _claim: PartClaim,
}

/// `n` Byte von `stream` in Byte der Originalgröße `size` umrechnen.
fn scale(n: u64, size: u64, stream: u64) -> u64 {
    if stream == 0 {
        return size;
    }
    (u128::from(n) * u128::from(size) / u128::from(stream)) as u64
}

/// Siehe `hm_file_window`: `per_byte_us` aus dem Laufzeit-Modell
/// (`None` vor der ersten Messung), `window` = wirksames Link-Fenster.
pub(super) fn file_window(per_byte_us: Option<u32>, paclen: usize, window: u8) -> usize {
    let Some(us) = per_byte_us else {
        return FILE_WINDOW_BLOCKS;
    };
    let most = usize::from(window)
        .saturating_sub(1)
        .max(FILE_WINDOW_BLOCKS);
    let frame = paclen as u64 + FRAME_OVERHEAD;
    let per_block_ms = (u64::from(us) * frame).div_ceil(1000).max(1);
    usize::try_from(FILE_AHEAD_MS / per_block_ms)
        .unwrap_or(usize::MAX)
        .clamp(FILE_WINDOW_BLOCKS, most)
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

fn with_suffix(p: &Path, suffix: &str) -> PathBuf {
    let mut s = p.as_os_str().to_owned();
    s.push(suffix);
    PathBuf::from(s)
}

/// raw-Deflate Stufe 6 (`None`: Fehler, dann roh).
fn deflate(d: &[u8]) -> Option<Vec<u8>> {
    let mut e = flate2::write::DeflateEncoder::new(Vec::new(), Compression::new(6));
    e.write_all(d).ok()?;
    e.finish().ok()
}

/// Strom zur Datei: gepackt (`true`), wenn die ersten `min(64 KB, Größe)`
/// Byte auf höchstens 90 % schrumpfen (bei kleinen Dateien ist die Probe
/// schon das Ergebnis), sonst die Datei selbst.
fn pick_stream(data: Vec<u8>) -> (Vec<u8>, bool) {
    let n = data.len().min(PROBE_BYTES);
    if n == 0 {
        return (data, false);
    }
    let Some(probe) = deflate(&data[..n]) else {
        return (data, false);
    };
    if probe.len() * 10 > n * 9 {
        return (data, false);
    }
    if n == data.len() {
        return (probe, true);
    }
    match deflate(&data) {
        Some(z) if z.len() < data.len() => (z, true),
        _ => (data, false),
    }
}

/// Teildatei samt Begleitdatei löschen (fehlende sind kein Fehler).
fn remove_part(part: &Path) {
    let _ = std::fs::remove_file(part);
    let _ = std::fs::remove_file(with_suffix(part, ".json"));
}

/// Teildatei für einen Strom: vorher alte Teildateien (7 Tage) aufräumen,
/// dann eine passende fortsetzen (unabhängig vom Namen) oder neu anlegen.
/// Liefert (Teildatei, Ziel, offene Datei, vorhandene Strom-Bytes).
fn open_part(
    dir: &Path,
    name: &str,
    size: u64,
    sha256: &[u8; 32],
    si: &StreamInfo,
    open: &files::OpenParts,
) -> Result<(PathBuf, PathBuf, std::fs::File, u64), String> {
    files::sweep_parts(dir, META_PROTOCOL, PART_MAX_AGE);
    let sha_hex = hex(sha256);
    let tag_hex = hex(&si.tag);
    let stream_size = u64::from(si.size);
    if let Some((part, _)) = files::find_resume_by_hash(
        dir,
        META_PROTOCOL,
        size,
        &sha_hex,
        stream_size,
        &tag_hex,
        open,
    ) {
        let f = std::fs::OpenOptions::new()
            .append(true)
            .open(&part)
            .map_err(|e| format!("Teildatei {} nicht öffenbar: {e}", part.display()))?;
        let have = f
            .metadata()
            .map_err(|e| format!("Teildatei {} nicht lesbar: {e}", part.display()))?
            .len();
        if have > 0 && have < stream_size {
            // Begleitdatei neu schreiben: zählt beim Aufräumen als frisch.
            if let Some(m) = files::read_meta(&part) {
                let _ = files::write_meta(&part, &m);
            }
            // `find_resume_by_hash` liefert nur `<Ziel>.part`.
            let target = part.with_extension("");
            return Ok((part, target, f, have));
        }
    }
    let target = files::unique_path(dir, name);
    let part = with_suffix(&target, ".part");
    let f = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&part)
        .map_err(|e| format!("Datei {} nicht anlegbar: {e}", part.display()))?;
    let meta = PartMeta {
        protocol: META_PROTOCOL.into(),
        size,
        md5: None,
        sha256: Some(sha_hex),
        stream_size: Some(stream_size),
        stream_tag: Some(tag_hex),
        deflate: Some(si.deflate),
    };
    if let Err(e) = files::write_meta(&part, &meta) {
        drop(f);
        remove_part(&part);
        return Err(format!(
            "Begleitdatei zu {} nicht anlegbar: {e}",
            part.display()
        ));
    }
    Ok((part, target, f, 0))
}

/// Liest `r` nach `target` (neu anlegen), höchstens `limit` Byte; liefert
/// Länge und SHA-256. Mehr als `limit` → Fehler (Ziel bleibt dem Aufrufer).
fn copy_limited(mut r: impl Read, target: &Path, limit: u64) -> Result<(u64, [u8; 32]), String> {
    let f = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(target)
        .map_err(|e| format!("Datei {} nicht anlegbar: {e}", target.display()))?;
    let mut w = BufWriter::new(f);
    let mut hasher = Sha256::new();
    let mut buf = vec![0u8; 64 * 1024];
    let mut total = 0u64;
    loop {
        let n = r
            .read(&mut buf)
            .map_err(|e| format!("Entpacken fehlgeschlagen: {e}"))?;
        if n == 0 {
            break;
        }
        total += n as u64;
        if total > limit {
            return Err("Mehr Daten als angekündigt".into());
        }
        hasher.update(&buf[..n]);
        w.write_all(&buf[..n])
            .map_err(|e| format!("Schreiben fehlgeschlagen: {e}"))?;
    }
    w.into_inner()
        .map_err(|e| e.error().to_string())
        .and_then(|f| f.sync_all().map_err(|e| e.to_string()))
        .map_err(|e| format!("Datei nicht gespeichert: {e}"))?;
    Ok((total, hasher.finalize().into()))
}

/// Strom in `part` vollständig: in `target` entpacken bzw. umbenennen;
/// liefert Länge und SHA-256 der Datei. Bei Fehler ist `target` wieder weg.
fn finish_part(
    part: &Path,
    target: &Path,
    deflate: bool,
    size: u64,
) -> Result<(u64, [u8; 32]), String> {
    if deflate {
        let f = std::fs::File::open(part)
            .map_err(|e| format!("Teildatei {} nicht lesbar: {e}", part.display()))?;
        let dec = flate2::read::DeflateDecoder::new(BufReader::new(f));
        let r = copy_limited(dec, target, size);
        if r.is_err() {
            let _ = std::fs::remove_file(target);
        }
        return r;
    }
    std::fs::rename(part, target).map_err(|e| format!("Umbenennen fehlgeschlagen: {e}"))?;
    let mut f = std::fs::File::open(target)
        .map_err(|e| format!("Datei {} nicht lesbar: {e}", target.display()))?;
    let mut hasher = Sha256::new();
    let total = std::io::copy(&mut f, &mut hasher)
        .map_err(|e| format!("Datei {} nicht lesbar: {e}", target.display()))?;
    Ok((total, hasher.finalize().into()))
}

/// Empfang ohne Erfolg: bisher empfangenes JPEG als `<Stamm> (unvollständig).jpg`
/// (mit `FF D9` am Ende) neben die Teildatei legen. Nur bei JPEG-Namen,
/// ungepacktem Strom und vorhandenen Byte; liefert den Pfad.
fn save_incomplete(part: &Path, target: &Path, deflate: bool, have: u64) -> Option<PathBuf> {
    let name = target.file_name()?.to_string_lossy().into_owned();
    if deflate || have == 0 || !image::is_jpeg_name(&name) {
        return None;
    }
    let dir = target.parent()?;
    let stem = target.file_stem()?.to_string_lossy().into_owned();
    let mut data = std::fs::read(part).ok()?;
    if data.is_empty() {
        return None;
    }
    image::close_jpeg(&mut data);
    let path = files::unique_path(dir, &format!("{stem} (unvollständig).jpg"));
    let mut f = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&path)
        .ok()?;
    if f.write_all(&data).is_err() {
        drop(f);
        let _ = std::fs::remove_file(&path);
        return None;
    }
    Some(path)
}

impl FileTx {
    pub(super) fn deadline(&self) -> u64 {
        self.deadline
    }
}

impl FileRx {
    pub(super) fn deadline(&self) -> u64 {
        self.deadline
    }
}

fn verb(state: TransferState) -> &'static str {
    match state {
        TransferState::Done => "fertig",
        TransferState::Aborted => "abgebrochen",
        _ => "fehlgeschlagen",
    }
}

/// Grund der Gegenstelle zur Anzeige: ohne Steuerzeichen, höchstens
/// `MAX_PAYLOAD` Bytes.
fn peer_reason(raw: &str) -> String {
    let clean: String = raw.chars().filter(|c| !c.is_control()).collect();
    cut_chars(clean.trim(), MAX_PAYLOAD).to_string()
}

fn with_reason(msg: &Option<String>) -> String {
    msg.as_deref().map(|m| format!(": {m}")).unwrap_or_default()
}

impl Engine {
    fn hm_act(&mut self, id: SessionId) -> Option<&mut super::Active> {
        match self.sessions.get_mut(&id).map(|s| &mut s.hmode) {
            Some(HState::Active(a)) => Some(a),
            _ => None,
        }
    }

    fn hm_port(&self, id: SessionId) -> Option<hamterm_transport::PortId> {
        self.sessions.get(&id).map(|s| s.port)
    }

    /// Andere Verfahren im Modus bzw. während der Absprache ablehnen.
    pub(in crate::engine) fn hm_classic_check(&self, id: SessionId) -> Result<(), String> {
        match self.sessions.get(&id).map(|s| &s.hmode) {
            Some(HState::Active(_)) => Err(MSG_MODE_ONLY_HAMTERM.into()),
            Some(HState::Offered { .. }) => Err(MSG_MODE_WAIT.into()),
            _ => Ok(()),
        }
    }

    /// Darf jetzt eine Datei per hamterm gesendet werden?
    pub(in crate::engine) fn hm_file_check(
        &mut self,
        id: SessionId,
        compression: TxCompression,
    ) -> Result<(), String> {
        if !self.sessions.contains_key(&id) {
            return Err(format!("Sitzung {} nicht vorhanden", id.0));
        }
        let Some(a) = self.hm_act(id) else {
            return Err(MSG_NOT_IN_MODE.into());
        };
        if a.sec.as_ref().is_some_and(|s| !s.ready()) {
            // Version 3: bis zum Abschluss des Handshakes keine Dateiblöcke.
            return Err(MSG_MODE_WAIT.into());
        }
        if a.tx.is_some() {
            return Err(MSG_TX_BUSY.into());
        }
        if compression != TxCompression::None {
            return Err(MSG_MODE_NO_COMP.into());
        }
        Ok(())
    }

    /// Größte Nutzdatenlänge, mit der ein Block in ein Paket passt; ab
    /// Version 3 ohne die 8 Byte des Prüfzeichens (Protokoll 9.5).
    fn hm_file_max(&self, id: SessionId) -> usize {
        let paclen = self.sessions.get(&id).map_or(0, |s| s.link.paclen());
        MAX_PAYLOAD
            .min(paclen.saturating_sub(OVERHEAD))
            .saturating_sub(self.hm_tag_room(id))
            .max(1)
    }

    /// Unbestätigte Dateiblöcke, die der Link haben darf: so viele, wie in
    /// `FILE_AHEAD_MS` Sendezeit passen (Zeit je Byte aus dem
    /// Laufzeit-Modell), mindestens `FILE_WINDOW_BLOCKS`, höchstens das
    /// wirksame Link-Fenster weniger eins (Platz für Chat und Steuerung).
    /// Ohne Messung `FILE_WINDOW_BLOCKS`.
    fn hm_file_window(&self, id: SessionId) -> usize {
        self.sessions.get(&id).map_or(FILE_WINDOW_BLOCKS, |s| {
            let st = s.link.stats();
            file_window(st.rtt_per_byte_us, s.link.paclen(), st.window)
        })
    }

    /// Strom-Format (Kompression, Fortsetzen) im laufenden Modus?
    fn hm_file_v2(&self, id: SessionId) -> bool {
        match self.sessions.get(&id).map(|s| &s.hmode) {
            Some(HState::Active(a)) => a.version >= VERSION_STREAM,
            _ => false,
        }
    }

    /// Dateinachricht senden; liefert die Sende-Id.
    fn hm_file_send(&mut self, id: SessionId, m: &FileMsg) -> Result<u64, String> {
        let max = self.hm_file_max(id);
        self.hm_send_block(id, &m.to_block(max))
    }

    /// Dateinachricht senden, deren Zustellung nicht gemeldet wird.
    fn hm_file_send_hidden(&mut self, id: SessionId, m: &FileMsg) -> Result<(), String> {
        let sid = self.hm_file_send(id, m)?;
        if let Some(s) = self.sessions.get_mut(&id) {
            s.hidden_sends.insert(sid);
        }
        Ok(())
    }

    /// Nach `prepare_tx`: Angebot senden, Sendeplatz belegen, `Waiting`.
    pub(in crate::engine) fn hm_send_file(
        &mut self,
        id: SessionId,
        prep: TxPrep,
    ) -> Result<CommandReply, String> {
        let sha256: [u8; 32] = Sha256::digest(&prep.data).into();
        let size = prep.data.len();
        let v2 = self.hm_file_v2(id);
        // Ein Block je Paket: Name auf den Platz nach dem Kopf des Angebots.
        let head = if v2 { OFFER_HEAD_V2 } else { OFFER_HEAD };
        let room = MAX_NAME_BYTES.min(self.hm_file_max(id).saturating_sub(head));
        if room < MIN_NAME_BYTES {
            return Err("Paketlänge zu klein für das Verfahren hamterm".into());
        }
        let size32 = u32::try_from(size).map_err(|_| "Die Datei ist zu groß".to_string())?;
        let name = files::fit_name(&prep.name, room);
        let (data, stream) = if v2 {
            let (data, deflate) = pick_stream(prep.data);
            let tag: [u8; 32] = Sha256::digest(&data).into();
            let si = StreamInfo {
                deflate,
                size: u32::try_from(data.len()).map_err(|_| "Die Datei ist zu groß".to_string())?,
                tag: [tag[0], tag[1], tag[2], tag[3]],
            };
            (data, Some(si))
        } else {
            (prep.data, None)
        };
        let offer = FileMsg::Offer {
            size: size32,
            sha256,
            name: name.clone(),
            stream,
        };
        self.hm_file_send_hidden(id, &offer)?;
        let now = self.now_ms();
        let timeout = self.xfer_timeout();
        let info = TransferInfo {
            protocol: TransferProtocol::Hamterm,
            direction: TransferDirection::Tx,
            name,
            path: prep.path.to_string_lossy().into_owned(),
            size: size as u64,
            done: 0,
            state: TransferState::Waiting,
            crc_ok: None,
            message: None,
            resumable: false,
            incomplete: None,
        };
        let Some(a) = self.hm_act(id) else {
            return Err(MSG_NOT_IN_MODE.into());
        };
        a.tx = Some(Box::new(FileTx {
            info: info.clone(),
            data,
            acked: 0,
            sent: 0,
            inflight: VecDeque::new(),
            accepted: false,
            answered: false,
            end_sid: None,
            deadline: now + timeout,
            progress: Progress::default(),
        }));
        let how = match stream {
            Some(si) if si.deflate => format!(", gepackt {} Bytes", si.size),
            Some(_) => ", ungepackt".to_string(),
            None => String::new(),
        };
        self.debug(
            prep.port,
            format!(
                "hamterm-Senden: {} ({size} Bytes{how}) – warte auf Annahme",
                info.name
            ),
        );
        self.emit_transfer(id, &info);
        Ok(CommandReply::None)
    }

    /// Block des Datei-Kanals (Zähler schon verbucht).
    pub(super) fn hm_file_block(&mut self, id: SessionId, b: Block) {
        let Some(port) = self.hm_port(id) else {
            return;
        };
        let version = if self.hm_file_v2(id) {
            VERSION_STREAM
        } else {
            1
        };
        let msg = match FileMsg::from_block(&b, version) {
            Ok(m) => m,
            Err(e) => {
                return self.debug(port, format!("hamterm-Datei: {e} – verworfen"));
            }
        };
        match msg {
            FileMsg::Offer {
                size,
                sha256,
                name,
                stream,
            } => self.hm_file_offer(id, size, sha256, &name, stream),
            FileMsg::Accept { .. } | FileMsg::Reject { .. } if self.hm_stale_reply(id) => {}
            FileMsg::Accept { offset } => self.hm_file_accept(id, offset),
            FileMsg::Reject { reason } => {
                if let Some(t) = self.hm_act(id).and_then(|a| a.tx.as_mut()) {
                    t.answered = true;
                }
                let reason = peer_reason(&reason);
                self.hm_tx_peer_end(id, TransferState::Failed, reason, "Ablehnung")
            }
            // Abbruch des Empfängers gibt es erst nach seiner Annahme; davor
            // gehört er zu einer früheren Übertragung.
            FileMsg::AbortRx
                if !self
                    .hm_act(id)
                    .is_some_and(|a| a.tx.as_ref().is_some_and(|t| t.accepted)) =>
            {
                self.debug(
                    port,
                    "hamterm-Datei: Abbruch ohne laufendes Senden – ignoriert",
                );
            }
            FileMsg::AbortRx => self.hm_tx_peer_end(
                id,
                TransferState::Aborted,
                "Gegenstelle hat abgebrochen".into(),
                "Abbruch",
            ),
            FileMsg::Data(d) => self.hm_file_data(id, &d),
            FileMsg::End => self.hm_file_finish(id),
            FileMsg::AbortTx => {
                if self.hm_act(id).is_some_and(|a| a.rx.is_some()) {
                    // Ab Version 2 bleibt die Teildatei zum Fortsetzen.
                    self.hm_rx_end(
                        id,
                        TransferState::Aborted,
                        Some("Gegenstelle hat abgebrochen".into()),
                        false,
                        false,
                    );
                } else {
                    self.debug(port, "hamterm-Datei: Abbruch ohne Empfang – ignoriert");
                }
            }
        }
    }

    /// Annahme/Ablehnung, die zu einem schon beendeten Angebot gehört
    /// (`Active::tx_unanswered`): verbuchen und verschlucken (`true`).
    fn hm_stale_reply(&mut self, id: SessionId) -> bool {
        let Some(a) = self.hm_act(id) else {
            return false;
        };
        if a.tx_unanswered == 0 {
            return false;
        }
        a.tx_unanswered -= 1;
        if let Some(port) = self.hm_port(id) {
            self.debug(
                port,
                "hamterm-Datei: Antwort auf ein beendetes Angebot – ignoriert",
            );
        }
        true
    }

    /// Antwort der Gegenstelle, die das Senden beendet.
    fn hm_tx_peer_end(&mut self, id: SessionId, state: TransferState, why: String, what: &str) {
        if self.hm_act(id).is_some_and(|a| a.tx.is_some()) {
            self.hm_tx_end(id, state, Some(why), false);
        } else if let Some(port) = self.hm_port(id) {
            self.debug(
                port,
                format!("hamterm-Datei: {what} ohne Senden – ignoriert"),
            );
        }
    }

    /// Annahme: Daten senden, ab Version 2 ab dem Offset `offset` im Strom.
    fn hm_file_accept(&mut self, id: SessionId, offset: Option<u32>) {
        let now = self.now_ms();
        let timeout = self.xfer_timeout();
        let port = self.hm_port(id);
        let Some(t) = self
            .hm_act(id)
            .and_then(|a| a.tx.as_mut())
            .filter(|t| !t.accepted)
        else {
            if let Some(port) = port {
                self.debug(port, "hamterm-Datei: Annahme ohne Angebot – ignoriert");
            }
            return;
        };
        t.accepted = true;
        t.answered = true;
        let start = offset.map_or(0, |o| o as usize);
        if start > t.data.len() {
            let why = format!(
                "{MSG_NO_RESUME} (Offset {start} hinter {} Bytes)",
                t.data.len()
            );
            if let Some(port) = port {
                self.debug(port, format!("hamterm-Datei: {why}"));
            }
            return self.hm_tx_end(id, TransferState::Failed, Some(MSG_NO_RESUME.into()), true);
        }
        t.sent = start;
        t.acked = start as u64;
        t.info.done = scale(t.acked, t.info.size, t.data.len() as u64);
        t.deadline = now + timeout;
        t.info.state = TransferState::Running;
        t.progress.due(now);
        let info = t.info.clone();
        if let (Some(port), true) = (port, start > 0) {
            self.debug(
                port,
                format!(
                    "hamterm-Senden: {} – fortgesetzt ab Byte {start}",
                    info.name
                ),
            );
        }
        self.emit_transfer(id, &info);
        self.hm_file_pump(id);
    }

    /// Eigene Übertragung angenommen und noch nicht zu Ende gesendet?
    pub(super) fn hm_file_tx_running(&mut self, id: SessionId) -> bool {
        self.hm_act(id)
            .and_then(|a| a.tx.as_ref())
            .is_some_and(|t| t.accepted && t.end_sid.is_none())
    }

    /// Nach „Klartext senden“: angehaltene Übertragung fortsetzen.
    pub(super) fn hm_file_resume(&mut self, id: SessionId) {
        self.hm_file_pump(id);
    }

    /// Planer: Dateiblöcke nachschieben, solange das Fenster Platz hat.
    /// Bei gesperrter Eingabe (Verschlüsselung endete ohne eigenes Zutun,
    /// 9.6 Punkt 5) geht kein DATA/END hinaus: die Übertragung hält an.
    fn hm_file_pump(&mut self, id: SessionId) {
        if self.sessions.get(&id).is_some_and(|s| s.hm_plain_lock) {
            return;
        }
        let max = self.hm_file_max(id);
        let window = self.hm_file_window(id);
        loop {
            let Some(t) = self.hm_act(id).and_then(|a| a.tx.as_mut()) else {
                return;
            };
            if !t.accepted || t.end_sid.is_some() || t.inflight.len() >= window {
                return;
            }
            let n = max.min(t.data.len() - t.sent);
            let msg = if n > 0 {
                FileMsg::Data(t.data[t.sent..t.sent + n].to_vec())
            } else {
                FileMsg::End
            };
            let sid = match self.hm_file_send(id, &msg) {
                Ok(sid) => sid,
                Err(e) => return self.hm_tx_end(id, TransferState::Failed, Some(e), false),
            };
            let Some(t) = self.hm_act(id).and_then(|a| a.tx.as_mut()) else {
                if let Some(s) = self.sessions.get_mut(&id) {
                    s.hidden_sends.insert(sid);
                }
                return;
            };
            t.sent += n;
            t.inflight.push_back((sid, n));
            if n == 0 {
                t.end_sid = Some(sid);
            }
        }
    }

    /// Zustellung `sid`: gehört sie zum Sendeplatz, wird sie dort verbucht
    /// (`true` = nicht melden).
    pub(in crate::engine) fn hm_file_delivered(&mut self, id: SessionId, sid: u64) -> bool {
        let now = self.now_ms();
        let timeout = self.xfer_timeout();
        let Some(t) = self.hm_act(id).and_then(|a| a.tx.as_mut()) else {
            return false;
        };
        let Some(i) = t.inflight.iter().position(|(s, _)| *s == sid) else {
            return false;
        };
        let bytes: usize = t.inflight.drain(..=i).map(|(_, n)| n).sum();
        t.acked += bytes as u64;
        t.info.done = scale(t.acked, t.info.size, t.data.len() as u64);
        t.deadline = now + timeout;
        if t.end_sid == Some(sid) {
            self.hm_tx_end(id, TransferState::Done, None, false);
            return true;
        }
        if t.progress.due(now) {
            let info = t.info.clone();
            self.emit_transfer(id, &info);
        }
        self.hm_file_pump(id);
        true
    }

    /// Sendeplatz freigeben: Zustand melden, offene Zustellungen
    /// verschlucken, bei `tell` die Gegenstelle informieren (AbortTx).
    fn hm_tx_end(&mut self, id: SessionId, state: TransferState, msg: Option<String>, tell: bool) {
        let Some(a) = self.hm_act(id) else {
            return;
        };
        let Some(mut t) = a.tx.take() else {
            return;
        };
        if !t.answered {
            // Die Antwort auf dieses Angebot kommt noch.
            a.tx_unanswered += 1;
        }
        if let Some(s) = self.sessions.get_mut(&id) {
            s.hidden_sends
                .extend(t.inflight.drain(..).map(|(sid, _)| sid));
        }
        if tell {
            if let Err(e) = self.hm_file_send_hidden(id, &FileMsg::AbortTx) {
                if let Some(port) = self.hm_port(id) {
                    self.debug(port, format!("hamterm-Datei: Abbruch nicht gesendet: {e}"));
                }
            }
        }
        t.info.state = state;
        t.info.message = msg;
        if let Some(port) = self.hm_port(id) {
            self.debug(
                port,
                format!(
                    "hamterm-Senden {}: {}{}",
                    verb(state),
                    t.info.name,
                    with_reason(&t.info.message)
                ),
            );
        }
        self.emit_transfer(id, &t.info);
    }

    /// Angebot der Gegenstelle: annehmen (Datei bzw. Teildatei anlegen oder
    /// fortsetzen) oder ablehnen.
    fn hm_file_offer(
        &mut self,
        id: SessionId,
        size: u32,
        sha256: [u8; 32],
        name: &str,
        stream: Option<StreamInfo>,
    ) {
        let Some(port) = self.hm_port(id) else {
            return;
        };
        let name = files::safe_name(name);
        let size = u64::from(size);
        let dir = self.settings.transfer.effective_download_dir();
        let busy = self.hm_act(id).is_some_and(|a| a.rx.is_some());
        let open_parts = self.open_parts.clone();
        // Fehler: (Grund an die Gegenstelle, Meldung hier).
        let check = if busy {
            Err((REJ_BUSY, "Es läuft schon ein Empfang".to_string()))
        } else if !self.settings.transfer.autobin_receive {
            Err((MSG_RX_OFF, MSG_RX_OFF.to_string()))
        } else if size > MAX_RECEIVE_BYTES {
            Err((
                REJ_TOO_BIG,
                format!(
                    "Angekündigte Größe {size} Bytes über der Grenze von {} MB",
                    MAX_RECEIVE_BYTES / (1024 * 1024)
                ),
            ))
        } else {
            match stream {
                Some(si) if u64::from(si.size) > MAX_STREAM_BYTES => Err((
                    REJ_TOO_BIG,
                    format!("Angekündigter Strom {} Bytes zu groß", si.size),
                )),
                Some(si) if !si.deflate && u64::from(si.size) != size => Err((
                    REJ_FAILED,
                    format!(
                        "Angebot widersprüchlich: ungepackter Strom {} statt {size} Bytes",
                        si.size
                    ),
                )),
                _ => Ok(()),
            }
        };
        // (Datei zum Schreiben, Pfad, Ziel, vorhandene Strom-Bytes).
        let opened = check.and_then(|()| {
            std::fs::create_dir_all(&dir)
                .map_err(|e| format!("Ordner {} nicht anlegbar: {e}", dir.display()))
                .and_then(|_| match stream {
                    Some(si) => open_part(&dir, &name, size, &sha256, &si, &open_parts)
                        .map(|(part, target, f, have)| (f, part, target, have)),
                    None => {
                        let path = files::unique_path(&dir, &name);
                        std::fs::OpenOptions::new()
                            .write(true)
                            .create_new(true)
                            .open(&path)
                            .map(|f| (f, path.clone(), path.clone(), 0))
                            .map_err(|e| format!("Datei {} nicht anlegbar: {e}", path.display()))
                    }
                })
                .map_err(|e| (REJ_FAILED, e))
        });
        let mut info = TransferInfo {
            protocol: TransferProtocol::Hamterm,
            direction: TransferDirection::Rx,
            name: name.clone(),
            path: String::new(),
            size,
            done: 0,
            state: TransferState::Waiting,
            crc_ok: None,
            message: None,
            resumable: false,
            incomplete: None,
        };
        let (file, path, target, have) = match opened {
            Ok(v) => v,
            Err((to_peer, reason)) => {
                self.debug(
                    port,
                    format!("hamterm-Empfang abgelehnt: {} ({reason})", info.name),
                );
                let reject = FileMsg::Reject {
                    reason: to_peer.to_string(),
                };
                if let Err(e) = self.hm_file_send_hidden(id, &reject) {
                    self.debug(
                        port,
                        format!("hamterm-Datei: Ablehnung nicht gesendet: {e}"),
                    );
                }
                if !busy {
                    info.state = TransferState::Failed;
                    info.message = Some(reason);
                    self.emit_transfer(id, &info);
                }
                return;
            }
        };
        info.name = target
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        info.path = target.to_string_lossy().into_owned();
        let accept = FileMsg::Accept {
            offset: stream.map(|_| have as u32),
        };
        if let Err(e) = self.hm_file_send_hidden(id, &accept) {
            drop(file);
            match stream {
                Some(_) if have > 0 => {}
                Some(_) => remove_part(&path),
                None => {
                    let _ = std::fs::remove_file(&path);
                }
            }
            info.state = TransferState::Failed;
            info.message = Some(e);
            info.resumable = stream.is_some() && have > 0;
            self.emit_transfer(id, &info);
            return;
        }
        let rx_stream = stream.map(|si| {
            info.done = scale(have, size, u64::from(si.size));
            info.resumable = true;
            RxStream {
                si,
                target: target.clone(),
                base: name.clone(),
                have,
                _claim: open_parts.claim(&path),
            }
        });
        let now = self.now_ms();
        let timeout = self.xfer_timeout();
        let Some(a) = self.hm_act(id) else {
            return;
        };
        a.rx = Some(Box::new(FileRx {
            info: info.clone(),
            path,
            file: Some(BufWriter::new(file)),
            hasher: Sha256::new(),
            expect: sha256,
            deadline: now + timeout,
            progress: Progress::default(),
            stream: rx_stream,
        }));
        let how = match stream {
            Some(_) if have > 0 => format!(" – fortgesetzt ab Byte {have} des Stroms"),
            Some(si) if si.deflate => format!(", gepackt {} Bytes", si.size),
            _ => String::new(),
        };
        self.debug(
            port,
            format!("hamterm-Empfang: {} ({size} Bytes{how})", info.name),
        );
        self.emit_transfer(id, &info);
    }

    /// Datenblock: in die Datei bzw. Teildatei schreiben.
    fn hm_file_data(&mut self, id: SessionId, d: &[u8]) {
        let now = self.now_ms();
        let timeout = self.xfer_timeout();
        let port = self.hm_port(id);
        let Some(r) = self.hm_act(id).and_then(|a| a.rx.as_mut()) else {
            if let Some(port) = port {
                self.debug(
                    port,
                    format!("hamterm-Datei: {} B ohne Empfang – verworfen", d.len()),
                );
            }
            return;
        };
        let n = d.len() as u64;
        let over = match &r.stream {
            Some(st) => st.have + n > u64::from(st.si.size),
            None => r.info.done + n > r.info.size,
        };
        if over {
            return self.hm_rx_end(
                id,
                TransferState::Failed,
                Some("Mehr Daten als angekündigt".into()),
                true,
                true,
            );
        }
        if let Some(Err(e)) = r.file.as_mut().map(|f| f.write_all(d)) {
            return self.hm_rx_end(
                id,
                TransferState::Failed,
                Some(format!("Schreiben fehlgeschlagen: {e}")),
                true,
                false,
            );
        }
        match r.stream.as_mut() {
            Some(st) => {
                st.have += n;
                r.info.done = scale(st.have, r.info.size, u64::from(st.si.size));
            }
            None => {
                r.hasher.update(d);
                r.info.done += n;
            }
        }
        r.deadline = now + timeout;
        let first = r.info.state == TransferState::Waiting;
        r.info.state = TransferState::Running;
        if r.progress.due(now) || first {
            let info = r.info.clone();
            self.emit_transfer(id, &info);
        }
    }

    /// Endeblock: Datei schließen, Länge und SHA-256 prüfen, `Done`. Ab
    /// Version 2 vorher den Strom prüfen und entpacken bzw. umbenennen.
    fn hm_file_finish(&mut self, id: SessionId) {
        let port = self.hm_port(id);
        let Some(mut r) = self.hm_act(id).and_then(|a| a.rx.take()) else {
            if let Some(port) = port {
                self.debug(port, "hamterm-Datei: Ende ohne Empfang – ignoriert");
            }
            return;
        };
        let flushed = match r.file.take() {
            Some(f) => f
                .into_inner()
                .map_err(|e| e.error().to_string())
                .and_then(|f| f.sync_all().map_err(|e| e.to_string())),
            None => Ok(()),
        };
        // (Länge, SHA-256) der fertigen Datei.
        let saved = match (flushed, r.stream.take()) {
            (Err(e), st) => {
                r.info.resumable = st.is_some();
                Err(format!("Datei nicht gespeichert: {e}"))
            }
            (Ok(()), None) => Ok((r.info.done, r.hasher.clone().finalize().into())),
            (Ok(()), Some(st)) => Self::hm_file_finish_stream(&mut r, st),
        };
        match saved {
            Err(e) => {
                r.info.state = TransferState::Failed;
                r.info.message = Some(e);
            }
            Ok((len, hash)) => {
                let len_ok = len == r.info.size;
                let ok = len_ok && hash == r.expect;
                r.info.done = len;
                r.info.state = TransferState::Done;
                r.info.crc_ok = Some(ok);
                if !len_ok {
                    r.info.message = Some(format!(
                        "Nur {len} von {} Bytes – Datei trotzdem gespeichert",
                        r.info.size
                    ));
                } else if !ok {
                    r.info.message = Some("Prüfsumme falsch – Datei trotzdem gespeichert".into());
                }
            }
        }
        if let Some(port) = port {
            let check = match r.info.crc_ok {
                Some(true) => " (SHA-256 ok)",
                Some(false) => " (Prüfung fehlgeschlagen)",
                None => "",
            };
            self.debug(
                port,
                format!(
                    "hamterm-Empfang {}: {}{check}{}",
                    verb(r.info.state),
                    r.info.name,
                    with_reason(&r.info.message)
                ),
            );
        }
        self.emit_transfer(id, &r.info);
    }

    /// Strom vollständig? Dann entpacken bzw. umbenennen (Ziel inzwischen
    /// belegt → freier Name), Teil- und Begleitdatei löschen. Ein falscher
    /// Strom wird verworfen (Fortsetzen brächte dasselbe).
    fn hm_file_finish_stream(r: &mut FileRx, st: RxStream) -> Result<(u64, [u8; 32]), String> {
        r.info.resumable = false;
        let part = r.path.clone();
        if st.have != u64::from(st.si.size) {
            remove_part(&part);
            return Err(format!(
                "Nur {} von {} Bytes des Stroms",
                st.have, st.si.size
            ));
        }
        let target = if st.target.exists() {
            let dir = part.parent().map(Path::to_path_buf).unwrap_or_default();
            files::unique_path(&dir, &st.base)
        } else {
            st.target.clone()
        };
        let result = finish_part(&part, &target, st.si.deflate, r.info.size);
        remove_part(&part);
        if result.is_ok() {
            r.info.name = target
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default();
            r.info.path = target.to_string_lossy().into_owned();
        }
        result
    }

    /// Empfangsplatz freigeben. Version 1: bei `Aborted` ist die Teildatei
    /// weg, sonst bleibt sie. Ab Version 2 entscheidet `discard`: Teil- und
    /// Begleitdatei weg, sonst bleiben sie zum Fortsetzen (`resumable`).
    /// Bei `tell` die Gegenstelle informieren (AbortRx).
    pub(super) fn hm_rx_end(
        &mut self,
        id: SessionId,
        state: TransferState,
        msg: Option<String>,
        tell: bool,
        discard: bool,
    ) {
        let Some(mut r) = self.hm_act(id).and_then(|a| a.rx.take()) else {
            return;
        };
        drop(r.file.take());
        match r.stream.take() {
            Some(st) => {
                r.info.incomplete = save_incomplete(&r.path, &st.target, st.si.deflate, st.have)
                    .map(|p| p.to_string_lossy().into_owned());
                if discard {
                    remove_part(&r.path);
                }
                r.info.resumable = !discard;
                drop(st);
            }
            None if state == TransferState::Aborted => {
                let _ = std::fs::remove_file(&r.path);
            }
            None => {}
        }
        if tell {
            if let Err(e) = self.hm_file_send_hidden(id, &FileMsg::AbortRx) {
                if let Some(port) = self.hm_port(id) {
                    self.debug(port, format!("hamterm-Datei: Abbruch nicht gesendet: {e}"));
                }
            }
        }
        r.info.state = state;
        r.info.message = msg;
        if let Some(port) = self.hm_port(id) {
            self.debug(
                port,
                format!(
                    "hamterm-Empfang {}: {}{}",
                    verb(state),
                    r.info.name,
                    with_reason(&r.info.message)
                ),
            );
        }
        self.emit_transfer(id, &r.info);
    }

    /// `AbortTransfer`: den Platz der Richtung `dir` abbrechen, ohne
    /// Richtung beide. `false` = keiner (davon) belegt.
    pub(in crate::engine) fn hm_file_abort(
        &mut self,
        id: SessionId,
        dir: Option<TransferDirection>,
    ) -> bool {
        let Some(a) = self.hm_act(id) else {
            return false;
        };
        let want = |d| dir.is_none_or(|w| w == d);
        let tx = a.tx.is_some() && want(TransferDirection::Tx);
        let rx = a.rx.is_some() && want(TransferDirection::Rx);
        if tx {
            self.hm_tx_end(id, TransferState::Aborted, None, true);
        }
        if rx {
            // Abbruch durch den Empfänger selbst: Teildatei weg.
            self.hm_rx_end(id, TransferState::Aborted, None, true, true);
        }
        tx || rx
    }

    /// Beide Plätze scheitern mit `why` (Modusende, Trennen); die
    /// Empfangsdatei bzw. Teildatei bleibt. Der Gegenstelle wird nichts gesendet.
    pub(in crate::engine) fn hm_file_stop(&mut self, id: SessionId, why: &str) {
        self.hm_file_stop_as(id, why, TransferState::Failed);
    }

    /// Wie `hm_file_stop`, mit gewähltem Endzustand (`Aborted`: Teildatei weg).
    pub(in crate::engine) fn hm_file_stop_as(
        &mut self,
        id: SessionId,
        why: &str,
        state: TransferState,
    ) {
        self.hm_tx_end(id, state, Some(why.into()), false);
        let discard = state == TransferState::Aborted;
        self.hm_rx_end(id, state, Some(why.into()), false, discard);
    }

    /// Fristen der Plätze (`TRANSFER_TIMEOUT_MS` ohne Daten bzw. Bestätigung).
    pub(in crate::engine) fn hm_file_tick(&mut self, id: SessionId, now: u64) {
        let secs = self.xfer_timeout() / 1000;
        let Some(a) = self.hm_act(id) else {
            return;
        };
        let tx_due = a.tx.as_ref().is_some_and(|t| t.deadline <= now);
        let rx_due = a.rx.as_ref().is_some_and(|r| r.deadline <= now);
        if tx_due {
            self.hm_tx_end(
                id,
                TransferState::Failed,
                Some(format!("Keine Antwort innerhalb von {secs} s")),
                true,
            );
        }
        if rx_due {
            self.hm_rx_end(
                id,
                TransferState::Failed,
                Some(format!("Keine Daten seit {secs} s")),
                true,
                false,
            );
        }
    }
}

#[cfg(test)]
mod reason_tests {
    use super::{file_window, FILE_WINDOW_BLOCKS};
    use std::io::Read;

    fn inflate(z: &[u8]) -> Vec<u8> {
        let mut out = Vec::new();
        flate2::read::DeflateDecoder::new(z)
            .read_to_end(&mut out)
            .unwrap();
        out
    }

    #[test]
    fn pick_stream_probe_decides() {
        // Über 64 KB: Probe am Anfang, dann die ganze Datei gepackt.
        let text = b"73 de OE2WAO, Packet-Radio ueber HAMNET\r\n".repeat(5_000);
        assert!(text.len() > super::PROBE_BYTES);
        let (z, deflate) = super::pick_stream(text.clone());
        assert!(deflate && z.len() * 10 < text.len(), "{}", z.len());
        assert_eq!(inflate(&z), text);
        // Klein: die Probe ist schon das Ergebnis.
        let small = b"Hallo Hallo Hallo Hallo Hallo Hallo Hallo".to_vec();
        let (z, deflate) = super::pick_stream(small.clone());
        assert!(deflate);
        assert_eq!(inflate(&z), small);
        // Zufall bleibt roh, leer auch.
        let mut x: u32 = 1;
        let noise: Vec<u8> = (0..100_000)
            .map(|_| {
                x = x.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                (x >> 24) as u8
            })
            .collect();
        assert_eq!(super::pick_stream(noise.clone()), (noise, false));
        assert_eq!(super::pick_stream(Vec::new()), (Vec::new(), false));
        assert_eq!(super::scale(5, 100, 10), 50);
        assert_eq!(super::scale(0, 0, 0), 0);
    }

    #[test]
    fn file_window_follows_line_speed() {
        // ohne Messung: Mindestfenster
        assert_eq!(file_window(None, 256, 7), FILE_WINDOW_BLOCKS);
        // 1200 Baud (8333 µs/Byte): ein Block 2,3 s → 2 Blöcke
        assert_eq!(file_window(Some(8333), 256, 7), 2);
        // 9600 Baud (1042 µs/Byte): 283 ms je Block → Fenster weniger eins
        assert_eq!(file_window(Some(1042), 256, 4), 3);
        assert_eq!(file_window(Some(1042), 256, 7), 6);
        // AXUDP: fast keine Zeit je Byte → Fenster weniger eins
        assert_eq!(file_window(Some(5), 256, 7), 6);
        // verkleinertes Fenster nach Verlust, aber nie unter das Minimum
        assert_eq!(file_window(Some(5), 256, 1), FILE_WINDOW_BLOCKS);
        // 2400 Baud mit kurzen Paketen: 4166 µs × 144 B = 600 ms → 8, Fenster 7 → 6
        assert_eq!(file_window(Some(4166), 128, 7), 6);
        // 4800 Baud: 2083 µs × 272 B = 567 ms → 8, Fenster 7 → 6
        assert_eq!(file_window(Some(2083), 256, 7), 6);
        // 2400 Baud: 4166 µs × 272 B = 1134 ms → 4
        assert_eq!(file_window(Some(4166), 256, 7), 4);
    }

    #[test]
    fn peer_reason_strips_control_and_limits() {
        assert_eq!(
            super::peer_reason("Platte\x1b[2J voll\r\n\x07"),
            "Platte[2J voll"
        );
        let long = "ä".repeat(200);
        let r = super::peer_reason(&long);
        assert!(r.len() <= 250 && r.chars().all(|c| c == 'ä'), "{}", r.len());
    }
}

#[cfg(test)]
#[path = "file_tests.rs"]
mod tests;
