//! KISS seriell: TNC an einer seriellen Schnittstelle (USB, Bluetooth-SPP),
//! z. B. Kenwood TH-D74 / TH-D75 (Profil [`KissInit::KenwoodTn`]: PC-Befehl
//! `TN 2,x`) oder TH-D72 / TM-D710 (TNC per Befehlsfolge in KISS, Profil
//! [`KissInit::Kenwood`]).
//!
//! Zugriff synchron in einem eigenen Thread mit kurzer Lese-Frist
//! ([`READ_TIMEOUT`]); gesendete Frames schreibt derselbe Thread zwischen den
//! Leseversuchen. Ereignisse gehen per `try_send` an die Oberfläche, nie
//! blockierend: Ist der Ereignis-Puffer voll, wartet der Thread in kurzen
//! Schritten und schreibt währenddessen weiter.
//!
//! Lässt sich das Gerät nicht öffnen oder verschwindet es (USB abgezogen),
//! meldet der Port `PortEvent::Down` (beim Öffnen zusätzlich einmal
//! `PortEvent::Error` mit verständlichem Text) und versucht es alle
//! [`REOPEN_INTERVAL`] erneut. Sind alle Sender (`tx`) geschlossen oder ist der
//! Ereignis-Empfänger verworfen, sendet der Port bei Bedarf die Ausstiegsfolge
//! ([`exit_sequence`]) und endet.
//!
//! Linux: `serialport` ohne `libudev` gebaut; die Port-Liste kommt dann aus
//! `/sys/class/tty` (Beschreibung aus den USB-Angaben in sysfs).

use crate::axudp::{should_report, LiveParams, PortError, PortEvent, PortHandle, PortId, RAW_CAP};
use crate::kiss::{kiss_encode, kiss_param_frames, KissDecoder, KissItem, TncParams, FEND};
use std::io::{self, Read, Write};
use std::time::{Duration, Instant};
use tokio::sync::mpsc::error::{TryRecvError, TrySendError};
use tokio::sync::{mpsc, watch};

/// Abstand zwischen zwei Versuchen, das Gerät (wieder) zu öffnen.
pub const REOPEN_INTERVAL: Duration = Duration::from_secs(5);
/// Lese-Frist der seriellen Schnittstelle; bestimmt auch, wie schnell
/// gesendete Frames und das Beenden bemerkt werden.
pub const READ_TIMEOUT: Duration = Duration::from_millis(100);
/// Höchstens so lange wartet ein Port vor der Ausstiegsfolge, bis die zuletzt
/// geschriebenen Frames ausgesendet sind (siehe `TxClock`).
pub const TX_DRAIN_MAX: Duration = Duration::from_secs(10);
/// TXDELAY, wenn hamterm die Werte des Geräts nutzt (unbekannt, großzügig).
const DEVICE_TXDELAY: Duration = Duration::from_millis(500);
/// Zuschlag nach der geschätzten Sendezeit (TXTAIL, Kanalzugriff, PTT).
const TX_MARGIN: Duration = Duration::from_millis(800);

/// Geschätztes Ende der Aussendung der geschriebenen Frames. Der TH-D75
/// startet neu, wenn er während einer Aussendung KISS verlässt und gleich
/// darauf neue PC-Befehle bekommt (Port-Neustart mit DISC an offene
/// Verbindungen); deshalb wartet der Port vor der Ausstiegsfolge.
#[derive(Debug, Default)]
struct TxClock {
    until: Option<Instant>,
}

impl TxClock {
    /// Ein Frame mit `frame_len` Byte (ohne FCS) wurde um `now` geschrieben.
    fn sent(&mut self, now: Instant, frame_len: usize, radio_baud: u32, txdelay: Duration) {
        let baud = u64::from(if radio_baud == 0 { 1200 } else { radio_baud });
        // Flags, FCS und Bitstopfen grob: (Länge + 4) Byte × 8 Bit × 1,1.
        let bits = (frame_len as u64 + 4) * 88 / 10;
        let air = Duration::from_millis(bits * 1000 / baud + 1);
        // Sendet das Gerät noch, hängt es den Frame an; sonst erst TXDELAY.
        let start = match self.until {
            Some(t) if t > now => t,
            _ => now + txdelay,
        };
        self.until = Some(start + air);
    }

    /// Wartezeit ab `now`, bis die Aussendung sicher vorbei ist, höchstens `max`.
    fn remaining(&self, now: Instant, max: Duration) -> Duration {
        match self.until {
            Some(t) => (t + TX_MARGIN).saturating_duration_since(now).min(max),
            None => Duration::ZERO,
        }
    }
}

/// Einschaltprofil des TNC.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(rename_all = "snake_case"))]
pub enum KissInit {
    /// Gerät ist schon im KISS-Modus (z. B. NinoTNC, Mobilinkd).
    #[default]
    None,
    /// Kenwood TH-D72 / TM-D710: TNC per Befehlsfolge in KISS schalten.
    Kenwood,
    /// Kenwood TH-D74 / TH-D75: PC-Befehl `TN 2,0` (Band A) bzw. `TN 2,1`
    /// (Band B), danach die Datenrate per KISS-Befehl SetHardware.
    KenwoodTn,
    /// TNC2 mit TheFirmware (NORD><LINK): `ESC @K`.
    TheFirmware,
    /// Eigene Befehlszeilen aus `init_lines`.
    Custom,
}

#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct KissSerialConfig {
    pub id: PortId,
    /// z. B. `COM5`, `/dev/ttyACM0`.
    pub device: String,
    /// Baudrate der Schnittstelle (nicht die Funk-Datenrate).
    pub baud: u32,
    /// KISS-Kanal 0–15.
    pub channel: u8,
    #[cfg_attr(feature = "serde", serde(default))]
    pub init: KissInit,
    /// Befehlszeilen für [`KissInit::Custom`], je Zeile mit CR gesendet.
    #[cfg_attr(feature = "serde", serde(default))]
    pub init_lines: Vec<String>,
    /// Beim Schließen `C0 FF C0` senden (bei den Kenwood-Profilen immer). Bei
    /// [`KissInit::Custom`] auch vor den Befehlszeilen.
    #[cfg_attr(feature = "serde", serde(default))]
    pub exit_kiss: bool,
    /// Datenband für [`KissInit::KenwoodTn`]: 0 = Band A, 1 = Band B.
    #[cfg_attr(feature = "serde", serde(default))]
    pub data_band: u8,
    /// Funk-Datenrate 1200 oder 9600 (`HB` bzw. SetHardware der Kenwood-Folgen).
    pub radio_baud: u32,
    /// TNC-Parameter, nach der Einschaltfolge gesendet; `None`: die des Geräts.
    #[cfg_attr(feature = "serde", serde(default))]
    pub tnc: Option<TncParams>,
}

/// Angaben des Geräts aus der Einschaltfolge (PC-Befehle des TH-D74/D75).
/// Felder ohne Antwort bleiben leer. Die KISS-Parameter (TXDELAY usw.) kann
/// KISS nicht auslesen; sie stehen hier deshalb nicht.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct DeviceReport {
    /// Antwort auf `ID`, z. B. `TH-D75`.
    pub model: Option<String>,
    /// Antwort auf `FV`, z. B. `1.03`.
    pub firmware: Option<String>,
    /// Funk-Datenrate laut Antwort auf `AS` (1200 oder 9600).
    pub radio_baud: Option<u32>,
    /// Datenband laut Antwort auf `BY`/`TN`: 0 = A, 1 = B.
    pub band: Option<u8>,
    /// Datenband belegt (Rauschsperre offen) laut `BY`.
    pub busy: Option<bool>,
    /// TNC eingeschaltet (`TN` bestätigt) bzw. abgelehnt (Antwort „N“).
    pub tnc_on: Option<bool>,
}

impl DeviceReport {
    /// Antwort `reply` auf den Befehl `cmd` auswerten. Unbekanntes und „?“
    /// lassen die Felder unverändert.
    fn take(&mut self, cmd: &[u8], reply: &[u8]) {
        if tn_refused(cmd, reply) {
            self.tnc_on = Some(false);
            return;
        }
        let Some(name) = cmd.get(..2).and_then(|n| std::str::from_utf8(n).ok()) else {
            return;
        };
        let text = String::from_utf8_lossy(reply);
        let Some(value) = text
            .split(['\r', '\n'])
            .find_map(|l| l.trim().strip_prefix(name)?.strip_prefix(' '))
        else {
            return;
        };
        let value = value.trim();
        let mut fields = value.split(',').map(str::trim);
        match name {
            "ID" => self.model = Some(value.to_string()),
            "FV" => self.firmware = Some(value.to_string()),
            "AS" => match fields.next() {
                Some("0") => self.radio_baud = Some(1200),
                Some("1") => self.radio_baud = Some(9600),
                _ => {}
            },
            "BY" => {
                if let (Some(Ok(b)), Some(f)) = (fields.next().map(str::parse::<u8>), fields.next())
                {
                    self.band = Some(b);
                    self.busy = Some(f == "1");
                }
            }
            // Echo „TN 2,0“: Packet-Modus auf Band A.
            "TN" if fields.next() == Some("2") => {
                self.tnc_on = Some(true);
                if let Some(Ok(b)) = fields.next().map(str::parse::<u8>) {
                    self.band = Some(b);
                }
            }
            _ => {}
        }
    }
}

