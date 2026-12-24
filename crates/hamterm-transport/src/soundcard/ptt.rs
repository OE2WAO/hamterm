//! PTT (Sendetaste) über RTS, DTR, CI-V (ICOM, z. B. IC-705 über USB) oder
//! die GPIO-Pins einer CM108-kompatiblen Soundkarte (siehe [`super::cm108`]).
//!
//! Sicherheit: PTT darf nie hängen bleiben. Jede Implementierung schaltet
//! PTT im `Drop` aus (Fehler dort werden ignoriert); RTS/DTR sind beim
//! Öffnen aus.

use std::io::{self, Write};
use std::time::Duration;

/// Wie die Sendetaste betätigt wird.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(rename_all = "snake_case"))]
pub enum PttKind {
    /// Keine Steuerung (Funkgerät mit VOX o. Ä.).
    None,
    /// Leitung RTS der seriellen Schnittstelle.
    #[default]
    Rts,
    /// Leitung DTR der seriellen Schnittstelle.
    Dtr,
    /// CI-V-Befehl an ein ICOM-Funkgerät.
    Civ,
    /// GPIO-Pin einer CM108-kompatiblen USB-Soundkarte (HID).
    Cm108,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PttConfig {
    pub kind: PttKind,
    /// Serielle Schnittstelle, z. B. `COM5`, `/dev/ttyACM0`; bei CM108 die
    /// Kennung des HID-Geräts ([`super::cm108::HidPttDevice::id`]).
    pub device: String,
    /// CI-V-Adresse des Funkgeräts (IC-705: `0xA4`).
    pub civ_address: u8,
    /// Baudrate für CI-V (Vorgabe 115200).
    pub civ_baud: u32,
    /// GPIO-Pin bei CM108 (1 bis 8).
    pub gpio: u8,
}

impl PttConfig {
    /// Für Meldungen: die Schnittstelle, bei CM108 der GPIO-Pin (der
    /// Gerätepfad wäre unter Windows unlesbar lang).
    pub fn label(&self) -> String {
        match self.kind {
            PttKind::Cm108 => format!("CM108 GPIO {}", self.gpio),
            _ => self.device.clone(),
        }
    }
}

impl Default for PttConfig {
    fn default() -> Self {
        Self {
            kind: PttKind::Rts,
            device: String::new(),
            civ_address: 0xA4,
            civ_baud: 115_200,
            gpio: super::cm108::CM108_GPIO_DEFAULT,
        }
    }
}

/// Höchste Wartezeit eines Schreibaufrufs an der PTT-Schnittstelle (CI-V:
/// Befehl „Senden/Empfangen“). Bestimmt mit, wie lange die PTT nach dem
/// Schließen der Soundkarte höchstens noch an ist.
pub const PTT_SERIAL_TIMEOUT: Duration = Duration::from_millis(100);

/// Sendetaste. `set(true)` sendet, `set(false)` empfängt.
pub trait Ptt: Send {
    fn set(&mut self, on: bool) -> io::Result<()>;
}

/// Absenderadresse des PC im CI-V-Telegramm.
const CIV_CONTROLLER: u8 = 0xE0;

/// CI-V-Befehl „Senden/Empfangen“: `FE FE <Adresse> E0 1C 00 <01|00> FD`.
pub fn civ_ptt_command(address: u8, on: bool) -> [u8; 8] {
    [
        0xFE,
        0xFE,
        address,
        CIV_CONTROLLER,
        0x1C,
        0x00,
        u8::from(on),
        0xFD,
    ]
}

/// Kleine Schnittstelle zur seriellen Leitung, damit Tests ohne Gerät laufen.
pub(crate) trait PttSerial: Send {
    fn set_rts(&mut self, on: bool) -> io::Result<()>;
    fn set_dtr(&mut self, on: bool) -> io::Result<()>;
    fn write_bytes(&mut self, data: &[u8]) -> io::Result<()>;
    /// Eingegangene Bytes (Echo des Funkgeräts) verwerfen.
    fn discard_input(&mut self);
}

impl PttSerial for Box<dyn serialport::SerialPort> {
    fn set_rts(&mut self, on: bool) -> io::Result<()> {
        self.write_request_to_send(on).map_err(io::Error::other)
    }
    fn set_dtr(&mut self, on: bool) -> io::Result<()> {
        self.write_data_terminal_ready(on).map_err(io::Error::other)
    }
    fn write_bytes(&mut self, data: &[u8]) -> io::Result<()> {
        self.write_all(data)?;
        self.flush()
    }
    fn discard_input(&mut self) {
        // Das Echo darf weder den Schreibpuffer noch spätere Antworten stören.
        let _ = self.clear(serialport::ClearBuffer::Input);
    }
}

/// Ohne Wirkung.
struct NoPtt;

impl Ptt for NoPtt {
    fn set(&mut self, _on: bool) -> io::Result<()> {
        Ok(())
    }
}

#[derive(Clone, Copy)]
enum Line {
    Rts,
    Dtr,
}

/// PTT über eine Steuerleitung; die andere Leitung bleibt aus.
struct LinePtt<S: PttSerial> {
    port: S,
    line: Line,
}

impl<S: PttSerial> LinePtt<S> {
    /// Beide Leitungen aus; erst danach ist das Objekt benutzbar.
    fn new(mut port: S, line: Line) -> io::Result<Self> {
        port.set_rts(false)?;
        port.set_dtr(false)?;
        Ok(Self { port, line })
    }
}

impl<S: PttSerial> Ptt for LinePtt<S> {
    fn set(&mut self, on: bool) -> io::Result<()> {
        match self.line {
            Line::Rts => self.port.set_rts(on),
            Line::Dtr => self.port.set_dtr(on),
        }
    }
}

impl<S: PttSerial> Drop for LinePtt<S> {
    fn drop(&mut self) {
        let _ = self.set(false);
    }
}

/// PTT über CI-V. Die Antwort (`FB`) und das Echo des USB-Anschlusses werden
/// nicht abgewartet, sondern nur verworfen.
struct CivPtt<S: PttSerial> {
    port: S,
    address: u8,
}

impl<S: PttSerial> Ptt for CivPtt<S> {
    fn set(&mut self, on: bool) -> io::Result<()> {
        self.port.discard_input();
        let r = self.port.write_bytes(&civ_ptt_command(self.address, on));
        self.port.discard_input();
        r
    }
}

impl<S: PttSerial> Drop for CivPtt<S> {
    fn drop(&mut self) {
        let _ = self.set(false);
    }
}

fn open_serial(device: &str, baud: u32) -> io::Result<Box<dyn serialport::SerialPort>> {
    serialport::new(device, baud)
        .data_bits(serialport::DataBits::Eight)
        .parity(serialport::Parity::None)
        .stop_bits(serialport::StopBits::One)
        .flow_control(serialport::FlowControl::None)
        // Leitungen beim Öffnen nicht setzen: PTT soll aus bleiben.
        .dtr_on_open(false)
        .timeout(PTT_SERIAL_TIMEOUT)
        .open()
        .map_err(|e| crate::kiss_serial::to_io_error(device, e))
}

fn build_ptt<S: PttSerial + 'static>(cfg: &PttConfig, port: S) -> io::Result<Box<dyn Ptt>> {
    Ok(match cfg.kind {
        PttKind::None => Box::new(NoPtt),
        PttKind::Rts => Box::new(LinePtt::new(port, Line::Rts)?),
        PttKind::Dtr => Box::new(LinePtt::new(port, Line::Dtr)?),
        PttKind::Cm108 => {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "CM108 braucht ein HID-Gerät",
            ))
        }
        PttKind::Civ => {
            let mut p = CivPtt {
                port,
                address: cfg.civ_address,
            };
            p.set(false)?;
            Box::new(p)
        }
    })
}

