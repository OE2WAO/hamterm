//! Treiber für ein externes Modem (ARDOP, VARA HF/FM): Befehls- und Datenport über TCP,
//! dazu die PTT von hamterm und auf Wunsch der Start des Modemprogramms (es
//! läuft, solange der Port läuft).
//!
//! Bei Fehler oder Abbruch einer der beiden Verbindungen meldet der Port
//! `PortEvent::Down` und verbindet selbsttätig neu (Abstände wie bei KISS
//! über TCP). Schließen (Sender oder Empfänger verworfen) → `ABORT`, PTT aus.
//!
//! Sicherheit: PTT darf nie an bleiben. Sie geht aus bei Abbruch, beim
//! Schließen, nach [`EXT_MODEM_MAX_TX`], spätestens 3 s nach `DISCONNECTED`
//! und im `Drop` des PTT-Objekts. Die Schleife wartet deshalb nie auf das
//! Modem oder auf den Leser der Ereignisse: Beides läuft über Puffer. Das
//! Schalten selbst (CI-V bis etwa 100 ms) läuft auf einem Thread für
//! blockierende Aufrufe; die Schleife wartet darauf, damit die Reihenfolge
//! bleibt, hält aber die übrigen Tasks der Laufzeit nicht an.
//!
//! Aufträge laufen über eine unbegrenzte Schlange: Steuerbefehle (`Abort`)
//! dürfen nie verloren gehen. Den Speicher begrenzt `DATA_MAX`.

use std::collections::VecDeque;
use std::future::Future;
use std::io;
use std::sync::Arc;
use std::time::Duration;

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::process::Child;
use tokio::sync::mpsc;
use tokio::time::Instant;

use super::launch::ensure_running;
#[cfg(unix)]
use super::launch::signal_group;
use super::proto::{CtrlReader, DataIn, Proto};
use super::{ExtModemCmd, ExtModemEvent, ExtModemType};
use crate::axudp::{PortError, PortEvent, PortId};
use crate::kiss_tcp::{CONNECT_TIMEOUT, RECONNECT_MAX, RECONNECT_MIN};
use crate::soundcard::{cm108_open_error, open_ptt, Ptt, PttConfig, PttKind, PttOpener};

/// Höchstsendezeit: Danach schaltet hamterm die PTT aus.
pub const EXT_MODEM_MAX_TX: Duration = Duration::from_secs(30);
/// Frist, bis ein gestartetes Modemprogramm am Befehlsport antworten muss.
const PROGRAM_WAIT: Duration = Duration::from_secs(15);
/// Frist für die letzten Befehle beim Schließen.
const CLOSE_TIMEOUT: Duration = Duration::from_secs(1);
/// So lange wartet ein selbst gestartetes Modem beim Schließen höchstens auf
/// `DISCONNECTED` (Verbindung) bzw. `PTT FALSE` (es sendet noch).
const QUIET_WAIT: Duration = Duration::from_secs(1);
const QUIET_WAIT_SENDING: Duration = Duration::from_secs(2);
/// Höchstdauer des Schließens der Verbindung zum Modem (Befehle schreiben,
/// auf Ruhe warten, Verbindung beenden).
const CLOSE_TOTAL: Duration = Duration::from_millis(3_500);
/// So lange darf sich ein selbst gestartetes Modem danach selbst beenden
/// (unter Unix nach `SIGTERM`), bevor hamterm es hart beendet. Tastet es
/// selbst, bliebe der Sender sonst womöglich an.
const PROGRAM_GRACE: Duration = Duration::from_secs(1);
/// Höchstdauer, bis der Port-Task nach dem Schließen endet (ohne das
/// Schalten der PTT): Verbindung beenden, dann das Programm.
pub const EXT_MODEM_CLOSE_MAX: Duration =
    Duration::from_millis(CLOSE_TOTAL.as_millis() as u64 + PROGRAM_GRACE.as_millis() as u64);
/// Schaltet das Modem nach `DISCONNECTED` die PTT nicht binnen dieser Frist
/// aus, tut es hamterm.
const DISC_PTT_WAIT: Duration = Duration::from_secs(3);
/// So viele Ereignisse dürfen warten, bevor nicht weiter gelesen wird.
const QUEUE_MAX: usize = 64;
/// Bis hierher wird trotz voller Ereignis-Schlange noch der Befehlsport
/// gelesen, damit `PTT FALSE` nicht liegen bleibt.
const CTRL_QUEUE_MAX: usize = 4 * QUEUE_MAX;
/// So viel darf auf den Befehlsport warten, bevor die Verbindung als tot gilt.
const CTRL_MAX: usize = 64 * 1024;
/// Ebenso für den Datenport. Aufträge werden immer angenommen, damit
/// Steuerbefehle nie hinter Daten hängen; diese Grenze hält den Speicher.
const DATA_MAX: usize = 16 << 20;

/// Einstellungen eines Modemports.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExtModemConfig {
    pub id: PortId,
    pub name: String,
    pub modem: ExtModemType,
    pub host: String,
    /// Befehlsport; der Datenport ist der nächste.
    pub port: u16,
    /// Eigene Rufzeichen, das Hauptrufzeichen zuerst.
    pub calls: Vec<String>,
    pub bandwidth: u32,
    /// Verbindungsversuche.
    pub attempts: u8,
    /// Eingehende Rufe annehmen.
    pub listen: bool,
    pub ptt: PttConfig,
    /// Modemprogramm, das hamterm startet; leer: keines.
    pub program: String,
    pub args: String,
}

/// Verbindung zum Treiber.
pub struct ExtModemHandle {
    pub id: PortId,
    /// Unbegrenzt: Kein Auftrag geht verloren.
    pub tx: mpsc::UnboundedSender<ExtModemCmd>,
    pub rx: mpsc::Receiver<PortEvent>,
}

/// Zeiten des Treibers; nur für Tests von den Vorgaben abweichend.
#[doc(hidden)]
#[derive(Clone, Copy, Debug)]
pub struct ExtModemTiming {
    pub reconnect_min: Duration,
    pub reconnect_max: Duration,
    pub connect_timeout: Duration,
    pub max_tx: Duration,
    /// So lange darf ein gestartetes Modemprogramm bis zum ersten Antworten
    /// brauchen.
    pub program_wait: Duration,
    /// Frist für `PTT FALSE` nach `DISCONNECTED`.
    pub disc_ptt: Duration,
}

impl Default for ExtModemTiming {
    fn default() -> Self {
        Self {
            reconnect_min: RECONNECT_MIN,
            reconnect_max: RECONNECT_MAX,
            connect_timeout: CONNECT_TIMEOUT,
            max_tx: EXT_MODEM_MAX_TX,
            program_wait: PROGRAM_WAIT,
            disc_ptt: DISC_PTT_WAIT,
        }
    }
}

/// Startet den Port-Task. Er endet, wenn der Sender (`tx`) oder der
/// Ereignis-Empfänger (`rx`) verworfen wird.
///
/// Die TCP-Schnittstelle des Modems kennt keine Authentifizierung.
pub async fn spawn_ext_modem(cfg: ExtModemConfig) -> ExtModemHandle {
    let ptt = cfg.ptt.clone();
    spawn_ext_modem_with(
        cfg,
        ExtModemTiming::default(),
        Box::new(move || open_ptt(&ptt)),
    )
    .await
}

/// Wie [`spawn_ext_modem`], mit eigenen Zeiten und eigener PTT (für Tests).
#[doc(hidden)]
pub async fn spawn_ext_modem_with(
    cfg: ExtModemConfig,
    timing: ExtModemTiming,
    ptt_open: PttOpener,
) -> ExtModemHandle {
    let (tx, cmds) = mpsc::unbounded_channel();
    let (ev, rx) = mpsc::channel(64);
    let id = cfg.id;
    let driver = Driver {
        proto: Proto::of(cfg.modem),
        cfg,
        timing,
        cmds,
        ev,
        queue: VecDeque::new(),
        ptt: None,
        lost_session: false,
        session: 0,
        child: None,
        started: false,
        was_up: false,
    };
    tokio::spawn(driver.run(ptt_open));
    ExtModemHandle { id, tx, rx }
}

/// Der Port soll enden.
struct End;

/// Warum eine Verbindung endet.
enum Session {
    End,
    Lost(String),
}

struct Driver {
    cfg: ExtModemConfig,
    proto: Proto,
    timing: ExtModemTiming,
    cmds: mpsc::UnboundedReceiver<ExtModemCmd>,
    ev: mpsc::Sender<PortEvent>,
    /// Noch nicht abgenommene Ereignisse.
    queue: VecDeque<PortEvent>,
    ptt: Option<Box<dyn Ptt>>,
    /// Eine Verbindung ging verloren: vor der nächsten Init-Folge `ABORT`.
    lost_session: bool,
    /// Nummer der letzten Verbindung; zählt über Neuverbindungen weiter.
    session: u64,
    /// Selbst gestartetes Modemprogramm.
    child: Option<Child>,
    /// hamterm hat das Programm schon einmal gestartet.
    started: bool,
    /// Das Modem war schon verbunden.
    was_up: bool,
}

/// Zustand einer Verbindung zum Modem.
struct Link {
    proto: Proto,
    /// Leser des Befehlsports; vermerkt jede geschriebene Befehlszeile.
    reader: CtrlReader,
    /// Noch zu schreibende Bytes für den Befehlsport.
    ctrl_out: Vec<u8>,
    /// Noch zu schreibende Rahmen für den Datenport.
    data_out: VecDeque<Vec<u8>>,
    /// Vom ersten Rahmen schon geschrieben.
    data_written: usize,
    /// Ungeschriebene Bytes in `data_out`.
    data_len: usize,
    connected: bool,
    /// Gegenstelle der laufenden Verbindung.
    peer: String,
    /// `Connect` hat `MYCALL` überschrieben.
    mycall_changed: bool,
    /// Zuletzt gemeldete beendete Verbindung, deren Daten verworfen wurden.
    stale_reported: Option<u64>,
    /// Das Modem sendet (laut `PTT`) und hamterm hat getastet bzw. meldet es.
    transmitting: bool,
    /// Ende der Höchstsendezeit.
    ptt_deadline: Option<Instant>,
    /// Höchstsendezeit erreicht: erst nach `PTT FALSE` wieder tasten.
    ptt_blocked: bool,
    /// Nach `DISCONNECTED` mit eigener PTT an: bis dahin `PTT FALSE`.
    disc_ptt_deadline: Option<Instant>,
}

impl Link {
    fn new(proto: Proto, reader: CtrlReader) -> Self {
        Self {
            proto,
            reader,
            ctrl_out: Vec::new(),
            data_out: VecDeque::new(),
            data_written: 0,
            data_len: 0,
            connected: false,
            peer: String::new(),
            mycall_changed: false,
            stale_reported: None,
            transmitting: false,
            ptt_deadline: None,
            ptt_blocked: false,
            disc_ptt_deadline: None,
        }
    }

    /// Stellt Befehlszeilen (ohne `\r`) zum Schreiben an.
    fn lines<S: AsRef<str>>(&mut self, lines: &[S]) {
        for line in lines {
            let line = line.as_ref();
            self.reader.sent(line);
            self.ctrl_out.extend_from_slice(line.as_bytes());
            self.ctrl_out.push(b'\r');
        }
    }