/// Ein Schritt der Einschaltfolge.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum InitStep {
    Write(Vec<u8>),
    Pause(Duration),
}

/// KISS verlassen: `C0 FF C0`.
const KISS_EXIT: [u8; 3] = [FEND, 0xFF, FEND];

/// KISS verlassen, falls das Gerät noch darin steht, danach ein CR: Steht es
/// schon im Befehlsmodus, bleiben die Bytes `C0 FF C0` sonst im Zeilenpuffer
/// und machen den nächsten Befehl ungültig (am TH-D75 geprüft: Antwort „?“).
fn leave_kiss() -> [InitStep; 4] {
    let ms = Duration::from_millis;
    [
        InitStep::Write(KISS_EXIT.to_vec()),
        InitStep::Pause(ms(300)),
        InitStep::Write(CR.to_vec()),
        InitStep::Pause(ms(300)),
    ]
}

const CR: [u8; 1] = [0x0D];

/// Einschaltfolge nach dem Öffnen. Zwischen zwei Schreibschritten liegt
/// immer eine Pause; Antworten des TNC in dieser Zeit werden verworfen.
pub fn init_sequence(cfg: &KissSerialConfig) -> Vec<InitStep> {
    let ms = Duration::from_millis;
    match cfg.init {
        KissInit::None => Vec::new(),
        KissInit::Kenwood => {
            // Am TH-D72 geprüft, aus KISS, TNC-Befehlsmodus und ausgeschaltetem
            // TNC (Funkgerät im PC-Befehlsmodus): „TC 1“ gibt die Steuerung
            // ans Funkgerät, „TN 2,x“ startet den TNC im Packet-Modus auf dem
            // Datenband (dabei setzt er seine Werte zurück, „HB“ also danach).
            let hb = if cfg.radio_baud == 9600 { 9600 } else { 1200 };
            let band = cfg.data_band.min(1);
            vec![
                // Falls der TNC noch im KISS-Modus ist: verlassen.
                InitStep::Write(KISS_EXIT.to_vec()),
                InitStep::Pause(ms(300)),
                // 3× Ctrl-C: aus dem Converse-Modus; CR leert den Zeilenpuffer.
                InitStep::Write(vec![0x03, 0x03, 0x03]),
                InitStep::Pause(ms(300)),
                InitStep::Write(CR.to_vec()),
                InitStep::Pause(ms(300)),
                InitStep::Write(b"TC 1\r".to_vec()),
                InitStep::Pause(ms(500)),
                InitStep::Write(format!("TN 2,{band}\r").into_bytes()),
                // Der TNC startet und meldet sich mit mehreren Zeilen.
                InitStep::Pause(ms(2500)),
                InitStep::Write(CR.to_vec()),
                InitStep::Pause(ms(300)),
                InitStep::Write(format!("HB {hb}\r").into_bytes()),
                InitStep::Pause(ms(200)),
                InitStep::Write(b"KISS ON\r".to_vec()),
                InitStep::Pause(ms(200)),
                InitStep::Write(b"RESTART\r".to_vec()),
                // Der TNC startet neu und meldet sich evtl. noch mit Text.
                InitStep::Pause(ms(500)),
            ]
        }
        KissInit::KenwoodTn => {
            let band = cfg.data_band.min(1);
            // Am TH-D75 geprüft: „TN 2,x“ wird bestätigt, „C0 FF C0“ führt
            // zurück zu „TN 0,0“. PC-Befehl AS: Datenrate 0 = 1200, 1 = 9600
            // (das Gerät nimmt beide an; SetHardware im KISS-Modus änderte AS
            // nicht).
            let speed = u8::from(cfg.radio_baud == 9600);
            let mut steps = leave_kiss().to_vec();
            steps.extend([
                // Nur Abfragen für die Anzeige (Gerät, Firmware, Kanal belegt).
                InitStep::Write(b"ID\r".to_vec()),
                InitStep::Pause(ms(200)),
                InitStep::Write(b"FV\r".to_vec()),
                InitStep::Pause(ms(200)),
                InitStep::Write(format!("BY {band}\r").into_bytes()),
                InitStep::Pause(ms(200)),
                InitStep::Write(format!("AS {speed}\r").into_bytes()),
                InitStep::Pause(ms(300)),
                // Leerzeichen nach „TN“ ist Pflicht. Danach nimmt das Gerät
                // keine PC-Befehle mehr an, nur noch KISS.
                InitStep::Write(format!("TN 2,{band}\r").into_bytes()),
                InitStep::Pause(ms(500)),
            ]);
            steps
        }
        // CTRL-X verwirft eine angefangene Zeile, dann der Befehl. Sonst nichts:
        // Zeilen ohne ESC sendet TheFirmware aus. Steht der TNC schon im
        // KISS-Modus, sind die Bytes wirkungslos.
        KissInit::TheFirmware => vec![
            InitStep::Write(b"\x18\x1b@K\r".to_vec()),
            InitStep::Pause(ms(1000)),
        ],
        KissInit::Custom => {
            let mut steps = Vec::new();
            if cfg.exit_kiss {
                // Falls der TNC noch im KISS-Modus ist, nähme er die Zeilen nicht an.
                steps.extend(leave_kiss());
            }
            for line in &cfg.init_lines {
                let line = line.trim_end_matches(['\r', '\n']);
                if line.trim().is_empty() {
                    continue;
                }
                steps.push(InitStep::Write(format!("{line}\r").into_bytes()));
                steps.push(InitStep::Pause(ms(200)));
            }
            steps
        }
    }
}

/// Ausstiegsfolge beim Schließen (leer: nichts senden).
///
/// - TH-D72 / TM-D710: KISS verlassen, dann den TNC ausschalten (`TC 1`,
///   `TN 0,0`; am TH-D72 geprüft), sonst bleibt er im Packet-Modus.
/// - TH-D74 / TH-D75: `C0 FF C0` genügt, das Gerät steht danach auf `TN 0,0`.
/// - Sonst `C0 FF C0`, wenn `exit_kiss` gesetzt ist.
pub fn exit_sequence(cfg: &KissSerialConfig) -> Vec<InitStep> {
    let ms = Duration::from_millis;
    match cfg.init {
        KissInit::Kenwood => vec![
            InitStep::Write(KISS_EXIT.to_vec()),
            // Der TNC meldet sich nach dem Verlassen erst mit „cmd:“.
            InitStep::Pause(ms(1000)),
            InitStep::Write(CR.to_vec()),
            InitStep::Pause(ms(300)),
            InitStep::Write(b"TC 1\r".to_vec()),
            InitStep::Pause(ms(500)),
            InitStep::Write(b"TN 0,0\r".to_vec()),
            InitStep::Pause(ms(300)),
        ],
        KissInit::KenwoodTn => vec![InitStep::Write(KISS_EXIT.to_vec())],
        _ if cfg.exit_kiss => vec![InitStep::Write(KISS_EXIT.to_vec())],
        _ => Vec::new(),
    }
}

/// Eintrag der Liste serieller Ports.
#[derive(Clone, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct SerialPortInfo {
    pub name: String,
    /// z. B. „TH-D75“ (USB-Produktname), falls bekannt.
    pub description: Option<String>,
}

/// Liste der seriellen Ports, nach Namen sortiert; bei Fehlern leer.
pub fn list_serial_ports() -> Vec<SerialPortInfo> {
    // Die sysfs-Variante (Linux ohne libudev) bricht mit einer Panik ab, wenn
    // `/sys/class/tty` fehlt; das darf die Oberfläche nicht treffen.
    let ports = match std::panic::catch_unwind(serialport::available_ports) {
        Ok(Ok(p)) => p,
        _ => return Vec::new(),
    };
    let mut list: Vec<SerialPortInfo> = ports
        .into_iter()
        .map(|p| SerialPortInfo {
            description: match p.port_type {
                serialport::SerialPortType::UsbPort(u) => u.product.or(u.manufacturer),
                serialport::SerialPortType::BluetoothPort => Some("Bluetooth".into()),
                _ => None,
            },
            name: p.port_name,
        })
        .collect();
    list.sort_by(|a, b| a.name.cmp(&b.name));
    list
}