/// Öffnet die PTT-Steuerung. PTT ist danach aus.
pub fn open_ptt(cfg: &PttConfig) -> io::Result<Box<dyn Ptt>> {
    match cfg.kind {
        PttKind::None => return Ok(Box::new(NoPtt)),
        PttKind::Cm108 => return super::cm108::open_cm108(&cfg.device, cfg.gpio),
        _ => {}
    }
    let baud = if cfg.kind == PttKind::Civ {
        cfg.civ_baud
    } else {
        9600
    };
    let port = open_serial(&cfg.device, baud)?;
    build_ptt(cfg, port)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Arc, Mutex};

    #[derive(Clone, Debug, PartialEq)]
    enum Ev {
        Rts(bool),
        Dtr(bool),
        Write(Vec<u8>),
        Discard,
    }

    #[derive(Clone, Default)]
    struct Fake(Arc<Mutex<Vec<Ev>>>);

    impl PttSerial for Fake {
        fn set_rts(&mut self, on: bool) -> io::Result<()> {
            self.0.lock().unwrap().push(Ev::Rts(on));
            Ok(())
        }
        fn set_dtr(&mut self, on: bool) -> io::Result<()> {
            self.0.lock().unwrap().push(Ev::Dtr(on));
            Ok(())
        }
        fn write_bytes(&mut self, d: &[u8]) -> io::Result<()> {
            self.0.lock().unwrap().push(Ev::Write(d.to_vec()));
            Ok(())
        }
        fn discard_input(&mut self) {
            self.0.lock().unwrap().push(Ev::Discard);
        }
    }

    fn cfg(kind: PttKind) -> PttConfig {
        PttConfig {
            kind,
            device: "X".into(),
            ..PttConfig::default()
        }
    }

    #[test]
    fn civ_command_bytes() {
        assert_eq!(
            civ_ptt_command(0xA4, true),
            [0xFE, 0xFE, 0xA4, 0xE0, 0x1C, 0x00, 0x01, 0xFD]
        );
        assert_eq!(
            civ_ptt_command(0xA4, false),
            [0xFE, 0xFE, 0xA4, 0xE0, 0x1C, 0x00, 0x00, 0xFD]
        );
    }

    #[test]
    fn rts_ptt_sets_only_rts() {
        let f = Fake::default();
        let mut p = build_ptt(&cfg(PttKind::Rts), f.clone()).unwrap();
        p.set(true).unwrap();
        p.set(false).unwrap();
        let ev = f.0.lock().unwrap().clone();
        // Beim Öffnen beide aus, danach nur RTS (Drop folgt erst später).
        assert_eq!(
            ev,
            [
                Ev::Rts(false),
                Ev::Dtr(false),
                Ev::Rts(true),
                Ev::Rts(false)
            ]
        );
    }

    #[test]
    fn dtr_ptt_sets_only_dtr() {
        let f = Fake::default();
        let mut p = build_ptt(&cfg(PttKind::Dtr), f.clone()).unwrap();
        p.set(true).unwrap();
        p.set(false).unwrap();
        let ev = f.0.lock().unwrap().clone();
        assert_eq!(
            ev,
            [
                Ev::Rts(false),
                Ev::Dtr(false),
                Ev::Dtr(true),
                Ev::Dtr(false)
            ]
        );
    }

    #[test]
    fn ptt_off_on_drop() {
        for kind in [PttKind::Rts, PttKind::Dtr, PttKind::Civ] {
            let f = Fake::default();
            let mut p = build_ptt(&cfg(kind), f.clone()).unwrap();
            p.set(true).unwrap();
            drop(p);
            let ev = f.0.lock().unwrap().clone();
            let last = ev
                .iter()
                .rev()
                .find(|e| !matches!(e, Ev::Discard))
                .unwrap()
                .clone();
            let off = match kind {
                PttKind::Rts => Ev::Rts(false),
                PttKind::Dtr => Ev::Dtr(false),
                _ => Ev::Write(civ_ptt_command(0xA4, false).to_vec()),
            };
            assert_eq!(last, off, "{kind:?}");
        }
    }

    #[test]
    fn civ_ptt_writes_command() {
        let f = Fake::default();
        let mut p = build_ptt(&cfg(PttKind::Civ), f.clone()).unwrap();
        p.set(true).unwrap();
        let ev = f.0.lock().unwrap().clone();
        assert!(ev.contains(&Ev::Write(civ_ptt_command(0xA4, true).to_vec())));
        // Echo wird verworfen, nicht abgewartet.
        assert!(ev.contains(&Ev::Discard));
    }

    #[test]
    fn none_ptt_does_nothing() {
        let mut p = open_ptt(&cfg(PttKind::None)).unwrap();
        p.set(true).unwrap();
    }

    #[test]
    fn label_names_gpio_for_cm108() {
        let mut c = cfg(PttKind::Rts);
        assert_eq!(c.label(), "X");
        c.kind = PttKind::Cm108;
        assert_eq!(c.label(), "CM108 GPIO 3");
    }

    #[test]
    fn open_missing_cm108_errors() {
        let c = PttConfig {
            device: "GIBT-ES-NICHT".into(),
            ..cfg(PttKind::Cm108)
        };
        assert!(open_ptt(&c).is_err());
    }

    #[test]
    fn open_missing_device_errors() {
        let c = PttConfig {
            kind: PttKind::Rts,
            device: "COM_GIBTS_NICHT".into(),
            ..PttConfig::default()
        };
        assert!(open_ptt(&c).is_err());
    }
}