    /// Deutet Bytes vom Befehlsport; was der Leser selbst senden will, wird
    /// gleich angestellt.
    fn read_ctrl(&mut self, bytes: &[u8]) -> Vec<ExtModemEvent> {
        let events = self.reader.push(bytes);
        let outbox = self.reader.take_outbox();
        self.lines(&outbox);
        events
    }

    /// Verwirft wartende Daten; ein angefangener Rahmen geht noch zu Ende.
    /// Bei VARA (rohe Bytes ohne Rahmen) fällt auch der angefangene Block
    /// weg: Sein Rest ginge sonst an die nächste Gegenstelle.
    fn discard_data(&mut self) {
        let framed = self.proto == Proto::Ardop;
        if !framed {
            self.data_written = 0;
        }
        self.data_out
            .truncate(usize::from(framed && self.data_written > 0));
        self.data_len = self
            .data_out
            .front()
            .map_or(0, |f| f.len() - self.data_written);
    }

    /// Die Verbindung ist zu Ende: Nichts davon darf an die nächste
    /// Gegenstelle gehen, auch nicht aus dem Sendepuffer des Modems.
    fn end_data(&mut self) {
        self.discard_data();
        self.lines(self.proto.end_lines());
    }

    fn data_sent(&mut self, n: usize) {
        self.data_written += n;
        self.data_len -= n;
        if self
            .data_out
            .front()
            .is_some_and(|f| self.data_written >= f.len())
        {
            self.data_out.pop_front();
            self.data_written = 0;
        }
    }
}

/// Liest den Befehlsport, bis das Modem nicht mehr sendet (`sending`) bzw.
/// die Verbindung als getrennt meldet.
async fn modem_quiet(ctrl: &mut TcpStream, lines: &mut CtrlReader, sending: bool) {
    // Die Verbindung wird geschlossen: Zeilen aus `take_outbox` gehen nicht mehr hinaus.
    let mut buf = [0u8; 1024];
    while let Ok(n @ 1..) = ctrl.read(&mut buf).await {
        let quiet = lines.push(&buf[..n]).iter().any(|e| match e {
            ExtModemEvent::Ptt(false) => sending,
            ExtModemEvent::Disconnected => !sending,
            _ => false,
        });
        if quiet {
            return;
        }
    }
}

async fn sleep_to(deadline: Option<Instant>) {
    match deadline {
        Some(t) => tokio::time::sleep_until(t).await,
        None => std::future::pending().await,
    }
}

impl Driver {
    async fn run(mut self, ptt_open: PttOpener) {
        self.serve(ptt_open).await;
        // Erst nach den letzten Befehlen beenden und abholen.
        if let Some(mut child) = self.child.take() {
            let deadline = Instant::now() + PROGRAM_GRACE;
            // Unter Unix zuerst höflich: Das Programm gibt seine PTT frei. Das
            // Signal geht an die ganze Gruppe (`wine` samt VARA).
            #[cfg(unix)]
            let group = child.id();
            #[cfg(unix)]
            if let Some(pgid) = group {
                signal_group(pgid, "TERM");
            }
            let ended = tokio::time::timeout_at(deadline, child.wait())
                .await
                .is_ok();
            // Die Enkel haben dieselbe Frist, auch wenn das Kind schon weg ist.
            #[cfg(unix)]
            if let Some(pgid) = group {
                let mut alive = signal_group(pgid, "0");
                while alive && Instant::now() < deadline {
                    tokio::time::sleep(Duration::from_millis(50)).await;
                    alive = signal_group(pgid, "0");
                }
                // Nie an eine leere Gruppe: Die Nummer kann neu vergeben sein.
                if alive || !ended {
                    signal_group(pgid, "KILL");
                }
            }
            if !ended {
                let _ = child.kill().await;
            }
        }
    }

    async fn serve(&mut self, ptt_open: PttOpener) {
        if let Err(e) = self.init_lines() {
            return self.fail(e).await;
        }
        let Some(data_port) = self.cfg.port.checked_add(1) else {
            let text = format!("Port {} ohne Datenport", self.cfg.port);
            return self.fail(text).await;
        };
        let surplus = self.proto.dropped_calls(&self.cfg.calls);
        if !surplus.is_empty() {
            let text = format!(
                "Weitere Rufzeichen nicht beim Modem angemeldet: {}",
                surplus.join(", ")
            );
            self.event(ExtModemEvent::Info(text));
        }
        let mut delay = self.timing.reconnect_min;
        let mut last_ptt_error = None;
        loop {
            let reason = match self.open_ptt(&ptt_open) {
                Err(text) => {
                    if last_ptt_error.as_ref() != Some(&text) {
                        last_ptt_error = Some(text.clone());
                        self.queue
                            .push_back(PortEvent::Error(PortError::Device(text.clone())));
                    }
                    text
                }
                Ok(()) => {
                    last_ptt_error = None;
                    match self.start_program().await {
                        Err(End) => return,
                        // Beim ersten Mal liegt es an den Einstellungen.
                        Ok(Err(text)) if !self.started && !self.was_up => {
                            return self.fail(text).await
                        }
                        // Später wie ein Verbindungsfehler: neu versuchen.
                        Ok(Err(text)) => text,
                        Ok(Ok(())) => match self.connect(data_port).await {
                            Err(End) => return,
                            Ok(Err(reason)) => reason,
                            Ok(Ok((ctrl, data))) => {
                                self.was_up = true;
                                let since = Instant::now();
                                let reason = match self.session(ctrl, data).await {
                                    Session::End => return,
                                    Session::Lost(reason) => reason,
                                };
                                // Nur eine Verbindung, die eine Weile hielt,
                                // setzt den Abstand zurück: Ein Programm, das
                                // gleich wieder abstürzt, startet sonst im
                                // Sekundentakt neu.
                                if since.elapsed() >= self.timing.reconnect_max {
                                    delay = self.timing.reconnect_min;
                                }
                                reason
                            }
                        },
                    }
                }
            };
            self.queue.push_back(PortEvent::Down { reason });
            if self.idle(tokio::time::sleep(delay)).await.is_err() {
                return;
            }
            delay = (delay * 2).min(self.timing.reconnect_max);
        }
    }

    /// Dauerhafter Fehler: melden und enden.
    async fn fail(&mut self, text: String) {
        self.queue
            .push_back(PortEvent::Error(PortError::Modem(text)));
        while let Some(e) = self.queue.pop_front() {
            if self.ev.send(e).await.is_err() {
                return;
            }
        }
    }

    fn init_lines(&self) -> Result<Vec<String>, String> {
        self.proto.init_lines(&self.cfg)
    }

    /// Öffnet die PTT, falls nötig, und schaltet sie aus. Sie bleibt über
    /// Neuverbindungen offen, weil das Öffnen RTS/DTR kurz setzen kann.
    fn open_ptt(&mut self, open: &PttOpener) -> Result<(), String> {
        if self.cfg.ptt.kind == PttKind::None || self.ptt.is_some() {
            return Ok(());
        }
        let cfg = &self.cfg.ptt;
        let mut ptt = open().map_err(|e| {
            if cfg.kind == PttKind::Cm108 {
                cm108_open_error(&e, cfg!(unix))
            } else {
                match crate::kiss_serial::open_error(&cfg.device, &e, cfg!(unix)) {
                    PortError::Device(t) => format!("PTT: {t}"),
                    other => format!("PTT: {other:?}"),
                }
            }
        })?;
        ptt.set(false)
            .map_err(|e| format!("PTT an {} lässt sich nicht schalten: {e}", cfg.label()))?;
        self.ptt = Some(ptt);
        Ok(())
    }

    /// Wartet ohne Verbindung auf `fut`; Aufträge werden dabei beantwortet
    /// bzw. verworfen, Ereignisse weitergegeben.
    async fn idle<F: Future>(&mut self, fut: F) -> Result<F::Output, End> {
        tokio::pin!(fut);
        let ev = self.ev.clone();
        loop {
            tokio::select! {
                r = &mut fut => return Ok(r),
                _ = ev.closed() => return Err(End),
                permit = ev.reserve(), if !self.queue.is_empty() => {
                    let Ok(permit) = permit else { return Err(End) };
                    if let Some(e) = self.queue.pop_front() {
                        permit.send(e);
                    }
                }
                cmd = self.cmds.recv() => match cmd {
                    None => return Err(End),
                    Some(ExtModemCmd::Listen(listen)) => self.cfg.listen = listen,
                    // Sonst wartete die Sitzung bis zu ihrer Frist.
                    Some(ExtModemCmd::Connect { .. }) => {
                        self.event(ExtModemEvent::Fault(
                            "Modem nicht verbunden: Verbindungsaufbau verworfen".into(),
                        ));
                        self.event(ExtModemEvent::Disconnected);
                    }
                    Some(_) => {}
                },
            }
        }
    }

    /// Startet das Modemprogramm, wenn hamterm keines (mehr) laufen hat und
    /// der Befehlsport nicht antwortet. `Ok(Err)`: Der Start ist gescheitert.
    async fn start_program(&mut self) -> Result<Result<(), String>, End> {
        if let Some(child) = self.child.as_mut() {
            if matches!(child.try_wait(), Ok(None)) {
                return Ok(Ok(()));
            }
            self.child = None;
        }
        let cfg = self.cfg.clone();
        let wait = self.timing.program_wait;
        let start = async move { ensure_running(&cfg, wait).await };
        Ok(match self.idle(start).await? {
            Ok(Some(child)) => {
                self.child = Some(child);
                if std::mem::replace(&mut self.started, true) {
                    self.event(ExtModemEvent::Info(
                        "Modemprogramm beendet, neu gestartet".into(),
                    ));
                }
                Ok(())
            }
            Ok(None) => Ok(()),
            Err(e) => Err(e.to_string()),
        })
    }

    /// Baut erst den Befehls-, dann den Datenport auf.
    async fn connect(
        &mut self,
        data_port: u16,
    ) -> Result<Result<(TcpStream, TcpStream), String>, End> {
        let host: Arc<str> = self.cfg.host.as_str().into();
        let port = self.cfg.port;
        let target = format!("{host}:{port}");
        let limit = self.timing.connect_timeout;
        let both = async move {
            let ctrl = TcpStream::connect((&*host, port)).await?;
            let data = TcpStream::connect((&*host, data_port)).await?;
            let _ = ctrl.set_nodelay(true);
            let _ = data.set_nodelay(true);
            Ok::<_, io::Error>((ctrl, data))
        };
        Ok(match self.idle(tokio::time::timeout(limit, both)).await? {
            Ok(Ok(streams)) => Ok(streams),
            Ok(Err(e)) => Err(format!("Verbindung zum Modem {target} fehlgeschlagen: {e}")),
            Err(_) => Err(format!(
                "keine Antwort vom Modem {target} innerhalb von {} s",
                limit.as_secs_f32()
            )),
        })
    }

    fn event(&mut self, e: ExtModemEvent) {
        self.queue.push_back(PortEvent::ExtModem(e));
    }