/// Serielle Verbindung zum TNC; in Tests durch ein Fake-Gerät ersetzt.
/// Lesen kehrt nach kurzer Frist mit `TimedOut` (oder `Ok(0)`) zurück.
pub(crate) trait SerialIo: Read + Write + Send {}
impl<T: Read + Write + Send> SerialIo for T {}

/// Geöffnetes Gerät (`'static` explizit, damit Neuausleihen in Schleifen geht).
type Dev = dyn SerialIo + 'static;

/// Zeiten des Ports; nur für Tests von den Vorgaben abweichend.
#[doc(hidden)]
#[derive(Clone, Copy, Debug)]
pub struct KissSerialTiming {
    pub reopen: Duration,
    /// Obergrenze jeder Pause der Einschaltfolge (Tests: kurz).
    pub max_init_pause: Duration,
    /// So lange muss `cmd:` ohne folgendes `C0` stehen, bis der TNC als
    /// „KISS verlassen“ gilt (ein Datenrahmen mit dem Text endet vorher).
    pub reinit_quiet: Duration,
    /// Mindestabstand zweier selbsttätiger Einschaltfolgen.
    pub reinit_gap: Duration,
    /// Obergrenze der Wartezeit vor der Ausstiegsfolge (Tests: kurz).
    pub tx_drain_max: Duration,
}

/// Siehe [`KissSerialTiming::reinit_quiet`].
pub const REINIT_QUIET: Duration = Duration::from_secs(2);
/// Siehe [`KissSerialTiming::reinit_gap`].
pub const REINIT_GAP: Duration = Duration::from_secs(30);

impl Default for KissSerialTiming {
    fn default() -> Self {
        Self {
            reopen: REOPEN_INTERVAL,
            max_init_pause: Duration::MAX,
            reinit_quiet: REINIT_QUIET,
            reinit_gap: REINIT_GAP,
            tx_drain_max: TX_DRAIN_MAX,
        }
    }
}

/// Startet den Port-Thread.
pub async fn spawn_kiss_serial(cfg: KissSerialConfig) -> PortHandle {
    spawn_kiss_serial_with(cfg, KissSerialTiming::default()).await
}

/// Wie [`spawn_kiss_serial`], mit eigenen Zeiten (für Tests).
#[doc(hidden)]
pub async fn spawn_kiss_serial_with(cfg: KissSerialConfig, timing: KissSerialTiming) -> PortHandle {
    let (device, baud) = (cfg.device.clone(), cfg.baud);
    spawn_thread(cfg, timing, move || open_device(&device, baud)).0
}

/// Öffnet die echte Schnittstelle: 8N1, ohne Flusskontrolle, DTR und RTS an.
///
/// `serialport` lässt unter Windows ohne Flusskontrolle DTR und RTS aus.
/// TNCs wie der im TH-D72 senden dann nichts zum Rechner und nehmen nichts
/// an; Terminalprogramme (und Linux beim Öffnen) setzen beide Leitungen.
fn open_device(device: &str, baud: u32) -> io::Result<Box<dyn SerialIo>> {
    let mut port = serialport::new(device, baud)
        .data_bits(serialport::DataBits::Eight)
        .parity(serialport::Parity::None)
        .stop_bits(serialport::StopBits::One)
        .flow_control(serialport::FlowControl::None)
        .dtr_on_open(true)
        .timeout(READ_TIMEOUT)
        .open()
        .map_err(|e| to_io_error(device, e))?;
    // Fehler hier nicht fatal: manche Adapter kennen die Leitung nicht.
    let _ = port.write_data_terminal_ready(true);
    let _ = port.write_request_to_send(true);
    Ok(Box::new(port) as Box<dyn SerialIo>)
}

/// Übersetzt einen Fehler von `serialport` in eine `io::ErrorKind`, die
/// [`open_error`] auswerten kann.
///
/// `NoDevice` heißt unter Unix `EBUSY` (belegt). Unter Windows fasst
/// `serialport` „nicht gefunden“ und „Zugriff verweigert“ (= belegt) zu
/// `NoDevice` zusammen; steht das Gerät in der Port-Liste, ist es belegt.
pub(crate) fn to_io_error(device: &str, e: serialport::Error) -> io::Error {
    use serialport::ErrorKind as K;
    let kind = match e.kind {
        K::NoDevice if cfg!(windows) => {
            let listed = list_serial_ports()
                .iter()
                .any(|p| p.name.eq_ignore_ascii_case(device));
            if listed {
                io::ErrorKind::ResourceBusy
            } else {
                io::ErrorKind::NotFound
            }
        }
        K::NoDevice => io::ErrorKind::ResourceBusy,
        K::Io(k) => k,
        K::InvalidInput => io::ErrorKind::InvalidInput,
        K::Unknown => io::ErrorKind::Other,
    };
    io::Error::new(kind, e.description)
}

/// Verständlicher Text, wenn sich `device` nicht öffnen lässt.
/// `unix`: Hinweis auf die Gruppe `dialout` bei fehlender Berechtigung;
/// unter Windows heißt „Zugriff verweigert“ in der Praxis „belegt“.
pub(crate) fn open_error(device: &str, e: &io::Error, unix: bool) -> PortError {
    let text = match e.kind() {
        io::ErrorKind::NotFound => {
            format!("Gerät {device} nicht gefunden – angeschlossen und eingeschaltet?")
        }
        io::ErrorKind::PermissionDenied if unix => format!(
            "Keine Berechtigung für {device} – Benutzer zur Gruppe „dialout“ hinzufügen \
             (sudo usermod -aG dialout $USER) und neu anmelden"
        ),
        io::ErrorKind::PermissionDenied | io::ErrorKind::ResourceBusy => {
            format!("Gerät {device} ist belegt – nutzt ein anderes Programm die Schnittstelle?")
        }
        _ => format!("Gerät {device} lässt sich nicht öffnen: {e}"),
    };
    PortError::Device(text)
}

/// Startet den Port-Thread mit beliebigem Öffnen; liefert auch das
/// `JoinHandle`, damit Tests das Ende (und Paniken) erkennen.
fn spawn_thread<O>(
    cfg: KissSerialConfig,
    timing: KissSerialTiming,
    opener: O,
) -> (PortHandle, Option<std::thread::JoinHandle<()>>)
where
    O: FnMut() -> io::Result<Box<dyn SerialIo>> + Send + 'static,
{
    let (tx, out) = mpsc::channel::<Vec<u8>>(64);
    let (ev, rx) = mpsc::channel::<PortEvent>(64);
    let id = cfg.id;
    let ev_err = ev.clone();
    let (live, live_rx) = watch::channel(LiveParams {
        tnc: cfg.tnc,
        tx_level: 0,
    });
    let spawned = std::thread::Builder::new()
        .name(format!("kiss-serial-{}", cfg.device))
        .spawn(move || run_serial(opener, cfg, timing, out, ev, live_rx));
    let thread = match spawned {
        Ok(t) => Some(t),
        Err(e) => {
            let _ = ev_err.try_send(PortEvent::Error(PortError::Io(format!(
                "Port-Thread lässt sich nicht starten: {e}"
            ))));
            None
        }
    };
    let live = Some(live);
    (PortHandle { id, tx, rx, live }, thread)
}

/// Warum eine Sitzung (geöffnetes Gerät) endet.
enum Flow {
    /// Port beenden.
    End,
    /// Gerät verloren, mit Grund; neu öffnen.
    Lost(String),
    /// TNC hat den KISS-Modus verlassen: Einschaltfolge am offenen Gerät neu.
    Reinit,
}

struct Port {
    cfg: KissSerialConfig,
    timing: KissSerialTiming,
    out: mpsc::Receiver<Vec<u8>>,
    ev: mpsc::Sender<PortEvent>,
    /// Im Betrieb geänderte TNC-Parameter.
    live: watch::Receiver<LiveParams>,
    /// Letzte selbsttätige Einschaltfolge (Drossel, siehe `reinit_gap`).
    last_reinit: Option<Instant>,
    /// Geschätztes Ende der laufenden Aussendung.
    tx: TxClock,
    /// Zuletzt gemeldeter Fehler der Einschaltfolge (nicht alle 5 s erneut).
    last_init_error: Option<String>,
}

/// Schritt beim Warten auf freien Platz im Ereignis-Puffer bzw. beim Wiederöffnen.
const POLL_STEP: Duration = Duration::from_millis(10);