    /// Betreibt eine aufgebaute Verbindung. Bei Rückkehr ist die PTT aus.
    async fn session(&mut self, mut ctrl: TcpStream, mut data: TcpStream) -> Session {
        let (reader, data_in) = self.proto.readers(&self.cfg.calls);
        let mut link = Link::new(self.proto, reader);
        // Das Modem führt die verlorene Verbindung womöglich noch.
        if std::mem::take(&mut self.lost_session) {
            link.lines(self.proto.abort_lines());
        }
        match self.init_lines() {
            Ok(lines) => link.lines(&lines),
            Err(e) => return Session::Lost(e),
        }
        self.queue.push_back(PortEvent::Up);
        let end = self
            .exchange(&mut link, data_in, &mut ctrl, &mut data)
            .await;
        // PTT aus – vor allem anderen.
        let off = self.ptt_set(false).await;
        if link.transmitting {
            self.queue.push_back(PortEvent::Transmit(false));
        }
        let lost = matches!(end, Session::Lost(_));
        self.lost_session = lost;
        // Beim Schließen immer, nach Verlust nur mit laufender Verbindung.
        if !lost || link.connected {
            let total = Instant::now() + CLOSE_TOTAL;
            let step = |limit: Duration| (Instant::now() + limit).min(total);
            link.lines(&["ABORT"]);
            if link.connected {
                link.end_data();
            }
            let write = ctrl.write_all(&link.ctrl_out);
            let _ = tokio::time::timeout_at(step(CLOSE_TIMEOUT), write).await;
            // Ein eigenes Programm wird gleich beendet: erst ausreden lassen,
            // ein sendendes etwas länger.
            if !lost && self.child.is_some() && (link.connected || link.transmitting) {
                let wait = match link.transmitting {
                    true => QUIET_WAIT_SENDING,
                    false => QUIET_WAIT,
                };
                let quiet = modem_quiet(&mut ctrl, &mut link.reader, link.transmitting);
                let _ = tokio::time::timeout_at(step(wait), quiet).await;
            }
            let _ = tokio::time::timeout_at(step(CLOSE_TIMEOUT), ctrl.shutdown()).await;
        }
        // Kein `Disconnected` nach Verlust: Das Modem hat nicht getrennt. Die
        // Engine beendet die Sitzung auf das folgende `Down` hin (Verbindung
        // zum Modem verloren).
        if off.is_err() {
            // Neu öffnen; das `Drop` versucht noch einmal auszuschalten.
            self.ptt = None;
        }
        end
    }

    async fn exchange(
        &mut self,
        link: &mut Link,
        mut frames: DataIn,
        ctrl: &mut TcpStream,
        data: &mut TcpStream,
    ) -> Session {
        let (mut ctrl_r, mut ctrl_w) = ctrl.split();
        let (mut data_r, mut data_w) = data.split();
        let mut ctrl_buf = vec![0u8; 1024];
        let mut data_buf = vec![0u8; 4096];
        let ev = self.ev.clone();
        loop {
            if link.ctrl_out.len() > CTRL_MAX {
                return Session::Lost("Modem nimmt keine Befehle an".into());
            }
            if link.data_len > DATA_MAX {
                return Session::Lost("Modem nimmt keine Daten an".into());
            }
            let data_frame = link
                .data_out
                .front()
                .map_or(&[][..], |f| &f[link.data_written..]);
            // Reihenfolge: PTT zuerst (Frist, Meldungen des Modems), dann
            // Schreiben, zuletzt Aufträge – so verhungert nichts davon.
            let events = tokio::select! {
                biased;
                _ = ev.closed() => return Session::End,
                _ = sleep_to(link.ptt_deadline) => {
                    if let Err(reason) = self.ptt_timeout(link).await {
                        return Session::Lost(reason);
                    }
                    continue;
                }
                _ = sleep_to(link.disc_ptt_deadline) => {
                    if let Err(reason) = self.ptt_after_disconnect(link).await {
                        return Session::Lost(reason);
                    }
                    continue;
                }
                permit = ev.reserve(), if !self.queue.is_empty() => {
                    let Ok(permit) = permit else { return Session::End };
                    if let Some(e) = self.queue.pop_front() {
                        permit.send(e);
                    }
                    continue;
                }
                n = ctrl_r.read(&mut ctrl_buf), if self.queue.len() < CTRL_QUEUE_MAX => match n {
                    Ok(0) => return Session::Lost("Befehlsport vom Modem beendet".into()),
                    Ok(n) => link.read_ctrl(&ctrl_buf[..n]),
                    Err(e) => return Session::Lost(format!("Lesefehler: {e}")),
                },
                n = data_r.read(&mut data_buf), if self.queue.len() < QUEUE_MAX => match n {
                    Ok(0) => return Session::Lost("Datenport vom Modem beendet".into()),
                    Ok(n) => frames.push(&data_buf[..n]),
                    Err(e) => return Session::Lost(format!("Lesefehler: {e}")),
                },
                // `write` darf abgebrochen werden, ohne Bytes zu verlieren.
                n = ctrl_w.write(&link.ctrl_out), if !link.ctrl_out.is_empty() => {
                    match n {
                        Ok(n) => drop(link.ctrl_out.drain(..n)),
                        Err(e) => return Session::Lost(format!("Schreibfehler: {e}")),
                    }
                    continue;
                }
                n = data_w.write(data_frame), if !data_frame.is_empty() => {
                    match n {
                        Ok(n) => link.data_sent(n),
                        Err(e) => return Session::Lost(format!("Schreibfehler: {e}")),
                    }
                    continue;
                }
                cmd = self.cmds.recv() => {
                    let Some(cmd) = cmd else { return Session::End };
                    self.command(link, cmd);
                    continue;
                }
            };
            for event in events {
                if let Err(reason) = self.modem_event(link, event).await {
                    return Session::Lost(reason);
                }
            }
        }
    }

    fn command(&mut self, link: &mut Link, cmd: ExtModemCmd) {
        match &cmd {
            ExtModemCmd::Data { session, bytes } => {
                if !link.connected || *session != self.session {
                    if link.stale_reported.replace(*session) != Some(*session) {
                        self.event(ExtModemEvent::Info(
                            "Daten einer beendeten Verbindung verworfen".into(),
                        ));
                    }
                    return;
                }
                for frame in self.proto.encode_data(bytes) {
                    link.data_len += frame.len();
                    link.data_out.push_back(frame);
                }
                return;
            }
            // Gilt auch für die nächste Verbindung.
            ExtModemCmd::Listen(listen) => self.cfg.listen = *listen,
            _ => {}
        }
        match self.proto.cmd_lines(&cmd, self.cfg.attempts) {
            Ok(lines) => {
                link.lines(&lines);
                match cmd {
                    ExtModemCmd::Connect { .. } => {
                        link.mycall_changed = self.proto.sets_mycall_per_call()
                    }
                    ExtModemCmd::Abort => {
                        link.discard_data();
                        self.restore_mycall(link);
                    }
                    ExtModemCmd::Disconnect => self.restore_mycall(link),
                    _ => {}
                }
            }
            Err(e) => self.event(ExtModemEvent::Fault(e)),
        }
    }

    /// `Connect` überschreibt `MYCALL`; gerufen werden soll wieder das
    /// Hauptrufzeichen.
    fn restore_mycall(&self, link: &mut Link) {
        link.mycall_changed = false;
        if !self.proto.sets_mycall_per_call() {
            return;
        }
        if let Some(call) = self.cfg.calls.first() {
            link.lines(&[format!("MYCALL {call}")]);
        }
    }

    /// `Err`: Die PTT lässt sich nicht schalten; die Verbindung endet.
    async fn modem_event(
        &mut self,
        link: &mut Link,
        mut event: ExtModemEvent,
    ) -> Result<(), String> {
        match &mut event {
            ExtModemEvent::Connected {
                remote, session, ..
            } => {
                // Andere Gegenstelle ohne `DISCONNECTED`: Die alte Sitzung
                // ist zu Ende; nichts von ihr darf an die neue gehen.
                let same = link.connected && link.peer.eq_ignore_ascii_case(remote);
                if link.connected && !same {
                    self.event(ExtModemEvent::Disconnected);
                    self.disconnected(link);
                }
                // Eine wiederholte Meldung ist keine neue Verbindung.
                if !same {
                    self.session += 1;
                }
                *session = self.session;
                link.peer = remote.clone();
                link.connected = true;
            }
            ExtModemEvent::Disconnected => self.disconnected(link),
            ExtModemEvent::Ptt(on) => self.ptt_request(link, *on).await?,
            _ => {}
        }
        self.event(event);
        Ok(())
    }

    /// Nur nach echtem Wechsel: Wiederholte Meldungen füllen nichts. Tastet
    /// hamterm noch, muss `PTT FALSE` binnen [`ExtModemTiming::disc_ptt`]
    /// folgen.
    fn disconnected(&mut self, link: &mut Link) {
        let was_connected = std::mem::take(&mut link.connected);
        if was_connected {
            link.end_data();
        }
        if was_connected || link.mycall_changed {
            self.restore_mycall(link);
        }
        if self.ptt.is_some() && link.transmitting && link.disc_ptt_deadline.is_none() {
            link.disc_ptt_deadline = Some(Instant::now() + self.timing.disc_ptt);
        }
    }

    async fn ptt_request(&mut self, link: &mut Link, on: bool) -> Result<(), String> {
        if !on {
            link.disc_ptt_deadline = None;
        }
        if on && link.ptt_blocked {
            return Ok(());
        }
        link.ptt_blocked = false;
        if self.ptt.is_some() {
            if let Err(e) = self.ptt_set(on).await {
                return Err(self.ptt_error(e));
            }
            // Ein wiederholtes `TRUE` verlängert die Frist nicht.
            link.ptt_deadline = match on {
                true => link
                    .ptt_deadline
                    .or_else(|| Some(Instant::now() + self.timing.max_tx)),
                false => None,
            };
        }
        link.transmitting = on;
        self.queue.push_back(PortEvent::Transmit(on));
        Ok(())
    }

    async fn ptt_timeout(&mut self, link: &mut Link) -> Result<(), String> {
        link.ptt_deadline = None;
        link.disc_ptt_deadline = None;
        link.ptt_blocked = true;
        link.transmitting = false;
        let off = self.ptt_set(false).await;
        self.queue.push_back(PortEvent::Transmit(false));
        self.event(ExtModemEvent::Fault("PTT nach 30 s abgeschaltet".into()));
        off.map_err(|e| self.ptt_error(e))
    }

    /// Kein `PTT FALSE` nach `DISCONNECTED`: hamterm schaltet selbst aus und
    /// tastet wie nach der Höchstsendezeit erst nach `PTT FALSE` wieder.
    async fn ptt_after_disconnect(&mut self, link: &mut Link) -> Result<(), String> {
        link.disc_ptt_deadline = None;
        link.ptt_deadline = None;
        link.ptt_blocked = true;
        link.transmitting = false;
        let off = self.ptt_set(false).await;
        self.queue.push_back(PortEvent::Transmit(false));
        self.event(ExtModemEvent::Info(
            "PTT nach Verbindungsende abgeschaltet".into(),
        ));
        off.map_err(|e| self.ptt_error(e))
    }

    fn ptt_error(&self, e: io::Error) -> String {
        format!(
            "PTT an {} lässt sich nicht schalten: {e}",
            self.cfg.ptt.label()
        )
    }

    /// Schaltet die eigene PTT (falls vorhanden) auf einem Thread für
    /// blockierende Aufrufe und wartet darauf. Geht dabei etwas schief, ist
    /// das PTT-Objekt weg (sein `Drop` schaltet aus) und wird neu geöffnet.
    async fn ptt_set(&mut self, on: bool) -> io::Result<()> {
        let Some(mut ptt) = self.ptt.take() else {
            return Ok(());
        };
        let switch = tokio::task::spawn_blocking(move || {
            let r = ptt.set(on);
            (ptt, r)
        });
        match switch.await {
            Ok((ptt, r)) => {
                self.ptt = Some(ptt);
                r
            }
            Err(e) => Err(io::Error::other(e.to_string())),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::ardop;
    use super::*;
    use crate::soundcard::PttKind;
    use std::sync::Mutex;
    use tokio::net::{TcpListener, TcpSocket};
    use tokio::time::timeout;

    const WAIT: Duration = Duration::from_secs(5);

    #[derive(Clone, Default)]
    struct FakePtt {
        log: Arc<Mutex<Vec<bool>>>,
        opened: Arc<Mutex<u32>>,
        /// So lange blockiert jedes Schalten (wie CI-V).
        delay: Duration,
    }

    impl Ptt for FakePtt {
        fn set(&mut self, on: bool) -> io::Result<()> {
            std::thread::sleep(self.delay);
            self.log.lock().unwrap().push(on);
            Ok(())
        }
    }

    impl FakePtt {
        fn opener(&self) -> PttOpener {
            let me = self.clone();
            Box::new(move || {
                *me.opened.lock().unwrap() += 1;
                Ok(Box::new(me.clone()) as Box<dyn Ptt>)
            })
        }
        fn log(&self) -> Vec<bool> {
            self.log.lock().unwrap().clone()
        }
        fn clear(&self) {
            self.log.lock().unwrap().clear();
        }
    }

    /// Test-TNC: Befehlsport und Datenport = Befehlsport + 1.
    struct Tnc {
        ctrl: TcpListener,
        data: TcpListener,
        port: u16,
    }

    impl Tnc {
        async fn bind() -> Self {
            for _ in 0..100 {
                let ctrl = TcpListener::bind("127.0.0.1:0").await.unwrap();
                let port = ctrl.local_addr().unwrap().port();
                let Some(next) = port.checked_add(1) else {
                    continue;
                };
                if let Ok(data) = TcpListener::bind(("127.0.0.1", next)).await {
                    return Self { ctrl, data, port };
                }
            }
            panic!("kein freies Portpaar");
        }

        /// Schon wieder geschlossene Verbindungen (Probe des Programmstarts,
        /// gescheiterter Verbindungsversuch) zählen nicht.
        async fn accept(&self) -> Conn {
            let ctrl = accept_live(&self.ctrl, "kein Befehlsport-Aufbau").await;
            let data = accept_live(&self.data, "kein Datenport-Aufbau").await;
            Conn { ctrl, data }
        }
    }

    async fn accept_live(listener: &TcpListener, missing: &str) -> TcpStream {
        loop {
            let stream = timeout(WAIT, listener.accept())
                .await
                .expect(missing)
                .unwrap()
                .0;
            let mut byte = [0u8];
            match timeout(Duration::from_millis(20), stream.peek(&mut byte)).await {
                Ok(Ok(0)) | Ok(Err(_)) => {}
                _ => return stream,
            }
        }
    }

    struct Conn {
        ctrl: TcpStream,
        data: TcpStream,
    }

    impl Conn {
        async fn line(&mut self) -> String {
            let mut line = Vec::new();
            loop {
                let b = timeout(WAIT, self.ctrl.read_u8())
                    .await
                    .expect("keine Befehlszeile")
                    .expect("Befehlsport geschlossen");
                if b == b'\r' {
                    return String::from_utf8(line).unwrap();
                }
                line.push(b);
            }
        }
        async fn lines(&mut self, n: usize) -> Vec<String> {
            let mut v = Vec::new();
            for _ in 0..n {
                v.push(self.line().await);
            }
            v
        }
        async fn send(&mut self, text: &str) {
            self.ctrl.write_all(text.as_bytes()).await.unwrap();
        }
    }

    fn cfg(port: u16) -> ExtModemConfig {
        ExtModemConfig {
            id: PortId(3),
            name: "KW".into(),
            modem: ExtModemType::Ardop,
            host: "127.0.0.1".into(),
            port,
            calls: vec!["N0CALL".into(), "N0CALL-7".into()],
            bandwidth: 500,
            attempts: 5,
            listen: false,
            ptt: PttConfig {
                kind: PttKind::Rts,
                device: "TEST".into(),
                ..PttConfig::default()
            },
            program: String::new(),
            args: String::new(),
        }
    }

    fn fast() -> ExtModemTiming {
        ExtModemTiming {
            reconnect_min: Duration::from_millis(50),
            reconnect_max: Duration::from_millis(200),
            // Über der ersten SYN-Wiederholung von Windows (1 s).
            connect_timeout: Duration::from_secs(3),
            max_tx: WAIT * 2,
            program_wait: WAIT,
            disc_ptt: WAIT * 2,
        }
    }

    async fn next(h: &mut ExtModemHandle) -> PortEvent {
        timeout(WAIT, h.rx.recv())
            .await
            .expect("Timeout")
            .expect("Kanal geschlossen")
    }

    fn modem(e: ExtModemEvent) -> PortEvent {
        PortEvent::ExtModem(e)
    }

    /// Verbundener Treiber samt Gegenstelle; Init-Folge und `Up` verbraucht.
    async fn up(timing: ExtModemTiming) -> (Tnc, Conn, ExtModemHandle, FakePtt) {
        let tnc = Tnc::bind().await;
        let ptt = FakePtt::default();
        let mut h = spawn_ext_modem_with(cfg(tnc.port), timing, ptt.opener()).await;
        let mut c = tnc.accept().await;
        c.lines(7).await;
        up_event(&mut h).await;
        ptt.clear();
        (tnc, c, h, ptt)
    }

    #[tokio::test]
    async fn init_then_up() {
        let tnc = Tnc::bind().await;
        let ptt = FakePtt::default();
        let config = cfg(tnc.port);
        let expected = ardop::init_lines(&config.calls, 500, false).unwrap();
        let mut h = spawn_ext_modem_with(config, fast(), ptt.opener()).await;
        let mut c = tnc.accept().await;
        assert_eq!(c.lines(expected.len()).await, expected);
        up_event(&mut h).await;
        assert_eq!(ptt.log(), [false], "PTT nach dem Öffnen aus");
    }

    #[tokio::test]
    async fn connect_data_roundtrip() {
        let (_tnc, mut c, mut h, _ptt) = up(fast()).await;
        let connect = ExtModemCmd::Connect {
            local: "N0CALL-7".into(),
            remote: "N0BOX".into(),
        };
        h.tx.send(connect).unwrap();
        assert_eq!(c.lines(2).await, ["MYCALL N0CALL-7", "ARQCALL N0BOX 5"]);
        c.send("CONNECTED N0BOX 500\r").await;
        assert_eq!(
            next(&mut h).await,
            modem(ExtModemEvent::Connected {
                remote: "N0BOX".into(),
                bandwidth: Some(500),
                session: 1
            })
        );
        c.data.write_all(b"\0\x05ARQhi").await.unwrap();
        assert_eq!(
            next(&mut h).await,
            modem(ExtModemEvent::Data(b"hi".to_vec()))
        );
        h.tx.send(ExtModemCmd::Data {
            session: 1,
            bytes: b"hallo".to_vec(),
        })
        .unwrap();
        let mut buf = [0u8; 7];
        timeout(WAIT, c.data.read_exact(&mut buf))
            .await
            .expect("keine Daten")
            .unwrap();
        assert_eq!(&buf, b"\0\x05hallo");
        // Nach dem Ende gilt wieder das Hauptrufzeichen.
        c.send("DISCONNECTED\r").await;
        assert_eq!(next(&mut h).await, modem(ExtModemEvent::Disconnected));
        assert_eq!(c.lines(2).await, ["PURGEBUFFER", "MYCALL N0CALL"]);
    }

    /// Bricht die Verbindung gleich nach dem Aufbau immer wieder ab, wächst
    /// der Abstand trotzdem bis zum Höchstwert.
    #[tokio::test]
    async fn short_sessions_keep_the_backoff() {
        let (tnc, c, mut h, _ptt) = up(fast()).await;
        drop(c);
        let mut last = Instant::now();
        let mut gaps = Vec::new();
        for _ in 0..4 {
            let c = tnc.accept().await;
            gaps.push(last.elapsed());
            last = Instant::now();
            drop(c);
        }
        while h.rx.try_recv().is_ok() {}
        assert!(gaps[3] >= Duration::from_millis(150), "{gaps:?}");
    }

    #[tokio::test]
    async fn invalid_command_becomes_fault() {
        let (_tnc, mut c, mut h, _ptt) = up(fast()).await;
        let connect = ExtModemCmd::Connect {
            local: "N0CALL".into(),
            remote: "N0BOX\rABORT".into(),
        };
        h.tx.send(connect).unwrap();
        let e = next(&mut h).await;
        assert!(
            matches!(&e, PortEvent::ExtModem(ExtModemEvent::Fault(t)) if t.contains("ungültig")),
            "{e:?}"
        );
        h.tx.send(ExtModemCmd::Listen(true)).unwrap();
        assert_eq!(c.line().await, "LISTEN TRUE");
    }

    #[tokio::test]
    async fn ptt_follows_modem() {
        let (_tnc, mut c, mut h, ptt) = up(fast()).await;
        c.send("PTT TRUE\r").await;
        assert_eq!(next(&mut h).await, PortEvent::Transmit(true));
        assert_eq!(next(&mut h).await, modem(ExtModemEvent::Ptt(true)));
        c.send("PTT FALSE\r").await;
        assert_eq!(next(&mut h).await, PortEvent::Transmit(false));
        assert_eq!(next(&mut h).await, modem(ExtModemEvent::Ptt(false)));
        assert_eq!(ptt.log(), [true, false]);
    }

    #[tokio::test]
    async fn without_ptt_nothing_is_opened() {
        let tnc = Tnc::bind().await;
        let ptt = FakePtt::default();
        let mut config = cfg(tnc.port);
        config.ptt.kind = PttKind::None;
        let timing = ExtModemTiming {
            max_tx: Duration::from_millis(50),
            ..fast()
        };
        let mut h = spawn_ext_modem_with(config, timing, ptt.opener()).await;
        let mut c = tnc.accept().await;
        up_event(&mut h).await;
        c.send("PTT TRUE\r").await;
        assert_eq!(next(&mut h).await, PortEvent::Transmit(true));
        assert_eq!(next(&mut h).await, modem(ExtModemEvent::Ptt(true)));
        // Ohne eigene PTT keine Höchstsendezeit: das Modem tastet selbst.
        assert!(timeout(Duration::from_millis(150), h.rx.recv())
            .await
            .is_err());
        assert_eq!(*ptt.opened.lock().unwrap(), 0);
    }

    #[tokio::test]
    async fn tcp_drop_turns_ptt_off() {
        // Review Focus 1: Abbruch beider Verbindungen bzw. nur des Datenports.
        for data_only in [false, true] {
            let (tnc, mut c, mut h, ptt) = up(fast()).await;
            c.send("CONNECTED N0BOX 500\rPTT TRUE\r").await;
            for _ in 0..3 {
                next(&mut h).await;
            }
            assert_eq!(ptt.log(), [true]);
            let kept = if data_only {
                drop(c.data);
                // Das Modem darf die Verbindung nicht weiterführen.
                let mut abort = [0u8; 18];
                timeout(WAIT, c.ctrl.read_exact(&mut abort))
                    .await
                    .expect("kein ABORT")
                    .unwrap();
                assert_eq!(&abort, b"ABORT\rPURGEBUFFER\r");
                Some(c.ctrl)
            } else {
                drop(c);
                None
            };
            assert_eq!(next(&mut h).await, PortEvent::Transmit(false));
            // Verlust mitten in der Verbindung: kein `Disconnected`, nur `Down`.
            let e = next(&mut h).await;
            assert!(matches!(e, PortEvent::Down { .. }), "{e:?}");
            assert_eq!(ptt.log().last(), Some(&false));
            let mut again = tnc.accept().await;
            assert_eq!(again.lines(3).await, ["ABORT", "PURGEBUFFER", "INITIALIZE"]);
            up_event(&mut h).await;
            drop(kept);
        }
    }

    #[tokio::test]
    async fn ptt_watchdog() {
        let timing = ExtModemTiming {
            max_tx: Duration::from_millis(200),
            ..fast()
        };
        let (_tnc, mut c, mut h, ptt) = up(timing).await;
        c.send("PTT TRUE\r").await;
        assert_eq!(next(&mut h).await, PortEvent::Transmit(true));
        assert_eq!(next(&mut h).await, modem(ExtModemEvent::Ptt(true)));
        assert_eq!(next(&mut h).await, PortEvent::Transmit(false));
        assert_eq!(
            next(&mut h).await,
            modem(ExtModemEvent::Fault("PTT nach 30 s abgeschaltet".into()))
        );
        assert_eq!(ptt.log(), [true, false]);
        // Erneutes TRUE ohne FALSE tastet nicht wieder; nach FALSE schon.
        c.send("PTT TRUE\r").await;
        assert_eq!(next(&mut h).await, modem(ExtModemEvent::Ptt(true)));
        assert_eq!(ptt.log(), [true, false]);
        c.send("PTT FALSE\rPTT TRUE\r").await;
        for _ in 0..4 {
            next(&mut h).await;
        }
        assert_eq!(ptt.log(), [true, false, false, true]);
    }

    #[tokio::test]
    async fn full_event_channel_never_keeps_ptt_on() {
        let timing = ExtModemTiming {
            max_tx: Duration::from_millis(200),
            ..fast()
        };
        let (_tnc, mut c, h, ptt) = up(timing).await;
        c.send("PTT TRUE\r").await;
        c.send(&"BUFFER 1\r".repeat(2000)).await;
        timeout(WAIT, async {
            while ptt.log() != [true, false] {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        })
        .await
        .expect("PTT bleibt an, wenn niemand die Ereignisse liest");
        drop(h);
    }

    #[tokio::test]
    async fn much_data_at_once_is_not_a_stalled_modem() {
        let (_tnc, mut c, mut h, _ptt) = up(fast()).await;
        connected(&mut c, &mut h).await;
        const BLOCK: usize = 60_000;
        const BLOCKS: usize = 40;
        let tx = h.tx.clone();
        tokio::spawn(async move {
            for _ in 0..BLOCKS {
                tx.send(ExtModemCmd::Data {
                    session: 1,
                    bytes: vec![7; BLOCK],
                })
                .unwrap();
            }
        });
        let mut buf = vec![0u8; BLOCKS * (BLOCK + 2)];
        timeout(WAIT, c.data.read_exact(&mut buf))
            .await
            .expect("Daten fehlen")
            .unwrap();
        drop(h);
    }

    /// Wartet, bis die Test-PTT genau `expected` aufgezeichnet hat.
    async fn ptt_reaches(ptt: &FakePtt, expected: &[bool], limit: Duration) {
        timeout(limit, async {
            while ptt.log() != expected {
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        })
        .await
        .unwrap_or_else(|_| panic!("PTT {:?} statt {expected:?}", ptt.log()));
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn ptt_false_is_not_starved_by_data_flow() {
        let (_tnc, mut c, mut h, ptt) = up(fast()).await;
        connected(&mut c, &mut h).await;
        tokio::spawn(async move { while h.rx.recv().await.is_some() {} });
        c.send("PTT TRUE\r").await;
        ptt_reaches(&ptt, &[true], WAIT).await;
        let mut data = c.data;
        tokio::spawn(async move {
            let mut buf = vec![0u8; 65536];
            while data.read(&mut buf).await.is_ok_and(|n| n > 0) {}
        });
        for _ in 0..3 {
            let tx = h.tx.clone();
            // Schübe mit kurzer Pause: Die Schlange ist unbegrenzt.
            tokio::spawn(async move {
                'send: loop {
                    for _ in 0..100 {
                        let data = ExtModemCmd::Data {
                            session: 1,
                            bytes: vec![7; 16],
                        };
                        if tx.send(data).is_err() {
                            break 'send;
                        }
                    }
                    tokio::time::sleep(Duration::from_millis(1)).await;
                }
            });
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
        c.ctrl.write_all(b"PTT FALSE\r").await.unwrap();
        ptt_reaches(&ptt, &[true, false], Duration::from_millis(500)).await;
    }

    async fn connected(c: &mut Conn, h: &mut ExtModemHandle) {
        c.send("CONNECTED N0BOX 500\r").await;
        let e = next(h).await;
        assert!(
            matches!(e, PortEvent::ExtModem(ExtModemEvent::Connected { .. })),
            "{e:?}"
        );
    }

    /// Schickt `blocks` Datenblöcke zu 60 000 Bytes an einen TNC, der den
    /// Datenport nie liest.
    fn flood(h: &ExtModemHandle, blocks: usize) {
        for _ in 0..blocks {
            h.tx.send(ExtModemCmd::Data {
                session: 1,
                bytes: vec![7; 60_000],
            })
            .expect("Aufträge werden nicht mehr angenommen");
        }
    }

    #[tokio::test]
    async fn control_commands_pass_a_stalled_data_port() {
        let (_tnc, mut c, mut h, ptt) = up(fast()).await;
        connected(&mut c, &mut h).await;
        c.send("PTT TRUE\r").await;
        ptt_reaches(&ptt, &[true], WAIT).await;
        // 12 MB: weit über dem, was die Puffer des Betriebssystems aufnehmen.
        flood(&h, 200);
        h.tx.send(ExtModemCmd::Abort).unwrap();
        assert_eq!(c.line().await, "ABORT");
        assert_eq!(c.line().await, "MYCALL N0CALL");
        h.tx.send(ExtModemCmd::Listen(true)).unwrap();
        assert_eq!(c.line().await, "LISTEN TRUE");
        flood(&h, 100);
        drop(h.tx);
        assert_eq!(c.lines(2).await, ["ABORT", "PURGEBUFFER"]);
        while timeout(WAIT, h.rx.recv())
            .await
            .expect("Task endet nicht")
            .is_some()
        {}
        assert_eq!(ptt.log().last(), Some(&false));
    }

    #[tokio::test]
    async fn endless_backlog_ends_the_session() {
        let (_tnc, mut c, mut h, _ptt) = up(fast()).await;
        connected(&mut c, &mut h).await;
        flood(&h, 500);
        let e = next(&mut h).await;
        assert!(
            matches!(&e, PortEvent::Down { reason } if reason == "Modem nimmt keine Daten an"),
            "{e:?}"
        );
    }

    #[tokio::test]
    async fn mycall_is_restored_only_after_real_changes() {
        let (_tnc, mut c, mut h, _ptt) = up(fast()).await;
        c.send("DISCONNECTED\rDISCONNECTED\rDISCONNECTED\r").await;
        for _ in 0..3 {
            assert_eq!(next(&mut h).await, modem(ExtModemEvent::Disconnected));
        }
        h.tx.send(ExtModemCmd::Listen(true)).unwrap();
        assert_eq!(c.line().await, "LISTEN TRUE");
        // Erfolgloser Ruf: `DISCONNECTED` ohne `CONNECTED`.
        let connect = ExtModemCmd::Connect {
            local: "N0CALL-7".into(),
            remote: "N0BOX".into(),
        };
        h.tx.send(connect).unwrap();
        c.lines(2).await;
        c.send("DISCONNECTED\r").await;
        assert_eq!(c.line().await, "MYCALL N0CALL");
        h.tx.send(ExtModemCmd::Disconnect).unwrap();
        assert_eq!(c.lines(2).await, ["DISCONNECT", "MYCALL N0CALL"]);
    }

    #[tokio::test]
    async fn old_data_never_reaches_the_next_station() {
        const BLOCKS: usize = 200;
        let (_tnc, mut c, mut h, _ptt) = up(fast()).await;
        connected(&mut c, &mut h).await;
        // Der Datenport wird erst später gelesen.
        flood(&h, BLOCKS);
        c.send("DISCONNECTED\r").await;
        assert_eq!(c.lines(2).await, ["PURGEBUFFER", "MYCALL N0CALL"]);
        assert_eq!(next(&mut h).await, modem(ExtModemEvent::Disconnected));
        c.send("CONNECTED N0OTHR 500\r").await;
        // Davor womöglich: Daten der beendeten Verbindung verworfen.
        while !matches!(
            next(&mut h).await,
            PortEvent::ExtModem(ExtModemEvent::Connected { .. })
        ) {}
        h.tx.send(ExtModemCmd::Data {
            session: 2,
            bytes: b"neu".to_vec(),
        })
        .unwrap();
        let mut old = 0;
        loop {
            let len = timeout(WAIT, c.data.read_u16())
                .await
                .expect("keine Daten")
                .unwrap();
            let mut frame = vec![0u8; usize::from(len)];
            timeout(WAIT, c.data.read_exact(&mut frame))
                .await
                .expect("Rahmen unvollständig")
                .unwrap();
            if frame == b"neu" {
                break;
            }
            old += 1;
        }
        // Nur was beim Trennen schon unterwegs war.
        assert!(old < BLOCKS, "alle alten Daten gingen noch hinaus");
    }

    /// Zählt die alten Rahmen auf dem Datenport bis zum Rahmen `neu`.
    async fn old_frames(c: &mut Conn) -> usize {
        let mut old = 0;
        loop {
            let len = timeout(WAIT, c.data.read_u16())
                .await
                .expect("keine Daten")
                .unwrap();
            let mut frame = vec![0u8; usize::from(len)];
            timeout(WAIT, c.data.read_exact(&mut frame))
                .await
                .expect("Rahmen unvollständig")
                .unwrap();
            if frame == b"neu" {
                return old;
            }
            old += 1;
        }
    }

    #[tokio::test]
    async fn new_peer_without_disconnected_ends_the_old_session() {
        const BLOCKS: usize = 200;
        let (_tnc, mut c, mut h, _ptt) = up(fast()).await;
        connected(&mut c, &mut h).await;
        flood(&h, BLOCKS);
        c.send("CONNECTED N0OTHR 500\r").await;
        assert_eq!(c.lines(2).await, ["PURGEBUFFER", "MYCALL N0CALL"]);
        assert_eq!(next(&mut h).await, modem(ExtModemEvent::Disconnected));
        assert_eq!(
            next(&mut h).await,
            modem(ExtModemEvent::Connected {
                remote: "N0OTHR".into(),
                bandwidth: Some(500),
                session: 2
            })
        );
        h.tx.send(ExtModemCmd::Data {
            session: 2,
            bytes: b"neu".to_vec(),
        })
        .unwrap();
        assert!(
            old_frames(&mut c).await < BLOCKS,
            "alle alten Daten gingen noch hinaus"
        );
    }

    #[tokio::test]
    async fn repeated_connected_keeps_the_data() {
        const BLOCKS: usize = 200;
        let (_tnc, mut c, mut h, _ptt) = up(fast()).await;
        connected(&mut c, &mut h).await;
        flood(&h, BLOCKS);
        // `connected` prüft, dass als Nächstes wieder `Connected` kommt.
        connected(&mut c, &mut h).await;
        h.tx.send(ExtModemCmd::Data {
            session: 1,
            bytes: b"neu".to_vec(),
        })
        .unwrap();
        assert_eq!(old_frames(&mut c).await, BLOCKS);
        h.tx.send(ExtModemCmd::Listen(true)).unwrap();
        assert_eq!(c.line().await, "LISTEN TRUE", "kein PURGEBUFFER");
    }

    #[tokio::test]
    async fn late_data_of_an_old_session_is_discarded() {
        let (_tnc, mut c, mut h, _ptt) = up(fast()).await;
        connected(&mut c, &mut h).await;
        c.send("DISCONNECTED\r").await;
        assert_eq!(next(&mut h).await, modem(ExtModemEvent::Disconnected));
        c.send("CONNECTED N0OTHR 500\r").await;
        assert_eq!(
            next(&mut h).await,
            modem(ExtModemEvent::Connected {
                remote: "N0OTHR".into(),
                bandwidth: Some(500),
                session: 2
            })
        );
        for (session, bytes) in [(1, b"alt"), (1, b"alt"), (2, b"neu")] {
            h.tx.send(ExtModemCmd::Data {
                session,
                bytes: bytes.to_vec(),
            })
            .unwrap();
        }
        let mut buf = [0u8; 5];
        timeout(WAIT, c.data.read_exact(&mut buf))
            .await
            .expect("keine Daten")
            .unwrap();
        assert_eq!(&buf, b"\0\x03neu");
        assert_eq!(
            next(&mut h).await,
            modem(ExtModemEvent::Info(
                "Daten einer beendeten Verbindung verworfen".into()
            ))
        );
        assert!(timeout(Duration::from_millis(100), h.rx.recv())
            .await
            .is_err());
    }

    #[tokio::test]
    async fn surplus_calls_are_reported() {
        let tnc = Tnc::bind().await;
        let mut config = cfg(tnc.port);
        config.calls = (0..13).map(|n| format!("N0CALL-{n}")).collect();
        let ptt = FakePtt::default();
        let mut h = spawn_ext_modem_with(config, fast(), ptt.opener()).await;
        let _c = tnc.accept().await;
        assert_eq!(
            next(&mut h).await,
            modem(ExtModemEvent::Info(
                "Weitere Rufzeichen nicht beim Modem angemeldet: N0CALL-11, N0CALL-12".into()
            ))
        );
        up_event(&mut h).await;
    }

    #[tokio::test]
    async fn data_without_connection_is_discarded() {
        let (_tnc, mut c, mut h, _ptt) = up(fast()).await;
        for _ in 0..3 {
            h.tx.send(ExtModemCmd::Data {
                session: 0,
                bytes: b"alt".to_vec(),
            })
            .unwrap();
        }
        h.tx.send(ExtModemCmd::Listen(true)).unwrap();
        assert_eq!(c.line().await, "LISTEN TRUE");
        assert_eq!(
            next(&mut h).await,
            modem(ExtModemEvent::Info(
                "Daten einer beendeten Verbindung verworfen".into()
            ))
        );
        connected(&mut c, &mut h).await;
        h.tx.send(ExtModemCmd::Data {
            session: 1,
            bytes: b"neu".to_vec(),
        })
        .unwrap();
        let mut buf = [0u8; 5];
        timeout(WAIT, c.data.read_exact(&mut buf))
            .await
            .expect("keine Daten")
            .unwrap();
        assert_eq!(&buf, b"\0\x03neu");
    }

    #[tokio::test]
    async fn drop_sender_aborts() {
        let (_tnc, mut c, mut h, ptt) = up(fast()).await;
        c.send("PTT TRUE\r").await;
        next(&mut h).await;
        next(&mut h).await;
        drop(h.tx);
        assert_eq!(c.line().await, "ABORT");
        while timeout(WAIT, h.rx.recv())
            .await
            .expect("Task endet nicht")
            .is_some()
        {}
        assert_eq!(ptt.log().last(), Some(&false));
    }

    #[tokio::test]
    async fn drop_receiver_aborts() {
        let (_tnc, mut c, h, ptt) = up(fast()).await;
        let ExtModemHandle { tx, rx, .. } = h;
        drop(rx);
        assert_eq!(c.line().await, "ABORT");
        assert_eq!(ptt.log().last(), Some(&false));
        drop(tx);
    }

    #[tokio::test]
    async fn connect_while_down_is_reported() {
        let reserved = Reserved::new();
        let ptt = FakePtt::default();
        let mut h = spawn_ext_modem_with(cfg(reserved.port), fast(), ptt.opener()).await;
        let e = next(&mut h).await;
        assert!(matches!(e, PortEvent::Down { .. }), "{e:?}");
        let connect = ExtModemCmd::Connect {
            local: "N0CALL".into(),
            remote: "N0BOX".into(),
        };
        h.tx.send(connect).unwrap();
        loop {
            if next(&mut h).await == modem(ExtModemEvent::Disconnected) {
                break;
            }
        }
        assert_eq!(*ptt.opened.lock().unwrap(), 1, "PTT nur einmal öffnen");
    }

    #[tokio::test]
    async fn ptt_open_failure_is_reported_once() {
        let tnc = Tnc::bind().await;
        let opener: PttOpener = Box::new(|| Err(io::ErrorKind::NotFound.into()));
        let mut h = spawn_ext_modem_with(cfg(tnc.port), fast(), opener).await;
        let e = next(&mut h).await;
        assert!(
            matches!(&e, PortEvent::Error(PortError::Device(t))
                if t.starts_with("PTT: Gerät TEST nicht gefunden")),
            "{e:?}"
        );
        for _ in 0..2 {
            let e = next(&mut h).await;
            assert!(matches!(e, PortEvent::Down { .. }), "{e:?}");
        }
    }

    #[tokio::test]
    async fn invalid_own_call_is_reported() {
        let mut config = cfg(1);
        config.calls = vec!["X,Y".into()];
        let ptt = FakePtt::default();
        let mut h = spawn_ext_modem_with(config, fast(), ptt.opener()).await;
        let e = next(&mut h).await;
        assert!(
            matches!(&e, PortEvent::Error(PortError::Modem(t)) if t.contains("ungültig")),
            "{e:?}"
        );
        assert_eq!(h.rx.recv().await, None);
    }

    fn cfg_vara(port: u16, hf: bool) -> ExtModemConfig {
        ExtModemConfig {
            modem: match hf {
                true => ExtModemType::VaraHf,
                false => ExtModemType::VaraFm,
            },
            ..cfg(port)
        }
    }

    /// Wie [`up`] für VARA HF.
    async fn up_vara() -> (Tnc, Conn, ExtModemHandle, FakePtt) {
        let tnc = Tnc::bind().await;
        let ptt = FakePtt::default();
        let mut h = spawn_ext_modem_with(cfg_vara(tnc.port, true), fast(), ptt.opener()).await;
        let mut c = tnc.accept().await;
        c.lines(3).await;
        up_event(&mut h).await;
        ptt.clear();
        (tnc, c, h, ptt)
    }

    #[tokio::test]
    async fn vara_init_then_up() {
        for (hf, expected) in [
            (true, &["MYCALL N0CALL N0CALL-7", "BW500", "LISTEN OFF"][..]),
            (false, &["MYCALL N0CALL N0CALL-7", "LISTEN OFF"][..]),
        ] {
            let tnc = Tnc::bind().await;
            let ptt = FakePtt::default();
            let mut h = spawn_ext_modem_with(cfg_vara(tnc.port, hf), fast(), ptt.opener()).await;
            let mut c = tnc.accept().await;
            assert_eq!(c.lines(expected.len()).await, expected);
            up_event(&mut h).await;
        }
    }

    #[tokio::test]
    async fn vara_connect_data_roundtrip() {
        let (_tnc, mut c, mut h, _ptt) = up_vara().await;
        let connect = ExtModemCmd::Connect {
            local: "N0CALL-7".into(),
            remote: "N0BOX".into(),
        };
        h.tx.send(connect).unwrap();
        assert_eq!(c.line().await, "CONNECT N0CALL-7 N0BOX");
        c.send("CONNECTED N0CALL-7 N0BOX 2300\r").await;
        assert_eq!(
            next(&mut h).await,
            modem(ExtModemEvent::Connected {
                remote: "N0BOX".into(),
                bandwidth: Some(2300),
                session: 1
            })
        );
        c.data.write_all(b"hi").await.unwrap();
        assert_eq!(
            next(&mut h).await,
            modem(ExtModemEvent::Data(b"hi".to_vec()))
        );
        h.tx.send(ExtModemCmd::Data {
            session: 1,
            bytes: b"hallo".to_vec(),
        })
        .unwrap();
        let mut buf = [0u8; 5];
        timeout(WAIT, c.data.read_exact(&mut buf))
            .await
            .expect("keine Daten")
            .unwrap();
        assert_eq!(&buf, b"hallo");
        c.send("DISCONNECTED\r").await;
        assert_eq!(next(&mut h).await, modem(ExtModemEvent::Disconnected));
        // Kein `PURGEBUFFER`, kein `MYCALL`.
        let mut byte = [0u8];
        assert!(
            timeout(Duration::from_millis(300), c.ctrl.read(&mut byte))
                .await
                .is_err(),
            "unerwartete Befehlszeile"
        );
    }

    #[tokio::test]
    async fn vara_incoming_reports_target() {
        let (_tnc, mut c, mut h, _ptt) = up_vara().await;
        c.send("CONNECTED N1ABC N0CALL-7\r").await;
        assert_eq!(
            next(&mut h).await,
            modem(ExtModemEvent::Target("N0CALL-7".into()))
        );
        assert_eq!(
            next(&mut h).await,
            modem(ExtModemEvent::Connected {
                remote: "N1ABC".into(),
                bandwidth: None,
                session: 1
            })
        );
    }

    #[tokio::test]
    async fn vara_ptt_follows_modem() {
        let (_tnc, mut c, mut h, ptt) = up_vara().await;
        c.send("PTT ON\r").await;
        assert_eq!(next(&mut h).await, PortEvent::Transmit(true));
        assert_eq!(next(&mut h).await, modem(ExtModemEvent::Ptt(true)));
        c.send("PTT OFF\r").await;
        assert_eq!(next(&mut h).await, PortEvent::Transmit(false));
        assert_eq!(next(&mut h).await, modem(ExtModemEvent::Ptt(false)));
        assert_eq!(ptt.log(), [true, false]);
    }

    #[tokio::test]
    async fn vara_abort_and_close() {
        let (_tnc, mut c, mut h, ptt) = up_vara().await;
        c.send("CONNECTED N0CALL N0BOX 2300\rPTT ON\r").await;
        for _ in 0..3 {
            next(&mut h).await;
        }
        assert_eq!(ptt.log(), [true]);
        drop(h.tx);
        let mut rest = Vec::new();
        timeout(WAIT, c.ctrl.read_to_end(&mut rest))
            .await
            .expect("Befehlsport bleibt offen")
            .unwrap();
        assert_eq!(rest, b"ABORT\r");
        while timeout(WAIT, h.rx.recv())
            .await
            .expect("Task endet nicht")
            .is_some()
        {}
        assert_eq!(ptt.log().last(), Some(&false));
    }

    #[tokio::test]
    async fn vara_mycall_fallback() {
        let (_tnc, mut c, mut h, _ptt) = up_vara().await;
        c.send("WRONG\r").await;
        assert_eq!(c.line().await, "MYCALL N0CALL");
        assert_eq!(
            next(&mut h).await,
            modem(ExtModemEvent::Info(
                "VARA nimmt nur ein Rufzeichen an: N0CALL-7 nicht angemeldet".into()
            ))
        );
    }

    /// Angefangener Block beim Verbindungsende: ARDOP schreibt den Rahmen zu
    /// Ende (Längenkopf), VARA verwirft auch seinen Rest.
    #[test]
    fn vara_partial_chunk_is_dropped_at_disconnect() {
        for (proto, kept) in [(Proto::Ardop, 6), (Proto::Vara { hf: true }, 0)] {
            let (reader, _) = proto.readers(&[]);
            let mut link = Link::new(proto, reader);
            for frame in [vec![1u8; 10], vec![2u8; 10]] {
                link.data_len += frame.len();
                link.data_out.push_back(frame);
            }
            link.data_sent(4);
            link.end_data();
            assert_eq!(link.data_len, kept, "{proto:?}");
            assert_eq!(link.data_out.len(), usize::from(kept > 0), "{proto:?}");
            if kept == 0 {
                assert_eq!(link.data_written, 0);
            }
        }
    }

    /// Aufträge gehen nie verloren, auch viele auf einmal, ohne dass der
    /// Treiber dazwischen läuft; ein `Abort` danach kommt an.
    #[tokio::test]
    async fn commands_are_never_dropped() {
        let (_tnc, mut c, mut h, _ptt) = up(fast()).await;
        connected(&mut c, &mut h).await;
        for _ in 0..1000 {
            let data = ExtModemCmd::Data {
                session: 1,
                bytes: vec![7; 16],
            };
            h.tx.send(data).expect("Auftrag verworfen");
        }
        h.tx.send(ExtModemCmd::Abort).expect("Abort verworfen");
        assert_eq!(c.line().await, "ABORT");
    }

    #[tokio::test]
    async fn ptt_goes_off_after_disconnected_without_ptt_false() {
        let timing = ExtModemTiming {
            disc_ptt: Duration::from_millis(300),
            ..fast()
        };
        let (_tnc, mut c, mut h, ptt) = up(timing).await;
        connected(&mut c, &mut h).await;
        c.send("PTT TRUE\r").await;
        assert_eq!(next(&mut h).await, PortEvent::Transmit(true));
        assert_eq!(next(&mut h).await, modem(ExtModemEvent::Ptt(true)));
        c.send("DISCONNECTED\r").await;
        assert_eq!(next(&mut h).await, modem(ExtModemEvent::Disconnected));
        let t0 = Instant::now();
        assert_eq!(next(&mut h).await, PortEvent::Transmit(false));
        assert!(
            t0.elapsed() >= Duration::from_millis(200),
            "{:?}",
            t0.elapsed()
        );
        assert_eq!(
            next(&mut h).await,
            modem(ExtModemEvent::Info(
                "PTT nach Verbindungsende abgeschaltet".into()
            ))
        );
        assert_eq!(ptt.log(), [true, false]);
        // Erneutes TRUE ohne FALSE tastet nicht wieder.
        c.send("PTT TRUE\r").await;
        assert_eq!(next(&mut h).await, modem(ExtModemEvent::Ptt(true)));
        assert_eq!(ptt.log(), [true, false]);
        // Mit `PTT FALSE` rechtzeitig: kein weiteres Ausschalten.
        c.send("PTT FALSE\rPTT TRUE\r").await;
        for _ in 0..4 {
            next(&mut h).await;
        }
        c.send("DISCONNECTED\rPTT FALSE\r").await;
        assert_eq!(next(&mut h).await, modem(ExtModemEvent::Disconnected));
        assert_eq!(next(&mut h).await, PortEvent::Transmit(false));
        assert_eq!(next(&mut h).await, modem(ExtModemEvent::Ptt(false)));
        assert!(timeout(Duration::from_millis(600), h.rx.recv())
            .await
            .is_err());
        assert_eq!(ptt.log(), [true, false, false, true, false]);
    }

    /// Eine langsame PTT (CI-V) hält die übrigen Tasks der Laufzeit nicht an.
    #[tokio::test]
    async fn slow_ptt_does_not_block_the_runtime() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        let tnc = Tnc::bind().await;
        let ptt = FakePtt {
            delay: Duration::from_millis(300),
            ..FakePtt::default()
        };
        let mut h = spawn_ext_modem_with(cfg(tnc.port), fast(), ptt.opener()).await;
        let mut c = tnc.accept().await;
        c.lines(7).await;
        up_event(&mut h).await;
        let ticks = Arc::new(AtomicUsize::new(0));
        let count = ticks.clone();
        let ticker = tokio::spawn(async move {
            loop {
                tokio::time::sleep(Duration::from_millis(10)).await;
                count.fetch_add(1, Ordering::Relaxed);
            }
        });
        let before = ticks.load(Ordering::Relaxed);
        c.send("PTT TRUE\r").await;
        assert_eq!(next(&mut h).await, PortEvent::Transmit(true));
        let n = ticks.load(Ordering::Relaxed) - before;
        ticker.abort();
        assert!(n >= 10, "nur {n} Takte während des Schaltens");
        assert_eq!(ptt.log(), [false, true]);
    }

    /// Gebundenes Portpaar, an dem (noch) niemand lauscht: Verbindungen werden
    /// abgelehnt, und kein paralleler Test kann die Ports bekommen.
    struct Reserved {
        ctrl: TcpSocket,
        data: TcpSocket,
        port: u16,
    }

    fn bound(port: u16) -> io::Result<TcpSocket> {
        let socket = TcpSocket::new_v4()?;
        // Unter Windows erlaubte das eine Doppelbelegung.
        #[cfg(unix)]
        socket.set_reuseaddr(true)?;
        socket.bind(([127, 0, 0, 1], port).into())?;
        Ok(socket)
    }

    impl Reserved {
        fn new() -> Self {
            for _ in 0..100 {
                let ctrl = bound(0).unwrap();
                let port = ctrl.local_addr().unwrap().port();
                let Some(next) = port.checked_add(1) else {
                    continue;
                };
                if let Ok(data) = bound(next) {
                    return Self { ctrl, data, port };
                }
            }
            panic!("kein freies Portpaar");
        }

        /// Belegt das Paar eines verworfenen [`Tnc`] wieder.
        async fn again(port: u16) -> Self {
            timeout(WAIT, async {
                loop {
                    if let (Ok(ctrl), Ok(data)) = (bound(port), bound(port + 1)) {
                        return Self { ctrl, data, port };
                    }
                    tokio::time::sleep(Duration::from_millis(50)).await;
                }
            })
            .await
            .expect("Portpaar bleibt belegt")
        }

        /// Der Datenport zuerst, damit der Treiber nie nur den Befehlsport
        /// findet.
        fn listen(self) -> Tnc {
            let data = self.data.listen(16).unwrap();
            let ctrl = self.ctrl.listen(16).unwrap();
            Tnc {
                ctrl,
                data,
                port: self.port,
            }
        }
    }

    /// Wartet auf `Up`. Ein gescheiterter Versuch davor (`Down`) ist kein
    /// Fehler: Windows lehnt gelegentlich ab (10055), der Treiber verbindet neu.
    async fn up_event(h: &mut ExtModemHandle) {
        loop {
            match next(h).await {
                PortEvent::Down { .. } => {}
                other => {
                    assert_eq!(other, PortEvent::Up);
                    return;
                }
            }
        }
    }

    fn with_program(port: u16, program: &str, args: String) -> ExtModemConfig {
        ExtModemConfig {
            program: program.into(),
            args,
            ..cfg(port)
        }
    }

    #[tokio::test]
    async fn missing_program_is_a_port_error() {
        let reserved = Reserved::new();
        let config = with_program(reserved.port, "gibt-es-nicht-hamterm", String::new());
        let ptt = FakePtt::default();
        let mut h = spawn_ext_modem_with(config, fast(), ptt.opener()).await;
        assert_eq!(
            next(&mut h).await,
            PortEvent::Error(PortError::Modem(
                "Modemprogramm „gibt-es-nicht-hamterm“ nicht gefunden".into()
            ))
        );
        assert_eq!(timeout(WAIT, h.rx.recv()).await.unwrap(), None);
    }

    /// Datei, in die das Hilfsprogramm bei jedem Start eine Zeile schreibt.
    fn marker(port: u16, kind: &str) -> std::path::PathBuf {
        let path = std::env::temp_dir().join(format!("hamterm-extmodem-{port}.{kind}"));
        let _ = std::fs::remove_file(&path);
        path
    }

    /// Wartet, bis das Hilfsprogramm `n`-mal lief. Erst danach darf der Test
    /// lauschen: Windows wiederholt abgelehnte Verbindungen, eine laufende
    /// Probe fände den Port sonst schon belegt.
    async fn starts(path: &std::path::Path, n: usize) {
        timeout(WAIT, async {
            while std::fs::read_to_string(path).map_or(0, |t| t.lines().count()) < n {
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
        })
        .await
        .expect("Programm lief nicht");
    }

    /// Shell-Aufruf je Betriebssystem als Programm und Argumenttext.
    fn shell(windows: String, unix: String) -> (&'static str, String) {
        if cfg!(windows) {
            ("cmd", format!("/c \"{windows}\""))
        } else {
            ("sh", format!("-c \"{unix}\""))
        }
    }

    #[tokio::test]
    async fn exited_program_is_started_again() {
        let reserved = Reserved::new();
        let port = reserved.port;
        let log = marker(port, "starts");
        // Endet sofort; den Port stellt der Test selbst.
        let line = format!("echo x>>{}", log.display());
        let (program, args) = shell(line.clone(), line);
        let config = with_program(port, program, args);
        let ptt = FakePtt::default();
        let mut h = spawn_ext_modem_with(config, fast(), ptt.opener()).await;
        starts(&log, 1).await;
        let tnc = reserved.listen();
        let conn = tnc.accept().await;
        up_event(&mut h).await;

        drop(tnc);
        drop(conn);
        let reserved = Reserved::again(port).await;
        assert!(matches!(next(&mut h).await, PortEvent::Down { .. }));
        starts(&log, 2).await;
        let tnc = reserved.listen();
        let _conn = tnc.accept().await;
        loop {
            match next(&mut h).await {
                PortEvent::ExtModem(ExtModemEvent::Info(t)) => {
                    assert_eq!(t, "Modemprogramm beendet, neu gestartet");
                    break;
                }
                PortEvent::Down { .. } => {}
                other => panic!("unerwartet: {other:?}"),
            }
        }
        up_event(&mut h).await;
        let _ = std::fs::remove_file(&log);
    }

    /// Skript je Betriebssystem. So stehen die Pfade in Anführungszeichen,
    /// auch wenn der Temp-Ordner Leerzeichen hat.
    fn script(port: u16, windows: &[String], unix: &[String]) -> std::path::PathBuf {
        let ext = if cfg!(windows) { "cmd" } else { "sh" };
        let path = marker(port, ext);
        let lines = if cfg!(windows) {
            format!("@echo off\r\n{}\r\n", windows.join("\r\n"))
        } else {
            format!("{}\n", unix.join("\n"))
        };
        std::fs::write(&path, lines).unwrap();
        path
    }

    /// Programm und Argumenttext zum Ausführen des Skripts.
    fn run_script(path: &std::path::Path) -> (&'static str, String) {
        if cfg!(windows) {
            ("cmd", format!("/c \"{}\"", path.display()))
        } else {
            ("sh", format!("\"{}\"", path.display()))
        }
    }

    /// Läuft 5 s und schreibt dann `done`.
    fn long_script(
        port: u16,
        started: &std::path::Path,
        done: &std::path::Path,
    ) -> std::path::PathBuf {
        let (s, d) = (started.display(), done.display());
        script(
            port,
            &[
                format!("echo x>\"{s}\""),
                "ping -n 6 127.0.0.1 >nul".into(),
                format!("echo x>\"{d}\""),
            ],
            &[
                format!("echo x>\"{s}\""),
                "sleep 5".into(),
                format!("echo x>\"{d}\""),
            ],
        )
    }

    /// Port mit selbst gestartetem Programm, verbunden mit dem Test-TNC.
    async fn up_with_script(
        reserved: Reserved,
        path: &std::path::Path,
        started: &std::path::Path,
    ) -> (Tnc, Conn, ExtModemHandle) {
        let (program, args) = run_script(path);
        let config = with_program(reserved.port, program, args);
        let ptt = FakePtt::default();
        let mut h = spawn_ext_modem_with(config, fast(), ptt.opener()).await;
        starts(started, 1).await;
        let tnc = reserved.listen();
        let mut c = tnc.accept().await;
        c.lines(7).await;
        up_event(&mut h).await;
        (tnc, c, h)
    }

    #[tokio::test]
    async fn closing_the_port_ends_the_started_program() {
        let reserved = Reserved::new();
        let port = reserved.port;
        let started = marker(port, "started");
        let done = marker(port, "done");
        let path = long_script(port, &started, &done);
        let (_tnc, _conn, h) = up_with_script(reserved, &path, &started).await;
        drop(h);
        // Länger, als das Programm liefe.
        tokio::time::sleep(Duration::from_secs(7)).await;
        let finished = done.exists();
        for f in [&started, &done, &path] {
            let _ = std::fs::remove_file(f);
        }
        assert!(!finished, "Programm wurde nicht beendet");
    }

    #[tokio::test]
    async fn program_gets_time_to_end_itself_after_abort() {
        let reserved = Reserved::new();
        let port = reserved.port;
        let started = marker(port, "started");
        let go = marker(port, "go");
        let done = marker(port, "done");
        let (s, g, d) = (started.display(), go.display(), done.display());
        let path = script(
            port,
            &[
                format!("echo x>\"{s}\""),
                ":wait".into(),
                format!("if not exist \"{g}\" goto wait"),
                format!("echo x>\"{d}\""),
            ],
            &[
                // `SIGTERM` übergehen: Geprüft wird die Frist vor `SIGKILL`.
                "trap '' TERM".into(),
                format!("echo x>\"{s}\""),
                format!("while [ ! -e \"{g}\" ]; do sleep 0.05; done"),
                format!("echo x>\"{d}\""),
            ],
        );
        let (_tnc, mut c, h) = up_with_script(reserved, &path, &started).await;
        drop(h);
        assert_eq!(c.lines(1).await, ["ABORT"]);
        tokio::time::sleep(Duration::from_millis(200)).await;
        std::fs::write(&go, "x").unwrap();
        tokio::time::sleep(Duration::from_secs(2)).await;
        let finished = done.exists();
        for f in [&started, &go, &done, &path] {
            let _ = std::fs::remove_file(f);
        }
        assert!(finished, "Programm wurde sofort beendet");
    }

    #[tokio::test]
    async fn close_waits_until_the_modem_stops_sending() {
        let reserved = Reserved::new();
        let port = reserved.port;
        let started = marker(port, "started");
        let done = marker(port, "done");
        let path = long_script(port, &started, &done);
        let (_tnc, mut c, mut h) = up_with_script(reserved, &path, &started).await;
        c.send("CONNECTED OE1XAB 500\rPTT TRUE\r").await;
        while next(&mut h).await != modem(ExtModemEvent::Ptt(true)) {}
        drop(h);
        assert_eq!(c.lines(2).await, ["ABORT", "PURGEBUFFER"]);
        // `DISCONNECTED` allein genügt nicht, solange das Modem sendet.
        c.send("DISCONNECTED\r").await;
        let mut buf = [0u8; 64];
        assert!(timeout(Duration::from_millis(300), c.ctrl.read(&mut buf))
            .await
            .is_err());
        c.send("PTT FALSE\r").await;
        let n = timeout(Duration::from_millis(500), c.ctrl.read(&mut buf))
            .await
            .expect("wartet trotz PTT FALSE")
            .unwrap();
        assert_eq!(n, 0);
        for f in [&started, &done, &path] {
            let _ = std::fs::remove_file(f);
        }
    }

    /// Sendet das Modem beim Schließen noch, wartet hamterm bis 2 s auf
    /// `PTT FALSE`, bevor es das Programm beendet.
    #[tokio::test]
    async fn close_waits_up_to_2_s_while_the_modem_sends() {
        let reserved = Reserved::new();
        let port = reserved.port;
        let started = marker(port, "started");
        let done = marker(port, "done");
        let path = long_script(port, &started, &done);
        let (_tnc, mut c, mut h) = up_with_script(reserved, &path, &started).await;
        c.send("CONNECTED OE1XAB 500\rPTT TRUE\r").await;
        while next(&mut h).await != modem(ExtModemEvent::Ptt(true)) {}
        drop(h);
        assert_eq!(c.lines(2).await, ["ABORT", "PURGEBUFFER"]);
        let t0 = Instant::now();
        let mut buf = [0u8; 64];
        let n = timeout(Duration::from_secs(4), c.ctrl.read(&mut buf))
            .await
            .expect("Port schließt nicht")
            .unwrap();
        let waited = t0.elapsed();
        for f in [&started, &done, &path] {
            let _ = std::fs::remove_file(f);
        }
        assert_eq!(n, 0);
        assert!(
            waited >= Duration::from_millis(1700) && waited < Duration::from_secs(3),
            "{waited:?}"
        );
    }

    /// Unter Unix bekommt ein selbst gestartetes Programm erst `SIGTERM`.
    #[cfg(unix)]
    #[tokio::test]
    async fn started_program_gets_sigterm_first() {
        let reserved = Reserved::new();
        let port = reserved.port;
        let started = marker(port, "started");
        let term = marker(port, "term");
        let (s, t) = (started.display(), term.display());
        let path = script(
            port,
            &[],
            &[
                format!("trap 'echo x>\"{t}\"; exit 0' TERM"),
                format!("echo x>\"{s}\""),
                "while true; do sleep 0.05; done".into(),
            ],
        );
        let (_tnc, _c, h) = up_with_script(reserved, &path, &started).await;
        drop(h);
        let got = timeout(WAIT, async {
            while !term.exists() {
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
        })
        .await
        .is_ok();
        for f in [&started, &term, &path] {
            let _ = std::fs::remove_file(f);
        }
        assert!(got, "kein SIGTERM");
    }

    /// Unter Unix endet mit dem Programm auch, was es selbst gestartet hat.
    #[cfg(unix)]
    #[tokio::test]
    async fn group_end_reaches_grandchildren() {
        let reserved = Reserved::new();
        let port = reserved.port;
        let pidfile = marker(port, "grandchild");
        let args = format!("-c \"sleep 300 & echo $! > '{}'; wait\"", pidfile.display());
        let config = with_program(port, "sh", args);
        let ptt = FakePtt::default();
        let mut h = spawn_ext_modem_with(config, fast(), ptt.opener()).await;
        let pid = timeout(WAIT, async {
            loop {
                let text = std::fs::read_to_string(&pidfile).unwrap_or_default();
                if text.ends_with('\n') {
                    return text.trim().to_string();
                }
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
        })
        .await
        .expect("Programm nicht gestartet");
        let tnc = reserved.listen();
        let _conn = tnc.accept().await;
        up_event(&mut h).await;
        drop(h);
        let gone = timeout(Duration::from_secs(3), async {
            while std::process::Command::new("kill")
                .args(["-0", &pid])
                .stderr(std::process::Stdio::null())
                .status()
                .unwrap()
                .success()
            {
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
        })
        .await
        .is_ok();
        let _ = std::fs::remove_file(&pidfile);
        assert!(gone, "Enkel läuft noch");
    }

    #[tokio::test]
    async fn failed_restart_is_retried() {
        let reserved = Reserved::new();
        let port = reserved.port;
        let log = marker(port, "starts");
        let line = format!("echo x>>\"{}\"", log.display());
        let lines = [line];
        let path = script(port, &lines, &lines);
        let (program, args) = run_script(&path);
        let config = with_program(port, program, args);
        let ptt = FakePtt::default();
        let mut h = spawn_ext_modem_with(config, fast(), ptt.opener()).await;
        starts(&log, 1).await;
        let tnc = reserved.listen();
        let conn = tnc.accept().await;
        up_event(&mut h).await;

        // Ohne Skript scheitert der Neustart.
        std::fs::remove_file(&path).unwrap();
        drop(tnc);
        drop(conn);
        let reserved = Reserved::again(port).await;
        let mut failed = 0;
        while failed < 2 {
            match next(&mut h).await {
                PortEvent::Down { reason } => {
                    failed += usize::from(reason.contains("beendet sich sofort"));
                }
                other => panic!("unerwartet: {other:?}"),
            }
        }
        script(port, &lines, &lines);
        starts(&log, 2).await;
        let tnc = reserved.listen();
        let _conn = tnc.accept().await;
        loop {
            match next(&mut h).await {
                PortEvent::Up => break,
                PortEvent::Down { .. } | PortEvent::ExtModem(ExtModemEvent::Info(_)) => {}
                other => panic!("unerwartet: {other:?}"),
            }
        }
        let _ = std::fs::remove_file(&log);
        let _ = std::fs::remove_file(&path);
    }
}