fn run_serial<O>(
    mut opener: O,
    cfg: KissSerialConfig,
    timing: KissSerialTiming,
    out: mpsc::Receiver<Vec<u8>>,
    ev: mpsc::Sender<PortEvent>,
    live: watch::Receiver<LiveParams>,
) where
    O: FnMut() -> io::Result<Box<dyn SerialIo>>,
{
    let mut port = Port {
        cfg,
        timing,
        out,
        ev,
        live,
        last_reinit: None,
        tx: TxClock::default(),
        last_init_error: None,
    };
    // Letzter gemeldeter Öffnungsfehler: gleicher Fehler nicht alle 5 s erneut.
    let mut last_open_error: Option<String> = None;
    loop {
        if port.ev.is_closed() {
            return;
        }
        let down = match opener() {
            Ok(mut io) => {
                last_open_error = None;
                match port.session(io.as_mut()) {
                    Flow::End => {
                        let steps = exit_sequence(&port.cfg);
                        if !steps.is_empty() {
                            // Erst ausgesendet lassen (z. B. DISC beim
                            // Port-Neustart oder Programmende), dann KISS
                            // verlassen.
                            let wait = port.tx.remaining(Instant::now(), port.timing.tx_drain_max);
                            if !wait.is_zero() {
                                std::thread::sleep(wait);
                            }
                        }
                        for step in steps {
                            match step {
                                InitStep::Write(b) => {
                                    if io.write_all(&b).and_then(|()| io.flush()).is_err() {
                                        break;
                                    }
                                }
                                InitStep::Pause(d) => {
                                    std::thread::sleep(d.min(port.timing.max_init_pause))
                                }
                            }
                        }
                        return;
                    }
                    Flow::Lost(reason) => reason,
                    // Behandelt `session` selbst; sicherheitshalber neu öffnen.
                    Flow::Reinit => "Einschaltfolge neu".into(),
                }
            }
            Err(e) => {
                let err = open_error(&port.cfg.device, &e, cfg!(unix));
                let text = match &err {
                    PortError::Device(t) => t.clone(),
                    other => format!("{other:?}"),
                };
                if last_open_error.as_deref() != Some(text.as_str()) {
                    last_open_error = Some(text.clone());
                    if port.emit(None, PortEvent::Error(err)).is_err() {
                        return;
                    }
                }
                text
            }
        };
        if port.emit(None, PortEvent::Down { reason: down }).is_err() {
            return;
        }
        // Wiederöffnen erst nach der Frist; Beenden bleibt währenddessen möglich.
        let deadline = Instant::now() + port.timing.reopen;
        while Instant::now() < deadline {
            if port.ev.is_closed() || port.pump(None).is_err() {
                return;
            }
            std::thread::sleep(POLL_STEP.min(deadline.saturating_duration_since(Instant::now())));
        }
    }
}

impl Port {
    /// Schreibt alle wartenden Frames (oder verwirft sie ohne Gerät bzw. vor
    /// dem Ende der Einschaltfolge). `Err(End)`: alle Sender geschlossen.
    fn pump(&mut self, mut io: Option<&mut Dev>) -> Result<(), Flow> {
        loop {
            match self.out.try_recv() {
                Ok(frame) => {
                    if let Some(io) = io.as_deref_mut() {
                        // Geänderte Parameter vor dem nächsten Frame.
                        if self.live.has_changed().unwrap_or(false) {
                            self.send_params(io)?;
                        }
                        let res = io
                            .write_all(&kiss_encode(self.cfg.channel, &frame))
                            .and_then(|()| io.flush());
                        if let Err(e) = res {
                            return Err(Flow::Lost(format!(
                                "Schreibfehler an {}: {e} – Gerät getrennt?",
                                self.cfg.device
                            )));
                        }
                        let txdelay = self.cfg.tnc.map_or(DEVICE_TXDELAY, |p| {
                            Duration::from_millis(p.txdelay_ms.into())
                        });
                        self.tx
                            .sent(Instant::now(), frame.len(), self.cfg.radio_baud, txdelay);
                    }
                }
                Err(TryRecvError::Empty) => return Ok(()),
                Err(TryRecvError::Disconnected) => return Err(Flow::End),
            }
        }
    }

    /// Meldet ein Ereignis, ohne es zu verlieren und ohne das Senden zu
    /// blockieren: Bei vollem Puffer wird in kurzen Schritten gewartet und
    /// dazwischen weiter geschrieben (`io`) bzw. verworfen (`None`).
    fn emit(&mut self, mut io: Option<&mut Dev>, event: PortEvent) -> Result<(), Flow> {
        let mut event = event;
        loop {
            match self.ev.try_send(event) {
                Ok(()) => return Ok(()),
                Err(TrySendError::Closed(_)) => return Err(Flow::End),
                Err(TrySendError::Full(e)) => {
                    event = e;
                    self.pump(io.as_deref_mut())?;
                    std::thread::sleep(POLL_STEP);
                }
            }
        }
    }

    /// Diagnose: bei vollem Puffer verwerfen.
    fn diagnose(&self, reason: String, raw: Vec<u8>) -> Result<(), Flow> {
        match self.ev.try_send(PortEvent::Dropped { reason, raw }) {
            Err(TrySendError::Closed(_)) => Err(Flow::End),
            _ => Ok(()),
        }
    }

    fn session(&mut self, io: &mut Dev) -> Flow {
        loop {
            match self.session_inner(io) {
                Err(Flow::Reinit) => {
                    let reason = format!(
                        "TNC an {} hat den KISS-Modus verlassen (cmd:) – schalte erneut ein",
                        self.cfg.device
                    );
                    if let Err(flow) = self.emit(Some(io), PortEvent::Down { reason }) {
                        return flow;
                    }
                }
                Err(flow) => return flow,
                Ok(never) => match never {},
            }
        }
    }

    /// Sendet die TNC-Parameter, falls eingestellt (den neuesten Stand).
    fn send_params(&mut self, io: &mut Dev) -> Result<(), Flow> {
        self.cfg.tnc = self.live.borrow_and_update().tnc;
        let Some(p) = self.cfg.tnc else {
            return Ok(());
        };
        for f in kiss_param_frames(self.cfg.channel, &p) {
            if let Err(e) = io.write_all(&f).and_then(|()| io.flush()) {
                return Err(Flow::Lost(format!(
                    "Schreibfehler an {} (TNC-Parameter): {e} – Gerät getrennt?",
                    self.cfg.device
                )));
            }
        }
        Ok(())
    }

    /// Kenwood: Steht `cmd:` seit `reinit_quiet` ohne folgendes `C0`, ist der
    /// TNC im Befehlsmodus. Höchstens alle `reinit_gap` neu einschalten.
    fn left_kiss(&self, decoder: &KissDecoder, seen: &mut Option<Instant>) -> bool {
        if self.cfg.init != KissInit::Kenwood {
            return false;
        }
        let tail = decoder.since_last_fend();
        if !tail.windows(4).any(|w| w == b"cmd:") {
            *seen = None;
            return false;
        }
        let since = *seen.get_or_insert_with(Instant::now);
        if since.elapsed() < self.timing.reinit_quiet {
            return false;
        }
        let throttled = self
            .last_reinit
            .is_some_and(|t| t.elapsed() < self.timing.reinit_gap);
        !throttled
    }

    fn session_inner(&mut self, io: &mut Dev) -> Result<std::convert::Infallible, Flow> {
        self.init(io)?;
        self.send_params(io)?;
        self.emit(Some(io), PortEvent::Up)?;
        // Erst nach der Einschaltfolge dekodieren: frischer Decoder.
        let mut decoder = KissDecoder::new(self.cfg.channel);
        let mut buf = vec![0u8; 4096];
        let mut dropped: u32 = 0;
        // Seit wann `cmd:` ohne folgendes `C0` steht.
        let mut cmd_seen: Option<Instant> = None;
        loop {
            // Geänderte Parameter gleich senden, nicht erst mit einem Frame.
            if self.live.has_changed().unwrap_or(false) {
                self.send_params(io)?;
            }
            self.pump(Some(io))?;
            if self.ev.is_closed() {
                return Err(Flow::End);
            }
            if self.left_kiss(&decoder, &mut cmd_seen) {
                self.last_reinit = Some(Instant::now());
                return Err(Flow::Reinit);
            }
            let n = match io.read(&mut buf) {
                Ok(0) => {
                    std::thread::sleep(POLL_STEP);
                    continue;
                }
                Ok(n) => n,
                Err(e) if is_idle(&e) => continue,
                Err(e) => {
                    return Err(Flow::Lost(format!(
                        "Lesefehler an {}: {e} – Gerät getrennt?",
                        self.cfg.device
                    )))
                }
            };
            for item in decoder.push(&buf[..n]) {
                match item {
                    KissItem::Frame(frame) => {
                        dropped = 0;
                        self.emit(Some(io), PortEvent::Frame(frame))?;
                    }
                    other => {
                        dropped = dropped.saturating_add(1);
                        if !should_report(dropped) {
                            continue;
                        }
                        let reason = match other {
                            KissItem::Other { cmd, .. } if cmd & 0x0F == 0 => {
                                format!("KISS-Rahmen Kanal {} verworfen", cmd >> 4)
                            }
                            KissItem::Other { cmd, .. } => {
                                format!("KISS-Befehl 0x{cmd:02X} verworfen")
                            }
                            _ => "KISS-Rahmen zu lang oder fehlerhaft verworfen".into(),
                        };
                        self.diagnose(reason, Vec::new())?;
                    }
                }
            }
        }
    }

    /// Führt die Einschaltfolge aus. Alles, was der TNC währenddessen sendet
    /// (Echo, „cmd:“), wird verworfen und nur als Diagnose gemeldet; gesendete
    /// Frames werden verworfen (der TNC ist noch nicht im KISS-Modus).
    fn init(&mut self, io: &mut Dev) -> Result<(), Flow> {
        let steps = init_sequence(&self.cfg);
        if steps.is_empty() {
            return Ok(());
        }
        let mut chatter = Vec::new();
        let mut buf = [0u8; 512];
        // Zuletzt geschriebener Befehl und die Antwort darauf.
        let mut last: Vec<u8> = Vec::new();
        let mut reply: Vec<u8> = Vec::new();
        let kenwood_tn = self.cfg.init == KissInit::KenwoodTn;
        let mut report = DeviceReport::default();
        for step in steps {
            match step {
                InitStep::Write(bytes) => {
                    last.clone_from(&bytes);
                    reply.clear();
                    if let Err(e) = io.write_all(&bytes).and_then(|()| io.flush()) {
                        return Err(Flow::Lost(format!(
                            "Schreibfehler an {} (Einschaltfolge): {e} – Gerät getrennt?",
                            self.cfg.device
                        )));
                    }
                }
                InitStep::Pause(d) => {
                    let deadline = Instant::now() + d.min(self.timing.max_init_pause);
                    // Mindestens einmal lesen, auch bei sehr kurzer Pause.
                    loop {
                        self.pump(None)?;
                        if self.ev.is_closed() {
                            return Err(Flow::End);
                        }
                        match io.read(&mut buf) {
                            Ok(0) => std::thread::sleep(POLL_STEP.min(d)),
                            Ok(n) => {
                                if chatter.len() < 4096 {
                                    chatter.extend_from_slice(&buf[..n]);
                                }
                                if reply.len() < 256 {
                                    reply.extend_from_slice(&buf[..n]);
                                }
                            }
                            Err(e) if is_idle(&e) => {}
                            Err(e) => {
                                return Err(Flow::Lost(format!(
                                    "Lesefehler an {} (Einschaltfolge): {e} – Gerät getrennt?",
                                    self.cfg.device
                                )))
                            }
                        }
                        if Instant::now() >= deadline {
                            break;
                        }
                    }
                    if kenwood_tn {
                        report.take(&last, &reply);
                    }
                    if kenwood_tn && tn_refused(&last, &reply) {
                        // Am TH-D75 erlebt: hängt der TNC (Anzeige „STA“, kein
                        // Empfang), lehnt das Gerät „TN 2,x“ mit „N“ ab und hilft
                        // nur ein Neustart des Funkgeräts.
                        let text = format!(
                            "TNC an {} lässt sich nicht einschalten (Antwort „N“ auf „TN“) – \
                             Funkgerät aus- und wieder einschalten",
                            self.cfg.device
                        );
                        if self.last_init_error.as_deref() != Some(text.as_str()) {
                            self.last_init_error = Some(text.clone());
                            self.emit(None, PortEvent::Device(report))?;
                            self.emit(None, PortEvent::Error(PortError::Device(text.clone())))?;
                        }
                        return Err(Flow::Lost(text));
                    }
                }
            }
        }
        self.last_init_error = None;
        if kenwood_tn {
            self.emit(None, PortEvent::Device(report))?;
        }
        if !chatter.is_empty() {
            let raw = chatter[..chatter.len().min(RAW_CAP)].to_vec();
            self.diagnose(
                format!(
                    "TNC-Antwort während der Einschaltfolge: {}",
                    chatter_text(&chatter)
                ),
                raw,
            )?;
        }
        Ok(())
    }
}

/// Hat das Gerät den PC-Befehl `TN …` mit `N` („nicht möglich“) abgelehnt?
/// Bestätigt wird er mit dem Echo, z. B. `TN 2,0`.
fn tn_refused(cmd: &[u8], reply: &[u8]) -> bool {
    cmd.starts_with(b"TN ")
        && reply
            .split(|&b| b == b'\r' || b == b'\n')
            .any(|line| line == b"N")
}

/// Lese-Frist abgelaufen o. Ä.: keine Daten, kein Fehler.
fn is_idle(e: &io::Error) -> bool {
    matches!(
        e.kind(),
        io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock | io::ErrorKind::Interrupted
    )
}

/// Lesbare Kurzform der TNC-Antworten: Zeilenumbrüche als Leerzeichen,
/// sonstige Steuerzeichen und Nicht-ASCII als `·`, höchstens 200 Zeichen.
fn chatter_text(bytes: &[u8]) -> String {
    let s: String = bytes
        .iter()
        .map(|&b| match b {
            b'\r' | b'\n' | b'\t' => ' ',
            0x20..=0x7E => b as char,
            _ => '·',
        })
        .collect();
    let s = s.split_whitespace().collect::<Vec<_>>().join(" ");
    s.chars().take(200).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::VecDeque;
    use std::sync::atomic::{AtomicU32, Ordering};
    use std::sync::{Arc, Mutex};
    use tokio::time::timeout;

    fn cfg(init: KissInit) -> KissSerialConfig {
        KissSerialConfig {
            id: PortId(3),
            device: "COM5".into(),
            baud: 9600,
            channel: 0,
            init,
            init_lines: Vec::new(),
            exit_kiss: false,
            data_band: 0,
            radio_baud: 1200,
            tnc: None,
        }
    }

    fn fast() -> KissSerialTiming {
        KissSerialTiming {
            reopen: Duration::from_millis(50),
            max_init_pause: Duration::from_millis(10),
            reinit_quiet: Duration::from_millis(100),
            reinit_gap: Duration::from_secs(30),
            tx_drain_max: Duration::from_millis(50),
        }
    }

    #[test]
    fn tx_clock_estimates_airtime() {
        let t0 = Instant::now();
        let max = Duration::from_secs(10);
        let mut c = TxClock::default();
        assert_eq!(c.remaining(t0, max), Duration::ZERO);
        // DISC (16 Byte) bei 1200 Bd: TXDELAY 500 ms + 147 ms + Zuschlag 800 ms.
        c.sent(t0, 16, 1200, Duration::from_millis(500));
        let r = c.remaining(t0, max);
        assert!(
            r >= Duration::from_millis(1400) && r <= Duration::from_millis(1500),
            "{r:?}"
        );
        // Ein zweiter Frame während der Aussendung hängt sich ohne TXDELAY an.
        c.sent(t0, 256, 1200, Duration::from_millis(500));
        let r2 = c.remaining(t0, max);
        assert!(
            r2 > r + Duration::from_millis(1800) && r2 < r + Duration::from_millis(2000),
            "{r2:?}"
        );
        // Bei 9600 Bd kürzer; nach Ablauf null; Obergrenze greift.
        let mut f = TxClock::default();
        f.sent(t0, 256, 9600, Duration::ZERO);
        assert!(f.remaining(t0, max) < Duration::from_millis(1100));
        assert_eq!(
            f.remaining(t0 + Duration::from_secs(5), max),
            Duration::ZERO
        );
        assert_eq!(
            c.remaining(t0, Duration::from_secs(1)),
            Duration::from_secs(1)
        );
    }

    fn writes(steps: &[InitStep]) -> Vec<Vec<u8>> {
        steps
            .iter()
            .filter_map(|s| match s {
                InitStep::Write(b) => Some(b.clone()),
                InitStep::Pause(_) => None,
            })
            .collect()
    }

    /// Zwischen zwei Schreibschritten liegt immer eine Pause.
    fn pauses_between(steps: &[InitStep]) -> bool {
        steps
            .windows(2)
            .all(|w| !matches!(w, [InitStep::Write(_), InitStep::Write(_)]))
    }

    #[test]
    fn kenwood_sequence_1200() {
        let steps = init_sequence(&cfg(KissInit::Kenwood));
        assert_eq!(
            writes(&steps),
            vec![
                vec![0xC0, 0xFF, 0xC0],
                vec![0x03, 0x03, 0x03],
                b"\r".to_vec(),
                b"TC 1\r".to_vec(),
                b"TN 2,0\r".to_vec(),
                b"\r".to_vec(),
                b"HB 1200\r".to_vec(),
                b"KISS ON\r".to_vec(),
                b"RESTART\r".to_vec(),
            ]
        );
        assert!(pauses_between(&steps));
        assert!(matches!(steps.last(), Some(InitStep::Pause(_))));
    }

    #[test]
    fn kenwood_sequence_9600_band_b() {
        let mut c = cfg(KissInit::Kenwood);
        c.radio_baud = 9600;
        c.data_band = 1;
        let w = writes(&init_sequence(&c));
        assert_eq!(w[4], b"TN 2,1\r".to_vec());
        assert_eq!(w[6], b"HB 9600\r".to_vec());
    }

    #[test]
    fn none_sequence_empty() {
        let mut c = cfg(KissInit::None);
        c.init_lines = vec!["KISS ON".into()];
        assert!(init_sequence(&c).is_empty());
    }

    #[test]
    fn the_firmware_sequence() {
        let mut c = cfg(KissInit::TheFirmware);
        // Nur ein ESC-Befehl: Eine Zeile ohne ESC würde der TNC aussenden.
        assert_eq!(writes(&init_sequence(&c)), vec![b"\x18\x1b@K\r".to_vec()]);
        assert!(pauses_between(&init_sequence(&c)));
        assert!(exit_sequence(&c).is_empty());
        c.exit_kiss = true;
        assert_eq!(writes(&init_sequence(&c)), vec![b"\x18\x1b@K\r".to_vec()]);
        assert_eq!(writes(&exit_sequence(&c)), vec![KISS_EXIT.to_vec()]);
    }

    #[test]
    fn custom_lines_with_cr() {
        let mut c = cfg(KissInit::Custom);
        c.init_lines = vec!["KISS ON".into(), "  ".into(), "RESTART\r\n".into()];
        let steps = init_sequence(&c);
        assert_eq!(
            writes(&steps),
            vec![b"KISS ON\r".to_vec(), b"RESTART\r".to_vec()]
        );
        assert!(pauses_between(&steps));
    }

    #[test]
    fn kenwood_tn_sequence_band_and_speed() {
        let steps = init_sequence(&cfg(KissInit::KenwoodTn));
        assert_eq!(
            writes(&steps),
            vec![
                vec![0xC0, 0xFF, 0xC0],
                b"\r".to_vec(),
                b"ID\r".to_vec(),
                b"FV\r".to_vec(),
                b"BY 0\r".to_vec(),
                b"AS 0\r".to_vec(),
                b"TN 2,0\r".to_vec(),
            ]
        );
        assert!(pauses_between(&steps));
        assert!(matches!(steps.last(), Some(InitStep::Pause(_))));

        let mut c = cfg(KissInit::KenwoodTn);
        c.data_band = 1;
        c.radio_baud = 9600;
        c.channel = 1;
        let w = writes(&init_sequence(&c));
        assert_eq!(w[4], b"BY 1\r".to_vec());
        assert_eq!(w[5], b"AS 1\r".to_vec());
        assert_eq!(w[6], b"TN 2,1\r".to_vec());
        // Ungültiges Band wird zu B, nie zu einem anderen TN-Wert.
        c.data_band = 7;
        assert_eq!(writes(&init_sequence(&c))[6], b"TN 2,1\r".to_vec());
    }

    #[test]
    fn custom_with_exit_flag_leaves_kiss_first() {
        let mut c = cfg(KissInit::Custom);
        c.init_lines = vec!["TN 2,0".into()];
        c.exit_kiss = true;
        let steps = init_sequence(&c);
        assert_eq!(
            writes(&steps),
            vec![vec![0xC0, 0xFF, 0xC0], b"\r".to_vec(), b"TN 2,0\r".to_vec()]
        );
        assert!(pauses_between(&steps));
    }

    #[test]
    fn exit_only_for_kenwood_or_flag() {
        let exit = vec![vec![0xC0, 0xFF, 0xC0]];
        // TH-D72: KISS verlassen und TNC ausschalten.
        let d72 = exit_sequence(&cfg(KissInit::Kenwood));
        assert_eq!(
            writes(&d72),
            vec![
                vec![0xC0, 0xFF, 0xC0],
                b"\r".to_vec(),
                b"TC 1\r".to_vec(),
                b"TN 0,0\r".to_vec(),
            ]
        );
        assert!(pauses_between(&d72));
        assert_eq!(writes(&exit_sequence(&cfg(KissInit::KenwoodTn))), exit);
        assert!(exit_sequence(&cfg(KissInit::None)).is_empty());
        assert!(exit_sequence(&cfg(KissInit::Custom)).is_empty());
        let mut c = cfg(KissInit::Custom);
        c.exit_kiss = true;
        assert_eq!(writes(&exit_sequence(&c)), exit);
        let mut c = cfg(KissInit::None);
        c.exit_kiss = true;
        assert_eq!(writes(&exit_sequence(&c)), exit);
    }

    #[test]
    fn open_failure_kinds() {
        let text = |kind: io::ErrorKind, unix: bool| match open_error(
            "/dev/ttyACM0",
            &io::Error::new(kind, "x"),
            unix,
        ) {
            PortError::Device(t) => t,
            e => panic!("unerwartet: {e:?}"),
        };
        let t = text(io::ErrorKind::NotFound, true);
        assert!(
            t.contains("nicht gefunden") && t.contains("/dev/ttyACM0"),
            "{t}"
        );
        let t = text(io::ErrorKind::PermissionDenied, true);
        assert!(t.contains("Berechtigung") && t.contains("dialout"), "{t}");
        // Windows: „Zugriff verweigert“ heißt belegt, kein dialout-Hinweis.
        let t = text(io::ErrorKind::PermissionDenied, false);
        assert!(t.contains("belegt") && !t.contains("dialout"), "{t}");
        let t = text(io::ErrorKind::ResourceBusy, true);
        assert!(t.contains("belegt"), "{t}");
        let t = text(io::ErrorKind::InvalidInput, false);
        assert!(t.contains("lässt sich nicht öffnen"), "{t}");
    }

    /// Zustand des Fake-Geräts.
    #[derive(Default)]
    struct FakeState {
        /// Was der Port lesen wird.
        to_port: VecDeque<u8>,
        /// Was der Port geschrieben hat.
        written: Vec<u8>,
        /// Je Schreibvorgang die nächste Antwort des „TNC“.
        replies: VecDeque<Vec<u8>>,
        /// Lesen und Schreiben scheitern (Gerät abgezogen).
        fail: Option<io::ErrorKind>,
    }

    #[derive(Clone, Default)]
    struct Fake(Arc<Mutex<FakeState>>);

    impl Fake {
        fn feed(&self, bytes: &[u8]) {
            self.0.lock().unwrap().to_port.extend(bytes);
        }
        fn written(&self) -> Vec<u8> {
            self.0.lock().unwrap().written.clone()
        }
    }

    impl Read for Fake {
        fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
            let mut s = self.0.lock().unwrap();
            if let Some(k) = s.fail {
                return Err(io::Error::from(k));
            }
            if s.to_port.is_empty() {
                drop(s);
                std::thread::sleep(Duration::from_millis(2));
                return Err(io::Error::from(io::ErrorKind::TimedOut));
            }
            let n = buf.len().min(s.to_port.len());
            for b in buf.iter_mut().take(n) {
                *b = s.to_port.pop_front().unwrap();
            }
            Ok(n)
        }
    }

    impl Write for Fake {
        fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
            let mut s = self.0.lock().unwrap();
            if let Some(k) = s.fail {
                return Err(io::Error::from(k));
            }
            s.written.extend_from_slice(buf);
            if let Some(r) = s.replies.pop_front() {
                s.to_port.extend(r);
            }
            Ok(buf.len())
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    fn spawn_fake(c: KissSerialConfig, fake: Fake) -> (PortHandle, std::thread::JoinHandle<()>) {
        let (h, t) = spawn_thread(c, fast(), move || {
            Ok(Box::new(fake.clone()) as Box<dyn SerialIo>)
        });
        (h, t.expect("Thread nicht gestartet"))
    }

    async fn next(h: &mut PortHandle) -> PortEvent {
        timeout(Duration::from_secs(5), h.rx.recv())
            .await
            .expect("Timeout")
            .expect("Kanal geschlossen")
    }

    /// Wartet, bis `cond` gilt.
    async fn until(mut cond: impl FnMut() -> bool) {
        let deadline = Instant::now() + Duration::from_secs(5);
        while !cond() {
            assert!(Instant::now() < deadline, "Bedingung tritt nicht ein");
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    }

    /// Wartet auf das Ende des Threads (genau ein `join`) und verlangt, dass
    /// es keine Panik war.
    async fn ends_cleanly(t: std::thread::JoinHandle<()>) {
        until(|| t.is_finished()).await;
        assert!(t.join().is_ok(), "Port-Thread mit Panik beendet");
    }

    #[tokio::test]
    async fn fake_device_frames_roundtrip() {
        let fake = Fake::default();
        let (mut h, t) = spawn_fake(cfg(KissInit::None), fake.clone());
        assert_eq!(next(&mut h).await, PortEvent::Up);

        let frame = vec![0x82, 0xC0, 0xDB, 0x03, 0xF0];
        h.tx.send(frame.clone()).await.unwrap();
        let expected = kiss_encode(0, &frame);
        until(|| fake.written() == expected).await;

        let mut raw = kiss_encode(1, b"fremd");
        raw.extend(kiss_encode(0, &[0xC0, 0xDB, 0x01]));
        fake.feed(&raw);
        match next(&mut h).await {
            PortEvent::Dropped { reason, .. } => {
                assert_eq!(reason, "KISS-Rahmen Kanal 1 verworfen")
            }
            e => panic!("unerwartet: {e:?}"),
        }
        assert_eq!(next(&mut h).await, PortEvent::Frame(vec![0xC0, 0xDB, 0x01]));
        drop(h);
        ends_cleanly(t).await;
        // Ohne Kenwood/exit_kiss keine Ausstiegsfolge.
        assert_eq!(fake.written(), expected);
    }

    #[tokio::test]
    async fn tnc_chatter_during_init_is_not_a_frame() {
        let fake = Fake::default();
        {
            let mut s = fake.0.lock().unwrap();
            // Echo der Befehle, „cmd:“-Prompts und sogar ein gültig aussehender
            // KISS-Rahmen: alles während der Einschaltfolge, nichts davon ist ein Frame.
            let mut first = vec![0xC0, 0xFF, 0xC0];
            first.extend(b"cmd:\r\n");
            first.extend(kiss_encode(0, b"kein frame"));
            s.replies = VecDeque::from(vec![
                first,
                b"cmd:\r\n".to_vec(),
                b"HB 1200\r\ncmd:\r\n".to_vec(),
                b"cmd:\r\nKISS ON\r\n".to_vec(),
                [b"RESTART\r\n".as_slice(), &kiss_encode(0, b"auch nicht")].concat(),
            ]);
        }
        let (mut h, t) = spawn_fake(cfg(KissInit::Kenwood), fake.clone());
        match next(&mut h).await {
            PortEvent::Dropped { reason, raw } => {
                assert!(reason.starts_with("TNC-Antwort"), "{reason}");
                assert!(
                    reason.contains("cmd:") && reason.contains("KISS ON"),
                    "{reason}"
                );
                assert!(raw.len() <= RAW_CAP);
            }
            e => panic!("unerwartet: {e:?}"),
        }
        assert_eq!(next(&mut h).await, PortEvent::Up);
        let mut expected = Vec::new();
        for step in init_sequence(&cfg(KissInit::Kenwood)) {
            if let InitStep::Write(b) = step {
                expected.extend(b);
            }
        }
        assert_eq!(fake.written(), expected);

        fake.feed(&kiss_encode(0, b"echt"));
        assert_eq!(next(&mut h).await, PortEvent::Frame(b"echt".to_vec()));
        drop(h);
        ends_cleanly(t).await;
    }

    #[test]
    fn tn_refusal_detected() {
        assert!(tn_refused(b"TN 2,0\r", b"N\r"));
        assert!(tn_refused(b"TN 2,1\r", b"\r\nN\r\n"));
        assert!(!tn_refused(b"TN 2,0\r", b"TN 2,0\r"));
        assert!(!tn_refused(b"TN 2,0\r", b""));
        assert!(!tn_refused(b"AS 1\r", b"N\r"));
        assert!(!tn_refused(b"TN 2,0\r", b"NO\r"));
    }

    #[tokio::test]
    async fn d75_tnc_refusing_tn_is_reported_not_up() {
        // Mitschnitt am hängenden TH-D75 (06.12.2026): „TN 2,0“ → „N“.
        let fake = Fake::default();
        fake.0.lock().unwrap().replies = VecDeque::from(vec![
            Vec::new(),
            b"?\r".to_vec(),
            b"ID TH-D75\r".to_vec(),
            b"FV 1.03\r".to_vec(),
            b"BY 0,0\r".to_vec(),
            b"AS 0\r".to_vec(),
            b"N\r".to_vec(),
        ]);
        let (mut h, t) = spawn_fake(cfg(KissInit::KenwoodTn), fake.clone());
        // Zuerst, was das Gerät gemeldet hat: Kanal frei, TNC abgelehnt.
        assert_eq!(
            next(&mut h).await,
            PortEvent::Device(DeviceReport {
                model: Some("TH-D75".into()),
                firmware: Some("1.03".into()),
                radio_baud: Some(1200),
                band: Some(0),
                busy: Some(false),
                tnc_on: Some(false),
            })
        );
        match next(&mut h).await {
            PortEvent::Error(PortError::Device(text)) => {
                assert!(text.contains("lässt sich nicht einschalten"), "{text}");
                assert!(text.contains("COM5"), "{text}");
            }
            e => panic!("unerwartet: {e:?}"),
        }
        match next(&mut h).await {
            PortEvent::Down { reason } => {
                assert!(
                    reason.contains("Funkgerät aus- und wieder einschalten"),
                    "{reason}"
                )
            }
            e => panic!("unerwartet: {e:?}"),
        }
        // Nächster Versuch: keine Ablehnung (und keine Antworten) → bereit.
        assert_eq!(
            next(&mut h).await,
            PortEvent::Device(DeviceReport::default())
        );
        assert_eq!(next(&mut h).await, PortEvent::Up);
        drop(h);
        ends_cleanly(t).await;
    }

    #[tokio::test]
    async fn d75_reports_device_before_up() {
        let fake = Fake::default();
        fake.0.lock().unwrap().replies = VecDeque::from(vec![
            Vec::new(),
            b"?\r".to_vec(),
            b"ID TH-D75\r".to_vec(),
            b"FV 1.03\r".to_vec(),
            b"BY 1,1\r".to_vec(),
            b"AS 1\r".to_vec(),
            b"TN 2,1\r".to_vec(),
        ]);
        let mut c = cfg(KissInit::KenwoodTn);
        c.data_band = 1;
        c.radio_baud = 9600;
        let (mut h, t) = spawn_fake(c, fake.clone());
        assert_eq!(
            next(&mut h).await,
            PortEvent::Device(DeviceReport {
                model: Some("TH-D75".into()),
                firmware: Some("1.03".into()),
                radio_baud: Some(9600),
                band: Some(1),
                busy: Some(true),
                tnc_on: Some(true),
            })
        );
        // Die Antworten erscheinen weiterhin als Debug-Text.
        assert!(matches!(next(&mut h).await, PortEvent::Dropped { .. }));
        assert_eq!(next(&mut h).await, PortEvent::Up);
        drop(h);
        ends_cleanly(t).await;
    }

    #[test]
    fn device_report_ignores_unknown_and_question_marks() {
        let mut r = DeviceReport::default();
        r.take(b"ID\r", b"?\r");
        r.take(b"FV\r", b"");
        r.take(b"BY 0\r", b"BY 0\r");
        r.take(b"AS 0\r", b"AS 7\r");
        r.take(b"TN 2,0\r", b"TN 0,0\r");
        assert_eq!(r, DeviceReport::default());
        // Echo mit Zeilenende CR LF und Vorspann.
        r.take(b"ID\r", b"\r\nID TH-D74\r\n");
        assert_eq!(r.model.as_deref(), Some("TH-D74"));
        r.take(b"TN 2,0\r", b"N\r\n");
        assert_eq!(r.tnc_on, Some(false));
    }

    #[tokio::test]
    async fn tnc_params_sent_after_init() {
        let fake = Fake::default();
        let mut c = cfg(KissInit::Custom);
        c.init_lines = vec!["KISS ON".into()];
        c.channel = 2;
        c.tnc = Some(TncParams::default());
        let (mut h, t) = spawn_fake(c, fake.clone());
        assert_eq!(next(&mut h).await, PortEvent::Up);
        let mut expected = b"KISS ON\r".to_vec();
        for f in kiss_param_frames(2, &TncParams::default()) {
            expected.extend(f);
        }
        assert_eq!(fake.written(), expected);
        // Nach „KISS ON\r“ (8 Byte) zuerst TXDELAY 300 ms auf Kanal 2.
        assert_eq!(&fake.written()[8..12], &[0xC0, 0x21, 30, 0xC0]);
        drop(h);
        ends_cleanly(t).await;
    }

    #[tokio::test]
    async fn changed_tnc_params_sent_without_reopen() {
        let fake = Fake::default();
        let mut c = cfg(KissInit::Custom);
        c.init_lines = vec!["KISS ON".into()];
        let (mut h, t) = spawn_fake(c, fake.clone());
        assert_eq!(next(&mut h).await, PortEvent::Up);
        let p = TncParams {
            persist: 192,
            ..Default::default()
        };
        h.live.as_ref().unwrap().send_replace(LiveParams {
            tnc: Some(p),
            tx_level: 0,
        });
        // Einschaltfolge nur einmal, danach nur die Parameter.
        let mut want = b"KISS ON\r".to_vec();
        want.extend(kiss_param_frames(0, &p).concat());
        until(|| fake.written() == want).await;
        assert!(h.rx.try_recv().is_err());
        drop(h);
        ends_cleanly(t).await;
    }

    #[tokio::test]
    async fn kenwood_reinit_after_cmd_prompt() {
        let fake = Fake::default();
        let (mut h, t) = spawn_fake(cfg(KissInit::Kenwood), fake.clone());
        assert_eq!(next(&mut h).await, PortEvent::Up);
        let once = fake.written().len();
        // Ein Datenrahmen mit „cmd:“ im Text ist kein Ausstieg.
        fake.feed(&kiss_encode(0, b"cmd: kein Ausstieg"));
        assert_eq!(
            next(&mut h).await,
            PortEvent::Frame(b"cmd: kein Ausstieg".to_vec())
        );
        // Gerät aus/ein: Klartext-Prompt ohne folgendes C0.
        fake.feed(b"\r\ncmd:");
        match next(&mut h).await {
            PortEvent::Down { reason } => {
                assert!(reason.contains("KISS-Modus verlassen"), "{reason}")
            }
            e => panic!("unerwartet: {e:?}"),
        }
        assert_eq!(next(&mut h).await, PortEvent::Up);
        // Die Einschaltfolge lief ein zweites Mal am offenen Gerät.
        assert_eq!(fake.written().len(), 2 * once);
        // Erneuter Prompt innerhalb der Drossel: kein weiteres Einschalten.
        fake.feed(b"\r\ncmd:");
        tokio::time::sleep(Duration::from_millis(400)).await;
        assert_eq!(fake.written().len(), 2 * once);
        // Empfang läuft weiter.
        fake.feed(&kiss_encode(0, b"weiter"));
        assert_eq!(next(&mut h).await, PortEvent::Frame(b"weiter".to_vec()));
        drop(h);
        ends_cleanly(t).await;
    }

    #[tokio::test]
    async fn no_reinit_without_kenwood() {
        let fake = Fake::default();
        let (mut h, t) = spawn_fake(cfg(KissInit::None), fake.clone());
        assert_eq!(next(&mut h).await, PortEvent::Up);
        fake.feed(b"\r\ncmd:");
        tokio::time::sleep(Duration::from_millis(400)).await;
        assert!(h.rx.try_recv().is_err());
        assert!(fake.written().is_empty());
        drop(h);
        ends_cleanly(t).await;
    }

    #[tokio::test]
    async fn read_error_reports_and_reopens() {
        let fakes: Arc<Mutex<Vec<Fake>>> = Arc::default();
        let calls = Arc::new(AtomicU32::new(0));
        let opener = {
            let (fakes, calls) = (Arc::clone(&fakes), Arc::clone(&calls));
            move || -> io::Result<Box<dyn SerialIo>> {
                // 1. Öffnen gelingt, 2. Gerät fehlt, danach wieder da.
                if calls.fetch_add(1, Ordering::SeqCst) == 1 {
                    return Err(io::Error::from(io::ErrorKind::NotFound));
                }
                let f = Fake::default();
                fakes.lock().unwrap().push(f.clone());
                Ok(Box::new(f))
            }
        };
        let (mut h, t) = spawn_thread(cfg(KissInit::None), fast(), opener);
        let t = t.unwrap();
        assert_eq!(next(&mut h).await, PortEvent::Up);
        fakes.lock().unwrap()[0].0.lock().unwrap().fail = Some(io::ErrorKind::BrokenPipe);
        match next(&mut h).await {
            PortEvent::Down { reason } => {
                assert!(reason.starts_with("Lesefehler an COM5"), "{reason}")
            }
            e => panic!("unerwartet: {e:?}"),
        }
        match next(&mut h).await {
            PortEvent::Error(PortError::Device(text)) => {
                assert!(text.contains("nicht gefunden"), "{text}")
            }
            e => panic!("unerwartet: {e:?}"),
        }
        assert!(matches!(next(&mut h).await, PortEvent::Down { .. }));
        assert_eq!(next(&mut h).await, PortEvent::Up);
        assert_eq!(calls.load(Ordering::SeqCst), 3);
        // Neues Gerät arbeitet normal.
        let f = fakes.lock().unwrap()[1].clone();
        f.feed(&kiss_encode(0, b"wieder da"));
        assert_eq!(next(&mut h).await, PortEvent::Frame(b"wieder da".to_vec()));
        drop(h);
        ends_cleanly(t).await;
    }

    #[tokio::test]
    async fn repeated_open_error_reported_once() {
        let calls = Arc::new(AtomicU32::new(0));
        let opener = {
            let calls = Arc::clone(&calls);
            move || -> io::Result<Box<dyn SerialIo>> {
                calls.fetch_add(1, Ordering::SeqCst);
                Err(io::Error::from(io::ErrorKind::ResourceBusy))
            }
        };
        let (mut h, t) = spawn_thread(cfg(KissInit::None), fast(), opener);
        let t = t.unwrap();
        assert!(matches!(next(&mut h).await, PortEvent::Error(_)));
        for _ in 0..3 {
            assert!(matches!(next(&mut h).await, PortEvent::Down { .. }));
        }
        assert!(calls.load(Ordering::SeqCst) >= 3);
        // Ereignis-Empfänger weg, während der Port auf das Wiederöffnen wartet:
        // der Thread endet, auch wenn `tx` weiterlebt.
        let PortHandle { tx, rx, .. } = h;
        drop(rx);
        ends_cleanly(t).await;
        drop(tx);
    }

    #[tokio::test]
    async fn close_sends_exit_kiss() {
        let fake = Fake::default();
        let (mut h, t) = spawn_fake(cfg(KissInit::Kenwood), fake.clone());
        assert_eq!(next(&mut h).await, PortEvent::Up);
        let before = fake.written().len();
        let PortHandle { tx, mut rx, .. } = h;
        drop(tx);
        ends_cleanly(t).await;
        // TH-D72: KISS verlassen, dann den TNC ausschalten.
        assert_eq!(
            &fake.written()[before..],
            [&[0xC0, 0xFF, 0xC0][..], b"\r", b"TC 1\r", b"TN 0,0\r"].concat()
        );
        assert_eq!(rx.recv().await, None);
    }

    #[tokio::test]
    async fn frames_while_down_do_not_block() {
        let opener =
            || -> io::Result<Box<dyn SerialIo>> { Err(io::Error::from(io::ErrorKind::NotFound)) };
        let (mut h, t) = spawn_thread(cfg(KissInit::None), fast(), opener);
        let t = t.unwrap();
        assert!(matches!(next(&mut h).await, PortEvent::Error(_)));
        for i in 0..200u8 {
            timeout(Duration::from_secs(1), h.tx.send(vec![i; 3]))
                .await
                .expect("tx blockiert")
                .unwrap();
        }
        drop(h);
        ends_cleanly(t).await;
    }

    #[test]
    fn chatter_text_readable() {
        assert_eq!(
            chatter_text(b"\xC0\xFF\xC0cmd:\r\nKISS ON\r\n"),
            "···cmd: KISS ON"
        );
    }

    #[test]
    fn list_serial_ports_does_not_panic() {
        let _ = list_serial_ports();
    }
}
