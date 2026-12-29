//! Einstellungen, gespeichert als `settings.toml` im Konfigurationsordner.

use std::collections::BTreeMap;
use std::io;
use std::path::Path;

use hamterm_ax25::{Callsign, LinkParams};
use hamterm_modem::{ModemMode, ModemParams};
use hamterm_transport::{
    AudioChannel, AxudpConfig, ExtModemConfig, ExtModemType, KissInit, KissSerialConfig,
    KissTcpConfig, LiveParams, ModemPortConfig, PortId, PttConfig, PttKind, SoundcardConfig,
    TncParams, ARDOP_ATTEMPTS_MAX, ARDOP_ATTEMPTS_MIN, ARDOP_BANDWIDTHS, ARDOP_DEFAULT_PORT,
    CM108_GPIO_MAX, TNC_TIME_MAX_MS, VARA_HF_BANDWIDTHS,
};
use serde::{Deserialize, Serialize};

use crate::text::Charset;

pub use crate::own_calls::{
    profile_label, validate_calls, CallSettings, IncomingMatch, ProfileId, SsidProfile,
};

pub use crate::aprs_settings::{AprsSettings, MapDef, MapSettings, MapSource};

pub const FILE_NAME: &str = "settings.toml";

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub station: Station,
    /// Eigene Rufzeichen mit SSID-Unterkonfigurationen.
    pub calls: Vec<CallSettings>,
    pub ports: Vec<PortSettings>,
    pub ui: UiSettings,
    pub monitor: MonitorSettings,
    /// Felder der Bake (Abschnitt `[beacon]`).
    pub beacon: BeaconSettings,
    /// APRS (Abschnitt `[aprs]`).
    pub aprs: AprsSettings,
    /// Karten für APRS (Abschnitt `[map]`).
    pub map: MapSettings,
    pub notify: NotifySettings,
    pub incoming: IncomingSettings,
    pub texts: TextSettings,
    pub diagnostics: DiagnosticsSettings,
    pub terminal: TerminalSettings,
    pub transfer: TransferSettings,
    pub advanced: AdvancedSettings,
    /// Hinweis auf neue Versionen (Abschnitt `[update]`).
    pub update: UpdateSettings,
    /// Hinweis aus `load` (fehlende/kaputte Datei); die Engine zeigt ihn
    /// beim Start als Debug-Eintrag im Monitor. Wird nicht gespeichert.
    #[serde(skip)]
    pub load_note: Option<String>,
    /// Altes oberstes `[mail]`, das beim Laden noch kein Rufzeichen vorfand;
    /// das erste Rufzeichen übernimmt es (siehe `adopt_pending_mail`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pending_mail: Option<MailSettings>,
    /// Rufzeichen, an das beim Laden ein altes `[mail]` ging. Gespeichert,
    /// bis die alten Mail-Zeilen ein Ziel haben (überlebt einen Start ohne
    /// Datenbank); danach gelöscht.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pending_mail_owner: Option<String>,
}

/// Abschnitt `[update]`: Hinweis auf neue Versionen.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct UpdateSettings {
    /// Einmal am Tag auf GitHub nachsehen (siehe [`crate::update`]).
    pub check: bool,
}

impl Default for UpdateSettings {
    fn default() -> Self {
        UpdateSettings { check: true }
    }
}

/// Erweiterte Einstellungen (Abschnitt `[advanced]`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct AdvancedSettings {
    /// hamterm-Modus anbieten: Kennzeile mit Fähigkeit `H`.
    pub hamterm_mode: bool,
    /// Notfallfunktionen (Abschnitt `[advanced.emergency]`).
    pub emergency: EmergencySettings,
}

impl Default for AdvancedSettings {
    fn default() -> Self {
        AdvancedSettings {
            hamterm_mode: true,
            emergency: EmergencySettings::default(),
        }
    }
}

/// Notfallfunktionen (Verschlüsselung): nur nach Freischaltung mit
/// bestätigtem Rechtshinweis erreichbar.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct EmergencySettings {
    /// Freigeschaltet; nur mit `legal_ack_at` gültig.
    pub enabled: bool,
    /// Zeitpunkt (Unix-Sekunden), zu dem der Rechtshinweis bestätigt wurde.
    pub legal_ack_at: Option<i64>,
    /// Verschlüsselungswunsch einer Gegenstelle ohne Rückfrage annehmen.
    pub auto_accept_encryption: bool,
}

impl EmergencySettings {
    /// Ohne bestätigten Rechtshinweis darf nichts freigeschaltet sein.
    pub fn validate(&self) -> Result<(), String> {
        if self.enabled && self.legal_ack_at.is_none() {
            return Err("Notfallfunktionen ohne bestätigten Rechtshinweis".into());
        }
        Ok(())
    }
}

/// Globale Schalter für alle eigenen Rufzeichen (`[station]`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Station {
    /// Bei einer zweiten Verbindung zur selben Gegenstelle auf demselben
    /// Port automatisch die nächste freie SSID nehmen.
    pub auto_ssid: bool,
    /// Bei eingehenden Verbindungen zuerst die hamterm-Kennzeile senden.
    /// Derzeit Pflicht: die Engine sendet sie immer, der Schalter ist gesperrt.
    pub send_sid: bool,
    /// Fernsteuerbefehle der Gegenstelle (`//INFO`, `//RT`, …) beantworten.
    pub remote_commands: bool,
    /// Standard-Unterkonfiguration (Vorauswahl „Von“); ihr Rufzeichen ist
    /// das Standard-Rufzeichen.
    pub default_profile: ProfileId,
}

impl Default for Station {
    fn default() -> Self {
        Station {
            auto_ssid: true,
            send_sid: true,
            remote_commands: true,
            default_profile: 0,
        }
    }
}

/// Vorgabetext für bekannte Stationen (Platzhalter englisch).
pub const DEFAULT_CTEXT_KNOWN: &str = "Hello %name%, welcome to %mycall% (hamterm %version%).
Last connection: %last_conn%
";
/// Vorgabetext für unbekannte Stationen.
pub const DEFAULT_CTEXT_UNKNOWN: &str = "Hello %call%, welcome to %mycall% (hamterm %version%).
";
/// Vorgabetext für `//INFO`.
pub const DEFAULT_INFO: &str =
    "Station %mycall%, op %myname%, QTH %myqth% (%mylocator%). hamterm %version%.
";
/// Vorgabetext für `//NEWS`.
pub const DEFAULT_NEWS: &str = "No news at %mycall%.
";
/// Abschiedstext für `//QUIT` bzw. `//BYE`.
pub const DEFAULT_BYE: &str = "73 %name%, thanks for the QSO. %mycall% disconnects.
";
/// Vorgabe der Mail-Signatur.
pub const DEFAULT_MAIL_SIGNATURE: &str = "73 de %mycall%
%myname%, %myqth% (%mylocator%)
";

/// Wer eingehende Verbindungen aufbauen darf.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AcceptMode {
    #[default]
    All,
    Known,
    None,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct IncomingSettings {
    pub accept: AcceptMode,
    /// Neuer eingehender Tab wird sofort aktiv.
    pub focus_tab: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct TextTemplate {
    pub enabled: bool,
    pub text: String,
}

impl Default for TextTemplate {
    fn default() -> Self {
        TextTemplate {
            enabled: true,
            text: String::new(),
        }
    }
}

/// Begrüßungstexte (CTEXT) für eingehende Verbindungen.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct TextSettings {
    pub ctext_known: TextTemplate,
    pub ctext_unknown: TextTemplate,
    /// Antwort auf `//INFO`.
    pub info: TextTemplate,
    /// Antwort auf `//NEWS`.
    pub news: TextTemplate,
    /// Abschiedstext vor dem Trennen durch `//QUIT` bzw. `//BYE`.
    pub bye: TextTemplate,
    /// Signatur, die ausgehenden Mails angehängt werden kann.
    pub mail_signature: TextTemplate,
}

impl Default for TextSettings {
    fn default() -> Self {
        TextSettings {
            ctext_known: TextTemplate {
                enabled: true,
                text: DEFAULT_CTEXT_KNOWN.into(),
            },
            ctext_unknown: TextTemplate {
                enabled: true,
                text: DEFAULT_CTEXT_UNKNOWN.into(),
            },
            info: TextTemplate {
                enabled: true,
                text: DEFAULT_INFO.into(),
            },
            news: TextTemplate {
                enabled: true,
                text: DEFAULT_NEWS.into(),
            },
            bye: TextTemplate {
                enabled: true,
                text: DEFAULT_BYE.into(),
            },
            mail_signature: TextTemplate {
                enabled: true,
                text: DEFAULT_MAIL_SIGNATURE.into(),
            },
        }
    }
}

/// Ein Port (Anbindung). Gespeichert immer in dieser Form; ältere Dateien
/// und Backups mit `axudp = { id, name, remote_host, remote_port, local_port }`
/// werden beim Laden zu `kind = { type = "axudp", ... }`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(try_from = "PortSettingsRepr")]
pub struct PortSettings {
    pub id: PortId,
    pub name: String,
    /// Ausgeschaltet: wird nicht geöffnet, beim Verbinden nicht wählbar.
    pub enabled: bool,
    pub kind: PortKind,
    pub link: LinkParams,
    pub tx_charset: Charset,
}

/// TNC-Parameter eines KISS-Ports. `use_device` (Vorgabe): hamterm sendet
/// nichts, es gelten die Einstellungen am Gerät bzw. in Direwolf.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct TncSettings {
    pub use_device: bool,
    pub txdelay_ms: u16,
    pub persist: u8,
    pub slottime_ms: u16,
    pub txtail_ms: u16,
    pub full_duplex: bool,
}

impl Default for TncSettings {
    fn default() -> Self {
        let d = TncParams::default();
        TncSettings {
            use_device: true,
            txdelay_ms: d.txdelay_ms,
            persist: d.persist,
            slottime_ms: d.slottime_ms,
            txtail_ms: d.txtail_ms,
            full_duplex: d.full_duplex,
        }
    }
}

impl TncSettings {
    /// Zu sendende Parameter; `None` bei „Parameter des Geräts verwenden“.
    pub fn params(&self) -> Option<TncParams> {
        (!self.use_device).then_some(TncParams {
            txdelay_ms: self.txdelay_ms,
            persist: self.persist,
            slottime_ms: self.slottime_ms,
            txtail_ms: self.txtail_ms,
            full_duplex: self.full_duplex,
        })
    }

    /// Die Werte unabhängig von `use_device` (Soundkarte: hamterm ist der
    /// TNC und wendet sie immer an).
    pub fn values(&self) -> TncParams {
        TncParams {
            txdelay_ms: self.txdelay_ms,
            persist: self.persist,
            slottime_ms: self.slottime_ms,
            txtail_ms: self.txtail_ms,
            full_duplex: self.full_duplex,
        }
    }
}

/// Verfahren eines Modems der Soundkarte (JSON/TOML: `"afsk"` | `"fsk"`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ModemModeSetting {
    /// Tonumtastung (Mitte und Shift einstellbar).
    #[default]
    Afsk,
    /// Direkte Frequenzumtastung (G3RUH), wahlweise mit Scrambler.
    Fsk,
}

/// Kennwerte eines Modems der Soundkarte. Gespeichert werden alle Felder,
/// auch die des gerade nicht gewählten Verfahrens (Töne bei FSK, Scrambler
/// bei AFSK), damit ein Wechsel hin und zurück nichts verliert. Gelesen wird
/// zusätzlich die alte Form `"afsk1200"` (AFSK 1200 Bd, 1700/1000 Hz).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(from = "ModemSettingsRepr")]
pub struct ModemSettings {
    pub mode: ModemModeSetting,
    pub baud: u32,
    /// Mittenfrequenz (AFSK).
    pub afsk_mid_hz: u32,
    /// Abstand der beiden Töne (AFSK).
    pub afsk_shift_hz: u32,
    /// G3RUH-Scrambler (FSK).
    pub scrambler: bool,
    /// Fehlerkorrektur beim Senden (FX.25): Prüfbyte je Block ([`FX25_CHECKS`]), 0 = aus.
    pub fx25: u8,
}

impl Default for ModemSettings {
    fn default() -> Self {
        ModemSettings {
            mode: ModemModeSetting::Afsk,
            baud: 1200,
            afsk_mid_hz: 1700,
            afsk_shift_hz: 1000,
            scrambler: true,
            fx25: 0,
        }
    }
}

impl ModemSettings {
    /// Kennwerte für das Modem; die Felder des anderen Verfahrens zählen nicht.
    pub fn params(&self) -> ModemParams {
        let mode = match self.mode {
            ModemModeSetting::Afsk => ModemMode::Afsk {
                mid_hz: self.afsk_mid_hz,
                shift_hz: self.afsk_shift_hz,
            },
            ModemModeSetting::Fsk => ModemMode::Fsk {
                scrambler: self.scrambler,
            },
        };
        ModemParams {
            mode,
            baud: self.baud,
        }
    }
}

/// Lese-Form von [`ModemSettings`]: alter Text oder neue Felder.
#[derive(Deserialize)]
#[serde(untagged)]
enum ModemSettingsRepr {
    Old(OldModem),
    New(ModemSettingsFields),
}

/// Alte Form (bis 0.9.3): nur AFSK 1200.
#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
enum OldModem {
    Afsk1200,
}

/// Neue Form; fehlende Felder bekommen die Vorgabe.
#[derive(Deserialize)]
#[serde(default)]
struct ModemSettingsFields {
    mode: ModemModeSetting,
    baud: u32,
    afsk_mid_hz: u32,
    afsk_shift_hz: u32,
    scrambler: bool,
    fx25: u8,
}

impl Default for ModemSettingsFields {
    fn default() -> Self {
        let d = ModemSettings::default();
        ModemSettingsFields {
            mode: d.mode,
            baud: d.baud,
            afsk_mid_hz: d.afsk_mid_hz,
            afsk_shift_hz: d.afsk_shift_hz,
            scrambler: d.scrambler,
            fx25: d.fx25,
        }
    }
}

impl From<ModemSettingsRepr> for ModemSettings {
    fn from(r: ModemSettingsRepr) -> Self {
        match r {
            ModemSettingsRepr::Old(OldModem::Afsk1200) => ModemSettings::default(),
            ModemSettingsRepr::New(f) => ModemSettings {
                mode: f.mode,
                baud: f.baud,
                afsk_mid_hz: f.afsk_mid_hz,
                afsk_shift_hz: f.afsk_shift_hz,
                scrambler: f.scrambler,
                fx25: f.fx25,
            },
        }
    }
}

/// Prüfbyte je FX.25-Block beim Senden; 0 = aus.
pub const FX25_CHECKS: [u8; 4] = [0, 16, 32, 64];
/// Grenzen der Modem-Baudrate.
pub const MODEM_BAUD_MIN: u32 = 50;
pub const MODEM_BAUD_MAX: u32 = 19_200;
/// Höchste FSK-Baudrate: der FSK-Empfänger braucht mindestens 4 Abtastwerte je Bit
/// (bei 48 kHz also höchstens 12000 Bd); 9600 ist die übliche Obergrenze.
pub const FSK_BAUD_MAX: u32 = 9600;
/// Grenzen der AFSK-Töne (Mitte ± Shift/2).
pub const AFSK_TONE_MIN_HZ: u32 = 100;
pub const AFSK_TONE_MAX_HZ: u32 = 6000;

/// Art des Ports. JSON/TOML: `{"type": "axudp" | "kiss_tcp" | "kiss_serial" |
/// "soundcard" | "soundcard_modem" | "external_modem", ...}`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum PortKind {
    /// AX.25 in UDP (HAMNET).
    Axudp {
        remote_host: String,
        remote_port: u16,
        local_port: u16,
        /// Leeres Datagramm nach 25 s Sendepause (NAT/Firewall offen halten); fehlt = an.
        #[serde(default = "enabled_default")]
        keepalive: bool,
    },
    /// KISS über TCP (z. B. Direwolf).
    KissTcp {
        #[serde(default = "default_kiss_host")]
        host: String,
        #[serde(default = "default_kiss_tcp_port")]
        port: u16,
        /// KISS-Kanal 0–15.
        #[serde(default)]
        channel: u8,
        #[serde(default)]
        tnc: TncSettings,
    },
    /// KISS an einer seriellen Schnittstelle (USB, Bluetooth-SPP).
    KissSerial {
        /// z. B. `COM5`, `/dev/ttyACM0`.
        #[serde(default)]
        device: String,
        /// Baudrate der Schnittstelle (nicht die Funk-Datenrate).
        #[serde(default = "default_serial_baud")]
        baud: u32,
        /// KISS-Kanal 0–15.
        #[serde(default)]
        channel: u8,
        #[serde(default)]
        init: KissInit,
        /// Befehlszeilen für `init = "custom"`.
        #[serde(default)]
        init_lines: Vec<String>,
        /// Beim Schließen `C0 FF C0` senden (bei `kenwood`/`kenwood_tn` immer).
        #[serde(default)]
        exit_kiss: bool,
        /// Datenband für `init = "kenwood_tn"`: 0 = A, 1 = B.
        #[serde(default)]
        data_band: u8,
        #[serde(default)]
        tnc: TncSettings,
    },
    /// Soundkarte als Modem; hamterm ist selbst der TNC. Dieser Port ist der
    /// Grundport des Kanals: Er hält Geräte, PTT und Kanalzugriff, sein Modem
    /// ist das erste des Kanals.
    Soundcard {
        #[serde(default)]
        input_device: String,
        #[serde(default)]
        output_device: String,
        #[serde(default)]
        channel: AudioChannel,
        #[serde(default)]
        modem: ModemSettings,
        /// Sendepegel 0–100.
        #[serde(default = "default_tx_level")]
        tx_level: u8,
        #[serde(default)]
        ptt: PttKind,
        /// Serielle Schnittstelle der PTT (RTS/DTR/CI-V), bei CM108 die
        /// Kennung des HID-Geräts.
        #[serde(default)]
        ptt_device: String,
        #[serde(default = "default_civ_address")]
        civ_address: u8,
        #[serde(default = "default_civ_baud")]
        civ_baud: u32,
        /// GPIO-Pin der PTT bei CM108 (1 bis 8).
        #[serde(default = "default_ptt_gpio")]
        ptt_gpio: u8,
        #[serde(default)]
        tnc: TncSettings,
    },
    /// Weiteres Modem auf dem Kanal des Soundkarten-Ports `base`: eigener
    /// Port (eigene Verbindungen, eigener Monitor-Eintrag), aber ohne eigene
    /// Geräte. Läuft nur, solange der Grundport eingeschaltet ist.
    SoundcardModem {
        base: PortId,
        #[serde(default)]
        modem: ModemSettings,
        /// Sendepegel 0–100.
        #[serde(default = "default_tx_level")]
        tx_level: u8,
        #[serde(default = "default_modem_txdelay_ms")]
        txdelay_ms: u16,
        #[serde(default = "default_modem_txtail_ms")]
        txtail_ms: u16,
    },
    /// Externes Modem (ARDOP, VARA): eigenes TNC-Programm, über TCP bedient.
    ExternalModem {
        modem: ExtModemType,
        #[serde(default = "default_kiss_host")]
        host: String,
        /// Befehlsport; der Datenport ist der nächste.
        #[serde(default = "default_ext_modem_port")]
        port: u16,
        /// Bandbreite in Hz.
        #[serde(default = "default_bandwidth")]
        bandwidth: u32,
        /// Verbindungsversuche.
        #[serde(default = "default_attempts")]
        attempts: u8,
        /// Eingehende Rufe annehmen.
        #[serde(default)]
        listen: bool,
        #[serde(default)]
        ptt: PttKind,
        /// Wie bei der Soundkarte.
        #[serde(default)]
        ptt_device: String,
        #[serde(default = "default_civ_address")]
        civ_address: u8,
        #[serde(default = "default_civ_baud")]
        civ_baud: u32,
        #[serde(default = "default_ptt_gpio")]
        ptt_gpio: u8,
        /// Modemprogramm, das hamterm startet; leer: keines.
        #[serde(default)]
        program: String,
        #[serde(default)]
        args: String,
    },
}

/// Vorgaben der Port-Arten.
pub const DEFAULT_KISS_HOST: &str = "127.0.0.1";
pub const DEFAULT_KISS_TCP_PORT: u16 = 8001;
pub const DEFAULT_SERIAL_BAUD: u32 = 9600;
/// Höchster KISS-Kanal.
pub const KISS_CHANNEL_MAX: u8 = 15;
/// Höchster Sendepegel der Soundkarte (Prozent).
pub const TX_LEVEL_MAX: u8 = 100;
/// TXDELAY + TXTAIL müssen deutlich unter der Sendegrenze der Soundkarte
/// (20 s je Durchgang) bleiben: ein Frame soll immer hineinpassen.
pub const SOUNDCARD_TX_FRAME_MAX_MS: u32 = 10_000;
/// Erlaubte Funk-Datenraten (`link.radio_baud`).
pub const RADIO_BAUDS: [u32; 2] = [1200, 9600];

fn default_kiss_host() -> String {
    DEFAULT_KISS_HOST.into()
}
fn default_kiss_tcp_port() -> u16 {
    DEFAULT_KISS_TCP_PORT
}
fn default_serial_baud() -> u32 {
    DEFAULT_SERIAL_BAUD
}

fn default_ext_modem_port() -> u16 {
    ARDOP_DEFAULT_PORT
}
fn default_bandwidth() -> u32 {
    500
}
fn default_attempts() -> u8 {
    5
}
fn default_tx_level() -> u8 {
    50
}
fn default_modem_txdelay_ms() -> u16 {
    TncParams::default().txdelay_ms
}
fn default_modem_txtail_ms() -> u16 {
    TncParams::default().txtail_ms
}
fn default_civ_address() -> u8 {
    0xA4
}
fn default_civ_baud() -> u32 {
    115_200
}

fn default_ptt_gpio() -> u8 {
    hamterm_transport::CM108_GPIO_DEFAULT
}

fn enabled_default() -> bool {
    true
}

/// Lese-Form: neue Form (`id`, `name`, `kind`) oder alte (`axudp`).
#[derive(Deserialize)]
struct PortSettingsRepr {
    id: Option<PortId>,
    name: Option<String>,
    #[serde(default = "enabled_default")]
    enabled: bool,
    kind: Option<PortKind>,
    axudp: Option<AxudpConfig>,
    #[serde(default)]
    link: LinkParams,
    #[serde(default)]
    tx_charset: Charset,
}

impl TryFrom<PortSettingsRepr> for PortSettings {
    type Error = String;

    fn try_from(r: PortSettingsRepr) -> Result<Self, String> {
        let (id, name, kind) = match (r.kind, r.axudp) {
            (Some(kind), _) => (
                r.id.ok_or("Port ohne `id`")?,
                r.name.unwrap_or_default(),
                kind,
            ),
            (None, Some(a)) => (
                r.id.unwrap_or(a.id),
                r.name.unwrap_or(a.name),
                PortKind::Axudp {
                    remote_host: a.remote_host,
                    remote_port: a.remote_port,
                    local_port: a.local_port,
                    keepalive: a.keepalive,
                },
            ),
            (None, None) => return Err("Port ohne `kind`".into()),
        };
        Ok(PortSettings {
            id,
            name,
            enabled: r.enabled,
            kind,
            link: r.link,
            tx_charset: r.tx_charset,
        })
    }
}

/// Konfiguration des Port-Tasks je Art.
#[derive(Clone, Debug, PartialEq)]
pub enum PortConfig {
    Axudp(AxudpConfig),
    KissTcp(KissTcpConfig),
    KissSerial(KissSerialConfig),
    Soundcard(SoundcardConfig),
    /// Braucht die ganzen Einstellungen: [`Settings::ext_modem_config`].
    ExtModem(ExtModemConfig),
}

impl PortSettings {
    /// Konfiguration für den Port-Task. Die Funk-Datenrate des seriellen
    /// Ports (`HB` der Kenwood-Folge) kommt aus `link.radio_baud`.
    ///
    /// Soundkarte: ein Kanal nur mit dem Modem dieses Ports (ohne weitere
    /// Modems; den ganzen Kanal liefert [`Settings::sound_channels`]).
    /// Weiteres Modem: `None`, es hat keinen eigenen Port-Task und läuft im
    /// Kanal seines Grundports. Externes Modem: ebenfalls `None`, die
    /// Rufzeichen kennt nur [`Settings::ext_modem_config`].
    pub fn port_config(&self) -> Option<PortConfig> {
        let id = self.id;
        Some(match &self.kind {
            PortKind::Axudp {
                remote_host,
                remote_port,
                local_port,
                keepalive,
            } => PortConfig::Axudp(AxudpConfig {
                id,
                name: self.name.clone(),
                remote_host: remote_host.clone(),
                remote_port: *remote_port,
                local_port: *local_port,
                keepalive: *keepalive,
            }),
            PortKind::KissTcp {
                host,
                port,
                channel,
                tnc,
            } => PortConfig::KissTcp(KissTcpConfig {
                id,
                host: host.trim().to_string(),
                port: *port,
                channel: *channel,
                tnc: tnc.params(),
            }),
            PortKind::KissSerial {
                device,
                baud,
                channel,
                init,
                init_lines,
                exit_kiss,
                data_band,
                tnc,
            } => PortConfig::KissSerial(KissSerialConfig {
                id,
                device: device.trim().to_string(),
                baud: *baud,
                channel: *channel,
                init: *init,
                init_lines: init_lines.clone(),
                exit_kiss: *exit_kiss,
                data_band: *data_band,
                radio_baud: self.link.radio_baud,
                tnc: tnc.params(),
            }),
            PortKind::Soundcard { .. } => PortConfig::Soundcard(self.sound_channel_config()?),
            PortKind::SoundcardModem { .. } | PortKind::ExternalModem { .. } => return None,
        })
    }

    /// Kanal des Soundkarten-Ports mit seinem eigenen Modem als einzigem;
    /// `None` bei anderen Port-Arten.
    fn sound_channel_config(&self) -> Option<SoundcardConfig> {
        let PortKind::Soundcard {
            input_device,
            output_device,
            channel,
            ptt,
            ptt_device,
            civ_address,
            civ_baud,
            ptt_gpio,
            tnc,
            ..
        } = &self.kind
        else {
            return None;
        };
        Some(SoundcardConfig {
            input_device: input_device.trim().to_string(),
            output_device: output_device.trim().to_string(),
            channel: *channel,
            ptt: PttConfig {
                kind: *ptt,
                device: ptt_device.trim().to_string(),
                civ_address: *civ_address,
                civ_baud: *civ_baud,
                gpio: *ptt_gpio,
            },
            // Vom Kanal genutzt: persist, slottime, full_duplex.
            tnc: tnc.values(),
            modems: vec![self.modem_port_config()?],
        })
    }

    /// Modem dieses Ports im Kanal (Soundkarte: TXDELAY/TXTAIL aus den
    /// TNC-Parametern; weiteres Modem: eigene Werte).
    pub fn modem_port_config(&self) -> Option<ModemPortConfig> {
        match &self.kind {
            PortKind::Soundcard {
                modem,
                tx_level,
                tnc,
                ..
            } => Some(ModemPortConfig {
                id: self.id,
                modem: modem.params(),
                tx_level: *tx_level,
                txdelay_ms: tnc.txdelay_ms,
                txtail_ms: tnc.txtail_ms,
                fx25: modem.fx25,
            }),
            PortKind::SoundcardModem {
                modem,
                tx_level,
                txdelay_ms,
                txtail_ms,
                ..
            } => Some(ModemPortConfig {
                id: self.id,
                modem: modem.params(),
                tx_level: *tx_level,
                txdelay_ms: *txdelay_ms,
                txtail_ms: *txtail_ms,
                fx25: modem.fx25,
            }),
            _ => None,
        }
    }

    /// Modem-Kennwerte eines Soundkarten-Ports oder weiteren Modems.
    pub fn modem(&self) -> Option<&ModemSettings> {
        match &self.kind {
            PortKind::Soundcard { modem, .. } | PortKind::SoundcardModem { modem, .. } => {
                Some(modem)
            }
            _ => None,
        }
    }

    /// Grundport des Soundkanals: bei der Soundkarte die eigene Kennung,
    /// beim weiteren Modem dessen `base`; sonst `None`.
    pub fn sound_base(&self) -> Option<PortId> {
        match &self.kind {
            PortKind::Soundcard { .. } => Some(self.id),
            PortKind::SoundcardModem { base, .. } => Some(*base),
            _ => None,
        }
    }

    /// AXUDP-Port.
    pub fn is_axudp(&self) -> bool {
        matches!(self.kind, PortKind::Axudp { .. })
    }

    /// Serieller Port (verlässt beim Schließen ggf. KISS, siehe
    /// `hamterm_transport::exit_sequence`).
    pub fn is_serial(&self) -> bool {
        matches!(self.kind, PortKind::KissSerial { .. })
    }

    /// Port, der ein Gerät hält und beim Schließen etwas Zeit braucht
    /// (seriell: Ausstiegsfolge; Soundkarte: wartende Frames senden, PTT aus).
    /// Ein weiteres Modem zählt dazu: Sein Kanal hält die Geräte. Externes
    /// Modem: PTT aus und selbst gestartetes Programm beenden.
    pub fn holds_device(&self) -> bool {
        matches!(
            self.kind,
            PortKind::KissSerial { .. }
                | PortKind::Soundcard { .. }
                | PortKind::SoundcardModem { .. }
                | PortKind::ExternalModem { .. }
        )
    }

    /// Port eines externen Modems.
    pub fn is_ext_modem(&self) -> bool {
        matches!(self.kind, PortKind::ExternalModem { .. })
    }

    /// Werte, die der laufende Port ohne Neustart übernimmt; `None`: hat
    /// keine (AXUDP, externes Modem).
    pub fn live_params(&self) -> Option<LiveParams> {
        match &self.kind {
            PortKind::KissTcp { tnc, .. } | PortKind::KissSerial { tnc, .. } => Some(LiveParams {
                tnc: tnc.params(),
                tx_level: 0,
            }),
            PortKind::Soundcard { tnc, tx_level, .. } => Some(LiveParams {
                tnc: Some(tnc.values()),
                tx_level: *tx_level,
            }),
            PortKind::SoundcardModem {
                tx_level,
                txdelay_ms,
                txtail_ms,
                ..
            } => Some(LiveParams {
                tnc: Some(TncParams {
                    txdelay_ms: *txdelay_ms,
                    txtail_ms: *txtail_ms,
                    ..TncParams::default()
                }),
                tx_level: *tx_level,
            }),
            PortKind::Axudp { .. } | PortKind::ExternalModem { .. } => None,
        }
    }

    /// Gleiche Konfiguration des Port-Tasks (sonst ist ein Neustart nötig),
    /// abgesehen von [`Self::live_params`] und dem Namen. Gibt ein KISS-Port
    /// eigene TNC-Parameter auf („Parameter des Geräts verwenden“), ist ein
    /// Neustart nötig: Gesendete Werte lassen sich nicht zurücknehmen.
    ///
    /// Nur für Ports, deren Konfiguration aus dem Port allein folgt: Bei
    /// Soundkarte und weiterem Modem (ganzer Kanal) sowie beim externen Modem
    /// (Rufzeichen, Annahme-Regel) liefert sie immer `false`. Die Engine verwendet
    /// [`Settings::same_port_transport`].
    fn same_transport(&self, other: &PortSettings) -> bool {
        if self.sound_base().is_some()
            || other.sound_base().is_some()
            || self.is_ext_modem()
            || other.is_ext_modem()
        {
            return false;
        }
        let gives_up = |t: &Option<LiveParams>| t.is_some_and(|l| l.tnc.is_none());
        if gives_up(&other.live_params()) && !gives_up(&self.live_params()) {
            return false;
        }
        let fixed = |p: &PortSettings| {
            let mut c = p.port_config()?;
            match &mut c {
                PortConfig::Axudp(a) => a.name.clear(),
                PortConfig::KissTcp(k) => k.tnc = None,
                PortConfig::KissSerial(k) => k.tnc = None,
                _ => {}
            }
            Some(c)
        };
        fixed(self) == fixed(other)
    }
}

/// Teil der Kanal-Konfiguration, der nur mit einem Neustart wechselt (ohne
/// [`PortSettings::live_params`] aller Mitglieder).
fn channel_fixed(mut c: SoundcardConfig) -> SoundcardConfig {
    c.tnc = TncParams::default();
    for m in &mut c.modems {
        (m.tx_level, m.txdelay_ms, m.txtail_ms) = (0, 0, 0);
    }
    c
}

/// Soundkanäle der Portliste: je eingeschaltetem Soundkarten-Port ein Kanal,
/// sein Modem zuerst, dann seine eingeschalteten weiteren Modems in
/// Port-Reihenfolge. Weitere Modems mit ausgeschaltetem, fehlendem oder
/// falschem Grundport gehören zu keinem Kanal.
fn sound_channels_of(ports: &[PortSettings]) -> Vec<SoundcardConfig> {
    ports
        .iter()
        .filter(|p| p.enabled)
        .filter_map(|base| {
            let mut ch = base.sound_channel_config()?;
            ch.modems.extend(
                ports
                    .iter()
                    .filter(|m| {
                        m.enabled
                            && matches!(m.kind, PortKind::SoundcardModem { base: b, .. } if b == base.id)
                    })
                    .filter_map(PortSettings::modem_port_config),
            );
            Some(ch)
        })
        .collect()
}

impl Settings {
    /// Alle zu öffnenden Soundkanäle (siehe [`sound_channels_of`]); das erste
    /// Modem jedes Kanals ist sein Grundport.
    pub fn sound_channels(&self) -> Vec<SoundcardConfig> {
        sound_channels_of(&self.ports)
    }

    /// Der Soundkanal mit dem Grundport `base`; `None`, wenn er nicht läuft
    /// (Grundport ausgeschaltet, fehlt oder ist keine Soundkarte).
    pub fn sound_channel(&self, base: PortId) -> Option<SoundcardConfig> {
        self.sound_channels()
            .into_iter()
            .find(|c| c.modems.first().is_some_and(|m| m.id == base))
    }

    /// Eigene Rufzeichen für den Modemport `port`: aus den ihm zugeordneten
    /// Unterkonfigurationen zuerst die Rufzeichen selbst (ohne SSID), dann
    /// die SSIDs ihrer Pools; gültige, ohne Doppelte.
    pub fn ext_modem_calls(&self, port: PortId) -> Vec<String> {
        let assigned = || {
            self.calls.iter().flat_map(move |c| {
                c.profiles
                    .iter()
                    .filter(move |p| p.has_port(port))
                    .map(move |p| (c.call.trim(), p))
            })
        };
        // Das Rufzeichen ohne SSID nur, wenn SSID 0 im Vorrat ist (wie bei
        // AX.25); es steht dann vorn und ist `MYCALL`.
        let main = assigned()
            .filter(|(_, p)| p.ssids.contains(&0))
            .map(|(call, _)| call.to_string());
        let pool = assigned().flat_map(|(call, p)| {
            let mut ssids = p.ssids.clone();
            ssids.sort_unstable();
            ssids.into_iter().map(move |s| format!("{call}-{s}"))
        });
        let mut calls: Vec<String> = Vec::new();
        for call in main.chain(pool) {
            let Ok(call) = Callsign::parse(&call) else {
                continue;
            };
            let call = call.to_string();
            if !calls.contains(&call) {
                calls.push(call);
            }
        }
        calls
    }

    /// Konfiguration des Port-Tasks eines externen Modems; `None` bei anderen
    /// Port-Arten. Nimmt hamterm keine Verbindungen an ([`AcceptMode::None`]),
    /// hört auch das Modem nicht.
    pub fn ext_modem_config(&self, port: PortId) -> Option<ExtModemConfig> {
        let p = self.ports.iter().find(|p| p.id == port)?;
        let PortKind::ExternalModem {
            modem,
            host,
            port: tcp_port,
            bandwidth,
            attempts,
            listen,
            ptt,
            ptt_device,
            civ_address,
            civ_baud,
            ptt_gpio,
            program,
            args,
        } = &p.kind
        else {
            return None;
        };
        Some(ExtModemConfig {
            id: p.id,
            name: p.name.clone(),
            modem: *modem,
            host: host.trim().to_string(),
            port: *tcp_port,
            calls: self.ext_modem_calls(p.id),
            bandwidth: *bandwidth,
            attempts: *attempts,
            listen: *listen && self.incoming.accept != AcceptMode::None,
            ptt: PttConfig {
                kind: *ptt,
                device: ptt_device.trim().to_string(),
                civ_address: *civ_address,
                civ_baud: *civ_baud,
                gpio: *ptt_gpio,
            },
            program: program.trim().to_string(),
            args: args.clone(),
        })
    }

    /// Modemprogramme, die mit `new` neu eingetragen oder geändert sind
    /// (Portname, Programm, Argumente). Sie startet hamterm erst nach einer
    /// Bestätigung außerhalb der Oberfläche.
    pub fn new_modem_programs(&self, new: &Settings) -> Vec<(String, String, String)> {
        let program_of = |p: &PortSettings| match &p.kind {
            PortKind::ExternalModem { program, args, .. } => {
                Some((program.trim().to_string(), args.trim().to_string()))
            }
            _ => None,
        };
        new.ports
            .iter()
            .filter_map(|p| {
                let (program, args) = program_of(p)?;
                if program.is_empty() {
                    return None;
                }
                let old = self
                    .ports
                    .iter()
                    .find(|q| q.id == p.id)
                    .and_then(program_of);
                (old.as_ref() != Some(&(program.clone(), args.clone())))
                    .then(|| (p.name.clone(), program, args))
            })
            .collect()
    }

    /// Bleibt der Transport von Port `id` beim Wechsel von `self` (alt) zu
    /// `new` gleich? Sonst muss die Engine ihn neu starten. Bei Ports eines
    /// Soundkanals (Grundport und weitere Modems) zählt der ganze Kanal:
    /// gleicher Grundport und gleiche Kanal-Konfiguration einschließlich
    /// aller Mitglieder, abgesehen von [`PortSettings::live_params`]. Ändert sich ein Mitglied, wird es ein- oder
    /// ausgeschaltet, kommt eines dazu oder fällt weg, startet der ganze Kanal
    /// neu. Läuft der Kanal auf beiden Seiten nicht (Grundport aus), gilt er
    /// als gleich. Fehlt der Port auf einer Seite: nicht gleich. Externes
    /// Modem: gleiche [`Settings::ext_modem_config`]. Übrige
    /// Port-Arten wie [`PortSettings::same_transport`].
    pub fn same_port_transport(&self, new: &Settings, id: PortId) -> bool {
        let a = self.ports.iter().find(|p| p.id == id);
        let b = new.ports.iter().find(|p| p.id == id);
        let (Some(a), Some(b)) = (a, b) else {
            return false;
        };
        if a.is_ext_modem() || b.is_ext_modem() {
            let old = self.ext_modem_config(id);
            return old.is_some() && old == new.ext_modem_config(id);
        }
        match (a.sound_base(), b.sound_base()) {
            (None, None) => a.same_transport(b),
            (Some(x), Some(y)) => {
                let fixed = |s: &Settings, base| s.sound_channel(base).map(channel_fixed);
                x == y && fixed(self, x) == fixed(new, y)
            }
            _ => false,
        }
    }
}

/// Prüft die Portliste vor dem Speichern: eindeutige Kennung, kein Gerät
/// doppelt, keine Kombination Host+TCP-Port+Kanal doppelt, kein lokaler
/// UDP-Port doppelt, KISS-Kanal 0–15, Funk-Datenrate 1200 oder 9600 (außer
/// bei Soundkarten-Ports). Soundkarte und weiteres Modem: gültige
/// Modem-Kennwerte, Grundport vorhanden und vom Typ Soundkarte, kein Modem
/// doppelt auf einem Kanal.
pub fn validate_ports(ports: &[PortSettings]) -> Result<(), String> {
    let shown = |q: &PortSettings| {
        if q.name.trim().is_empty() {
            q.id.0.to_string()
        } else {
            q.name.clone()
        }
    };
    for (i, p) in ports.iter().enumerate() {
        match &p.kind {
            PortKind::KissTcp { host, .. } if host.trim().is_empty() => {
                return Err(format!(
                    "Port „{}“: kein Host für KISS über TCP angegeben",
                    shown(p)
                ));
            }
            PortKind::KissSerial { device, .. } if device.trim().is_empty() => {
                return Err(format!(
                    "Port „{}“: keine serielle Schnittstelle angegeben",
                    shown(p)
                ));
            }
            PortKind::KissSerial { data_band, .. } if *data_band > 1 => {
                return Err(format!(
                    "Port „{}“: Datenband {data_band} ungültig (0 = A, 1 = B)",
                    shown(p)
                ));
            }
            _ => {}
        }
        if let PortKind::KissTcp { channel, .. } | PortKind::KissSerial { channel, .. } = &p.kind {
            if *channel > KISS_CHANNEL_MAX {
                return Err(format!(
                    "Port „{}“: KISS-Kanal {channel} ungültig (0 bis {KISS_CHANNEL_MAX})",
                    shown(p)
                ));
            }
        }
        if let PortKind::Soundcard {
            input_device,
            output_device,
            ptt,
            ptt_device,
            ptt_gpio,
            ..
        } = &p.kind
        {
            if input_device.trim().is_empty() {
                return Err(format!("Port „{}“: kein Eingangsgerät gewählt", shown(p)));
            }
            if output_device.trim().is_empty() {
                return Err(format!("Port „{}“: kein Ausgangsgerät gewählt", shown(p)));
            }
            check_ptt(*ptt, ptt_device, *ptt_gpio, &shown(p))?;
        }
        if let PortKind::ExternalModem {
            modem,
            host,
            port,
            bandwidth,
            attempts,
            ptt,
            ptt_device,
            ptt_gpio,
            ..
        } = &p.kind
        {
            if host.trim().is_empty() {
                return Err(format!("Port „{}“: Host fehlt", shown(p)));
            }
            // Der Datenport ist der nächste.
            if !(1..u16::MAX).contains(port) {
                return Err(format!(
                    "Port „{}“: Port {port} ungültig (1 bis 65534)",
                    shown(p)
                ));
            }
            match modem {
                ExtModemType::Ardop => {
                    if !ARDOP_BANDWIDTHS.contains(bandwidth) {
                        return Err(format!(
                            "Port „{}“: Bandbreite {bandwidth} gibt es bei ARDOP nicht",
                            shown(p)
                        ));
                    }
                    if !(ARDOP_ATTEMPTS_MIN..=ARDOP_ATTEMPTS_MAX).contains(attempts) {
                        return Err(format!(
                            "Port „{}“: Verbindungsversuche {attempts} ungültig ({ARDOP_ATTEMPTS_MIN} bis {ARDOP_ATTEMPTS_MAX})",
                            shown(p)
                        ));
                    }
                }
                ExtModemType::VaraHf => {
                    if !VARA_HF_BANDWIDTHS.contains(bandwidth) {
                        return Err(format!(
                            "Port „{}“: Bandbreite {bandwidth} Hz für VARA HF ungültig (500, 2300 oder 2750)",
                            shown(p)
                        ));
                    }
                }
                // Die Bandbreite stellt man in VARA ein.
                ExtModemType::VaraFm => {}
            }
            check_ptt(*ptt, ptt_device, *ptt_gpio, &shown(p))?;
        }
        if let PortKind::SoundcardModem { base, .. } = &p.kind {
            // Ein ausgeschalteter Grundport ist kein Fehler (das Modem bleibt
            // still); ein fehlender oder umgestellter schon.
            let ok = ports
                .iter()
                .any(|b| b.id == *base && matches!(b.kind, PortKind::Soundcard { .. }));
            if !ok {
                return Err(format!(
                    "Port „{}“: Grundport {} fehlt oder ist keine Soundkarte",
                    shown(p),
                    base.0
                ));
            }
            if let Some(m) = p.modem_port_config() {
                if m.txdelay_ms > TNC_TIME_MAX_MS || m.txtail_ms > TNC_TIME_MAX_MS {
                    return Err(format!(
                        "Port „{}“: TXDELAY und TXTAIL je 0 bis {TNC_TIME_MAX_MS} ms",
                        shown(p)
                    ));
                }
            }
        }
        if let Some(m) = p.modem() {
            validate_modem(m).map_err(|e| format!("Port „{}“: {e}", shown(p)))?;
        }
        if let Some(m) = p.modem_port_config() {
            if m.tx_level > TX_LEVEL_MAX {
                return Err(format!(
                    "Port „{}“: Sendepegel {} ungültig (0 bis {TX_LEVEL_MAX})",
                    shown(p),
                    m.tx_level
                ));
            }
            if u32::from(m.txdelay_ms) + u32::from(m.txtail_ms) >= SOUNDCARD_TX_FRAME_MAX_MS {
                return Err(format!(
                    "Port „{}“: TXDELAY und TXTAIL zusammen höchstens {} ms",
                    shown(p),
                    SOUNDCARD_TX_FRAME_MAX_MS - 1
                ));
            }
        }
        if let PortKind::KissTcp { tnc, .. }
        | PortKind::KissSerial { tnc, .. }
        | PortKind::Soundcard { tnc, .. } = &p.kind
        {
            let times = [tnc.txdelay_ms, tnc.slottime_ms, tnc.txtail_ms];
            if times.iter().any(|&t| t > TNC_TIME_MAX_MS) {
                return Err(format!(
                    "Port „{}“: TNC-Zeiten 0 bis {TNC_TIME_MAX_MS} ms",
                    shown(p)
                ));
            }
        }
        // Bei Soundkarten-Ports kommt die Funk-Datenrate aus dem Modem
        // (`Settings::sanitize`).
        if p.modem().is_none() && !RADIO_BAUDS.contains(&p.link.radio_baud) {
            return Err(format!(
                "Port „{}“: Funk-Datenrate {} ungültig (1200 oder 9600)",
                shown(p),
                p.link.radio_baud
            ));
        }
        for q in &ports[..i] {
            if let Some((host, port, same)) = same_modem(q, p) {
                let (a, b) = (shown(q), shown(p));
                return Err(if same {
                    format!("Ports „{a}“ und „{b}“ nutzen dasselbe Modem ({host}:{port})")
                } else {
                    format!("Ports „{a}“ und „{b}“: Datenport überschneidet sich ({host}:{port})")
                });
            }
            if let Some(why) = clash(q, p) {
                return Err(format!("Ports „{}“ und „{}“: {why}", shown(q), shown(p)));
            }
        }
    }
    // Zwei Modems eines Kanals mit gleichen Kennwerten (Verfahren, Baud und
    // Töne bzw. Scrambler) würden dieselben Rahmen doppelt empfangen.
    let by_id = |id: PortId| {
        ports
            .iter()
            .find(|p| p.id == id)
            .map_or(id.0.to_string(), shown)
    };
    for ch in sound_channels_of(ports) {
        for (i, a) in ch.modems.iter().enumerate() {
            if let Some(b) = ch.modems[..i].iter().find(|b| b.modem == a.modem) {
                return Err(format!(
                    "Ports „{}“ und „{}“: gleiches Modem doppelt auf einem Kanal",
                    by_id(b.id),
                    by_id(a.id)
                ));
            }
        }
    }
    Ok(())
}

/// Schnittstelle und GPIO einer PTT (Soundkarte, externes Modem).
fn check_ptt(ptt: PttKind, device: &str, gpio: u8, name: &str) -> Result<(), String> {
    if ptt != PttKind::None && device.trim().is_empty() {
        return Err(format!(
            "Port „{name}“: keine Schnittstelle für die PTT angegeben"
        ));
    }
    if ptt == PttKind::Cm108 && !(1..=CM108_GPIO_MAX).contains(&gpio) {
        return Err(format!(
            "Port „{name}“: GPIO {gpio} ungültig (1 bis {CM108_GPIO_MAX})"
        ));
    }
    Ok(())
}

/// Adresse (von `p`), wenn zwei eingeschaltete Modemports sich in die Quere
/// kommen: gleicher Befehlsport (`true`) oder Befehlsport des einen gleich
/// Datenport (Befehlsport + 1) des anderen.
fn same_modem<'a>(q: &PortSettings, p: &'a PortSettings) -> Option<(&'a str, u16, bool)> {
    if !q.enabled || !p.enabled || q.id == p.id {
        return None;
    }
    match (&q.kind, &p.kind) {
        (
            PortKind::ExternalModem {
                host: h1, port: p1, ..
            },
            PortKind::ExternalModem {
                host: h2, port: p2, ..
            },
        ) if same_host(h1, h2) && p1.abs_diff(*p2) <= 1 => Some((h2.trim(), *p2, p1 == p2)),
        _ => None,
    }
}

/// Kennwerte eines Modems: Baud 50–19200; AFSK-Töne (Mitte ± Shift/2)
/// zwischen 100 und 6000 Hz.
fn validate_modem(m: &ModemSettings) -> Result<(), String> {
    if !FX25_CHECKS.contains(&m.fx25) {
        return Err(format!(
            "FX.25 mit {} Prüfbyte ungültig (0, 16, 32 oder 64)",
            m.fx25
        ));
    }
    if !(MODEM_BAUD_MIN..=MODEM_BAUD_MAX).contains(&m.baud) {
        return Err(format!(
            "Baud {} ungültig ({MODEM_BAUD_MIN} bis {MODEM_BAUD_MAX})",
            m.baud
        ));
    }
    if m.mode == ModemModeSetting::Fsk && m.baud > FSK_BAUD_MAX {
        return Err(format!(
            "FSK mit {} Bd nicht möglich (höchstens {FSK_BAUD_MAX} Bd)",
            m.baud
        ));
    }
    if m.mode == ModemModeSetting::Afsk {
        if m.afsk_shift_hz == 0 {
            return Err("AFSK-Shift 0 Hz ungültig".into());
        }
        let half = m.afsk_shift_hz / 2;
        let low = m.afsk_mid_hz.checked_sub(half);
        let high = m.afsk_mid_hz.saturating_add(m.afsk_shift_hz - half);
        if !low.is_some_and(|l| l >= AFSK_TONE_MIN_HZ) || high > AFSK_TONE_MAX_HZ {
            return Err(format!(
                "AFSK-Töne (Mitte {} Hz, Shift {} Hz) müssen zwischen {AFSK_TONE_MIN_HZ} und {AFSK_TONE_MAX_HZ} Hz liegen",
                m.afsk_mid_hz, m.afsk_shift_hz
            ));
        }
    }
    Ok(())
}

/// Warum zwei Ports nicht nebeneinander bestehen können.
fn clash(q: &PortSettings, p: &PortSettings) -> Option<String> {
    if q.id == p.id {
        return Some(format!("Kennung {} doppelt", p.id.0));
    }
    // Ausgeschaltete Ports belegen nichts (zwei Profile für ein Gerät).
    if !q.enabled || !p.enabled {
        return None;
    }
    match (&q.kind, &p.kind) {
        (PortKind::Axudp { local_port: a, .. }, PortKind::Axudp { local_port: b, .. })
            if a == b =>
        {
            Some(format!("gleicher lokaler UDP-Port {a}"))
        }
        (
            PortKind::KissTcp {
                host: h1,
                port: p1,
                channel: c1,
                ..
            },
            PortKind::KissTcp {
                host: h2,
                port: p2,
                channel: c2,
                ..
            },
        ) if same_host(h1, h2) && p1 == p2 && c1 == c2 => {
            Some(format!("gleiche Adresse {}:{p1} und Kanal {c1}", h1.trim()))
        }
        (PortKind::KissSerial { device: d1, .. }, PortKind::KissSerial { device: d2, .. })
            if same_device(d1, d2) =>
        {
            Some(format!("gleiches Gerät {}", d1.trim()))
        }
        (
            PortKind::Soundcard {
                input_device: i1, ..
            },
            PortKind::Soundcard {
                input_device: i2, ..
            },
        ) if same_audio_device(i1, i2) => Some(format!("gleiches Eingangsgerät {}", i1.trim())),
        (
            PortKind::Soundcard {
                output_device: o1, ..
            },
            PortKind::Soundcard {
                output_device: o2, ..
            },
        ) if same_audio_device(o1, o2) => Some(format!("gleiches Ausgangsgerät {}", o1.trim())),
        _ => ptt_clash(&q.kind, &p.kind).or_else(|| ptt_clash(&p.kind, &q.kind)),
    }
}

/// Die Schnittstelle der PTT einer Soundkarte oder eines externen Modems (nur
/// bei PTT-Steuerung).
fn ptt_port(kind: &PortKind) -> Option<&str> {
    match kind {
        PortKind::Soundcard {
            ptt, ptt_device, ..
        }
        | PortKind::ExternalModem {
            ptt, ptt_device, ..
        } if *ptt != PttKind::None && !ptt_device.trim().is_empty() => Some(ptt_device),
        _ => None,
    }
}

/// PTT-Schnittstelle von `a` (Soundkarte, externes Modem) gleich dem Gerät
/// von `b` (KISS seriell) oder der PTT-Schnittstelle von `b`.
fn ptt_clash(a: &PortKind, b: &PortKind) -> Option<String> {
    let dev = ptt_port(a)?;
    let other = match b {
        PortKind::KissSerial { device, .. } => device.as_str(),
        PortKind::Soundcard { .. } | PortKind::ExternalModem { .. } => ptt_port(b)?,
        _ => return None,
    };
    same_device(dev, other).then(|| format!("PTT-Schnittstelle {} doppelt belegt", dev.trim()))
}

/// Gleiches Tongerät: ohne Unterschied der Groß-/Kleinschreibung.
fn same_audio_device(a: &str, b: &str) -> bool {
    a.trim().eq_ignore_ascii_case(b.trim())
}

/// Gleicher TCP-Host: ohne Groß-/Kleinschreibung; `localhost`, `127.0.0.1`
/// und `::1` (auch `[::1]`) gelten als derselbe Rechner.
fn same_host(a: &str, b: &str) -> bool {
    fn norm(h: &str) -> String {
        let h = h.trim().to_ascii_lowercase();
        match h.as_str() {
            "localhost" | "127.0.0.1" | "::1" | "[::1]" => "localhost".into(),
            _ => h,
        }
    }
    norm(a) == norm(b)
}

/// Gleiches serielles Gerät: Vorsatz `\\.\` entfernt; unter Windows ohne
/// Unterschied der Groß-/Kleinschreibung.
fn same_device(a: &str, b: &str) -> bool {
    same_device_on(a, b, cfg!(windows))
}

fn same_device_on(a: &str, b: &str, windows: bool) -> bool {
    fn norm(d: &str) -> &str {
        let d = d.trim();
        d.strip_prefix(r"\\.\").unwrap_or(d)
    }
    let (a, b) = (norm(a), norm(b));
    if windows {
        a.eq_ignore_ascii_case(b)
    } else {
        a == b
    }
}

/// Datums- und Zeitformat. `Auto` richtet sich nach der Sprache.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum DateFormat {
    #[default]
    Auto,
    De,
    Iso,
    Us,
    /// Tag/Monat/Jahr mit Schrägstrich (23/12/2026), üblich z. B. in Spanien und Frankreich.
    Eu,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct UiSettings {
    pub theme: String,
    pub accent: String,
    pub colors: BTreeMap<String, String>,
    pub font: String,
    pub size: u8,
    pub density: String,
    /// Darstellung im Terminal: "messenger" (Rahmen je Nachricht) oder
    /// "simple" (schlichte Zeilen). Unbekanntes behandelt die Oberfläche
    /// wie "messenger".
    pub term_style: String,
    /// Uhrzeit der eigenen und der Systemzeilen im Stil "simple".
    pub term_times: bool,
    pub lang: String,
    pub date_format: DateFormat,
    /// Breite der Ordnerspalte in MAIL (Pixel; die Oberfläche begrenzt sie).
    pub mail_folders_width: u16,
    /// Breite der Mail-Liste in MAIL (Pixel; die Oberfläche begrenzt sie).
    pub mail_list_width: u16,
    /// Breite der Seitenleiste in APRS (Pixel; die Oberfläche begrenzt sie).
    pub aprs_side_width: u16,
    /// Entfernungen und Höhen: "metric" (km, m) oder "imperial" (Meilen, Fuß).
    pub dist_unit: String,
    /// Temperatur: "c" (°C) oder "f" (°F).
    pub temp_unit: String,
    /// Koordinaten: "dm" (Grad/Minuten), "dd" (Dezimalgrad), "dms"
    /// (Grad/Minuten/Sekunden) oder "loc" (Locator). Unbekanntes behandelt
    /// die Oberfläche wie die Vorgabe.
    pub coord_format: String,
}

impl Default for UiSettings {
    fn default() -> Self {
        UiSettings {
            theme: "dark".into(),
            // Leer = Akzentfarbe des Farbschemas (Bernstein aus dem Mockup).
            accent: String::new(),
            colors: BTreeMap::new(),
            font: "IBM Plex Mono".into(),
            size: 14,
            density: "normal".into(),
            term_style: "messenger".into(),
            term_times: true,
            lang: "de".into(),
            date_format: DateFormat::Auto,
            mail_folders_width: 220,
            mail_list_width: 340,
            aprs_side_width: 360,
            dist_unit: "metric".into(),
            temp_unit: "c".into(),
            coord_format: "dd".into(),
        }
    }
}

impl UiSettings {
    /// Farbschema ist genau "system", "light" oder "dark". Der frühere Wert
    /// "auto" und Unbekanntes werden zu "system".
    pub(crate) fn normalize_theme(&mut self) {
        if !matches!(self.theme.as_str(), "system" | "light" | "dark") {
            self.theme = "system".into();
        }
    }
}

/// Hinweise auf neue Daten, solange das Fenster nicht aktiv ist
/// (ausgeführt von der Oberfläche). Ab Werk blinkt nur die Taskleiste.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct NotifySettings {
    /// Taskleisten-Symbol blinkt.
    pub flash: bool,
    /// Benachrichtigung des Betriebssystems.
    pub toast: bool,
    /// Zähler im Fenstertitel.
    pub badge: bool,
    /// Kurzer Ton.
    pub sound: bool,
}

impl Default for NotifySettings {
    fn default() -> Self {
        NotifySettings {
            flash: true,
            toast: false,
            badge: false,
            sound: false,
        }
    }
}

/// Anzeigeformat des Monitors (und der Kopie in die Zwischenablage).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum MonitorFormat {
    #[default]
    Hamterm,
    Tnc,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct MonitorSettings {
    pub time: bool,
    pub hex: bool,
    pub info: bool,
    pub ui: bool,
    pub status: bool,
    pub debug: bool,
    /// Frame-Details (Folgenummern, Poll/Final, PID, Länge) anzeigen.
    pub details: bool,
    /// Angedockter Monitor im Terminal aufgeklappt.
    pub dock_open: bool,
    /// Name des Ports je Frame anzeigen.
    pub port: bool,
    /// Höhe des angedockten Monitors im Terminal (px), per Maus einstellbar.
    pub dock_height: u16,
    /// Anzeigeformat: hamterm oder klassischer TNC-Monitor.
    pub format: MonitorFormat,
    /// Zahl der angezeigten (gezeichneten) Monitor-Zeilen: 500, 1000, 2000 oder 5000.
    pub lines: u16,
}

/// Kleinster und größter Abstand einer wiederholten Bake (Minuten).
pub const BEACON_INTERVAL_MIN: u32 = 10;
pub const BEACON_INTERVAL_MAX: u32 = 1440;

/// Bake in MONITOR: zuletzt eingetragene Werte. Ob gerade wiederholt wird,
/// steht hier absichtlich nicht (kein Senden nach einem Neustart).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct BeaconSettings {
    /// Zeile in MONITOR aufgeklappt.
    pub open: bool,
    /// Port, Unterkonfiguration und SSID; 0 bzw. unbekannt = erste passende.
    pub port: u32,
    pub profile: u32,
    pub ssid: u8,
    pub dest: String,
    /// Digipeater, durch Leerzeichen oder Komma getrennt.
    pub via: String,
    /// Text mit Platzhaltern.
    pub text: String,
    pub interval_min: u32,
}

impl Default for BeaconSettings {
    fn default() -> Self {
        BeaconSettings {
            open: false,
            port: 0,
            profile: 0,
            ssid: 0,
            dest: "BEACON".into(),
            via: String::new(),
            text: "%mycall% %myname% %myqth% %mylocator%".into(),
            interval_min: 30,
        }
    }
}

impl MonitorSettings {
    /// Erlaubte Stufen für `lines`.
    pub const LINE_STEPS: [u16; 4] = [500, 1000, 2000, 5000];

    /// `lines` auf die nächstkleinere erlaubte Stufe gebracht (< 500 → 500, > 5000 → 5000).
    pub fn normalized_lines(&self) -> u16 {
        Self::LINE_STEPS
            .iter()
            .rev()
            .copied()
            .find(|&l| l <= self.lines)
            .unwrap_or(Self::LINE_STEPS[0])
    }
}

impl Default for MonitorSettings {
    fn default() -> Self {
        MonitorSettings {
            time: true,
            hex: false,
            info: true,
            ui: true,
            status: true,
            debug: false,
            details: true,
            dock_open: true,
            port: true,
            dock_height: 236,
            format: MonitorFormat::Hamterm,
            lines: 500,
        }
    }
}

/// Stufe der Protokolldatei (`logs/hamterm.log`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LogLevel {
    Error,
    Warn,
    #[default]
    Info,
    Debug,
}

/// Abschnitt `[diagnostics]`: Protokolldatei.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct DiagnosticsSettings {
    pub log_level: LogLevel,
}

/// Grenzen für `terminal.max_entries` (Einträge je Tab).
pub const TERMINAL_MAX_ENTRIES_MIN: u32 = 100;
pub const TERMINAL_MAX_ENTRIES_MAX: u32 = 20_000;

/// Abschnitt `[terminal]`: Verlauf und Wiederherstellen der Tabs.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct TerminalSettings {
    /// Offene Tabs samt Verlauf beim nächsten Start wiederherstellen.
    pub restore_tabs: bool,
    /// Höchstzahl der Einträge im Verlauf eines Tabs.
    pub max_entries: u32,
}

impl Default for TerminalSettings {
    fn default() -> Self {
        TerminalSettings {
            restore_tabs: true,
            max_entries: 1500,
        }
    }
}

/// Abschnitt `[transfer]`: Dateiübertragung (AutoBIN).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct TransferSettings {
    /// Ordner für empfangene Dateien; leer = `<Downloads>/hamterm`.
    pub download_dir: String,
    /// Eingehende AutoBIN-Kopfzeilen automatisch annehmen (`#OK#`).
    pub autobin_receive: bool,
}

impl Default for TransferSettings {
    fn default() -> Self {
        TransferSettings {
            download_dir: String::new(),
            autobin_receive: true,
        }
    }
}

impl TransferSettings {
    /// Wirksamer Download-Ordner: leer oder nicht absolut = Standard (ein
    /// relativer Pfad hinge vom Arbeitsordner des Programms ab).
    pub fn effective_download_dir(&self) -> std::path::PathBuf {
        let d = std::path::Path::new(self.download_dir.trim());
        if d.as_os_str().is_empty() || !d.is_absolute() {
            crate::transfer::files::default_download_dir()
        } else {
            d.to_path_buf()
        }
    }
}

/// Zeichensatz für Mail (Lesen als Rückfall, Senden).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum MailCharset {
    #[default]
    Latin1,
    Utf8,
    Cp437,
}

/// Grenzen für `mail.interval_min` (0 = aus).
pub const MAIL_INTERVAL_MIN: u32 = 5;
pub const MAIL_INTERVAL_MAX: u32 = 1440;

/// Grenzen für `mail.radio.interval_min` (0 = aus, sonst mindestens 10).
pub const MAIL_RADIO_INTERVAL_MIN: u32 = 10;
/// Grenzen für `mail.radio.board_titles` (Titel je Rubrik).
pub const MAIL_RADIO_TITLES_MIN: u32 = 10;
pub const MAIL_RADIO_TITLES_MAX: u32 = 200;

/// Boxtyp für Mail über Funk.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum BoxType {
    /// Boxtyp aus der Begrüßung der Box erkennen.
    #[default]
    #[serde(rename = "auto")]
    Auto,
    #[serde(rename = "openbcm")]
    OpenBcm,
    #[serde(rename = "bpq")]
    Bpq,
    #[serde(rename = "fbb")]
    Fbb,
}

/// Abschnitt `[mail.radio]`: Mail über Funk (AX.25) zur Box.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", default)]
pub struct MailRadioSettings {
    pub enabled: bool,
    /// Port-Nummer; 0 = beim Laden der erste vorhandene Port.
    pub port: u32,
    /// Rufzeichen der Box (mit SSID).
    pub box_call: String,
    /// Weg: Digipeater (`V call`) und Knoten.
    pub via: String,
    pub box_type: BoxType,
    /// Abgleich-Intervall in Minuten; 0 = aus, sonst mindestens 10.
    pub interval_min: u32,
    /// Titel je Rubrik beim Abruf (10 bis 200).
    pub board_titles: u32,
}

impl Default for MailRadioSettings {
    fn default() -> Self {
        MailRadioSettings {
            enabled: false,
            port: 0,
            box_call: String::new(),
            via: String::new(),
            box_type: BoxType::Auto,
            interval_min: 30,
            board_titles: 30,
        }
    }
}

impl MailRadioSettings {
    /// Ältere Versionen schrieben `box_type = "openbcm"` auch ohne
    /// Einrichtung: ist Mail über Funk aus und kein Box-Rufzeichen
    /// eingetragen, gilt beim Laden Automatisch. Eine Einrichtung bleibt.
    fn reset_unused_box_type(&mut self) {
        if self.box_type == BoxType::OpenBcm && !self.enabled && self.box_call.trim().is_empty() {
            self.box_type = BoxType::Auto;
        }
    }

    /// Bringt Intervall und Titelzahl in die erlaubten Grenzen.
    pub fn clamp(&mut self) {
        if self.interval_min != 0 && self.interval_min < MAIL_RADIO_INTERVAL_MIN {
            self.interval_min = MAIL_RADIO_INTERVAL_MIN;
        }
        self.board_titles = self
            .board_titles
            .clamp(MAIL_RADIO_TITLES_MIN, MAIL_RADIO_TITLES_MAX);
    }
}

/// Lesehilfe: ältere Dateien kennen `tcp_enabled` nicht; dann gilt "Host
/// eingetragen".
#[derive(Deserialize)]
#[serde(default)]
struct MailSettingsRaw {
    tcp_enabled: Option<bool>,
    host: String,
    user: String,
    pop3_port: u16,
    smtp_port: u16,
    nntp_port: u16,
    home_bbs: String,
    interval_min: u32,
    charset: MailCharset,
    radio: MailRadioSettings,
}

impl Default for MailSettingsRaw {
    fn default() -> Self {
        let d = MailSettings::default();
        MailSettingsRaw {
            tcp_enabled: None,
            host: d.host,
            user: d.user,
            pop3_port: d.pop3_port,
            smtp_port: d.smtp_port,
            nntp_port: d.nntp_port,
            home_bbs: d.home_bbs,
            interval_min: d.interval_min,
            charset: d.charset,
            radio: d.radio,
        }
    }
}

impl From<MailSettingsRaw> for MailSettings {
    fn from(r: MailSettingsRaw) -> Self {
        MailSettings {
            tcp_enabled: r.tcp_enabled.unwrap_or(!r.host.trim().is_empty()),
            host: r.host,
            user: r.user,
            pop3_port: r.pop3_port,
            smtp_port: r.smtp_port,
            nntp_port: r.nntp_port,
            home_bbs: r.home_bbs,
            interval_min: r.interval_min,
            charset: r.charset,
            radio: r.radio,
        }
    }
}

/// Abschnitt `[calls.mail]`: Zugang eines Rufzeichens zur Heimat-Box über TCP (POP3/SMTP/NNTP)
/// und über Funk (`[mail.radio]`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(from = "MailSettingsRaw")]
pub struct MailSettings {
    /// Mail über TCP an (mit Host nutzbar).
    pub tcp_enabled: bool,
    /// Host der Box; leer = kein TCP-Zugang.
    pub host: String,
    /// Benutzer; leer = eigenes Rufzeichen ohne SSID.
    pub user: String,
    pub pop3_port: u16,
    pub smtp_port: u16,
    pub nntp_port: u16,
    /// Heimat-Box; leer = aus dem Host abgeleitet.
    pub home_bbs: String,
    /// Abgleich-Intervall in Minuten; 0 = aus.
    pub interval_min: u32,
    pub charset: MailCharset,
    pub radio: MailRadioSettings,
}

impl Default for MailSettings {
    fn default() -> Self {
        MailSettings {
            tcp_enabled: false,
            host: String::new(),
            user: String::new(),
            pop3_port: 8110,
            smtp_port: 8025,
            nntp_port: 8119,
            home_bbs: String::new(),
            interval_min: 15,
            charset: MailCharset::Latin1,
            radio: MailRadioSettings::default(),
        }
    }
}

impl MailSettings {
    /// Mail über TCP nutzbar: eingeschaltet und Host eingetragen.
    pub fn tcp_ready(&self) -> bool {
        self.tcp_enabled && !self.host.trim().is_empty()
    }

    /// Funkweg eingerichtet (Box-Rufzeichen gesetzt).
    pub fn radio_configured(&self) -> bool {
        !self.radio.box_call.trim().is_empty()
    }

    /// Mail über Funk eingeschaltet und eingerichtet.
    pub fn radio_ready(&self) -> bool {
        self.radio.enabled && self.radio_configured()
    }

    /// Irgendein Zugang eingetragen (Host oder Funk).
    pub fn any_configured(&self) -> bool {
        !self.host.trim().is_empty() || self.radio_configured()
    }

    /// Prüft den Funkweg; leeres Box-Rufzeichen ist nur ohne Funk erlaubt.
    pub fn validate(&self) -> Result<(), String> {
        if !self.radio_configured() && !self.radio.enabled {
            return Ok(());
        }
        crate::mail::radio::route::parse_route(&self.radio.via, &self.radio.box_call).map(|_| ())
    }

    /// Benutzer, oder das Rufzeichen ohne SSID in Großbuchstaben.
    pub fn effective_user(&self, station_call: &str) -> String {
        let u = self.user.trim();
        if !u.is_empty() {
            return u.to_string();
        }
        let call = station_call.trim();
        call.split('-').next().unwrap_or("").to_uppercase()
    }

    /// Heimat-Box, oder der erste rufzeichenartige Host-Teil (Buchstaben und
    /// Ziffer), sonst der erste Teil; Großbuchstaben. Ist der Host eine
    /// IP-Adresse (oder nur aus Ziffern), bleibt sie leer: der Nutzer muss
    /// sie eintragen oder `CALL @ BOX` schreiben.
    pub fn effective_home_bbs(&self) -> String {
        let h = self.home_bbs.trim();
        if !h.is_empty() {
            return h.to_uppercase();
        }
        let host = self.host.trim();
        let mut parts = host.split('.').filter(|p| !p.is_empty());
        let first = parts.next().unwrap_or("");
        if host.parse::<std::net::IpAddr>().is_ok()
            || host
                .split('.')
                .all(|p| p.chars().all(|c| c.is_ascii_digit()))
        {
            return String::new();
        }
        let call_like = |p: &str| {
            p.chars().all(|c| c.is_ascii_alphanumeric())
                && p.chars().any(|c| c.is_ascii_alphabetic())
                && p.chars().any(|c| c.is_ascii_digit())
        };
        host.split('.')
            .find(|p| call_like(p))
            .unwrap_or(first)
            .to_uppercase()
    }
}

/// Abschnitt `[calls.winlink]`: Winlink-Konto eines eigenen Rufzeichens
/// über Telnet zum Winlink-Server (CMS). Das Passwort liegt im
/// Schlüsselspeicher (`SecretKind::Winlink` unter dem eigenen Grundrufzeichen).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", default)]
pub struct WinlinkSettings {
    /// „Winlink nutzen“.
    pub enabled: bool,
    /// Winlink-Rufzeichen; leer = eigenes Rufzeichen ohne SSID.
    pub call: String,
    /// Telnet-Host des CMS (Vorgabe siehe `mail::winlink::telnet::CMS_HOST`).
    pub host: String,
    pub port: u16,
    /// „Telnet nutzen“: Weg über Telnet zum CMS.
    pub telnet_enabled: bool,
    /// Abgleich-Intervall in Minuten; 0 = aus (ab Werk).
    pub interval_min: u32,
    /// Bevorzugter Weg, wenn beide eingerichtet sind.
    pub prefer: WinlinkRoute,
    /// Weg über ein Packet-Gateway (Funk).
    pub packet: WinlinkPacket,
    /// Weg über ein Funkmodem (ARDOP, VARA).
    pub modem: WinlinkModem,
}

/// Weg zum Winlink-System.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WinlinkRoute {
    /// Packet-Gateway über einen Port.
    Packet,
    /// Gateway über einen Port mit externem Funkmodem.
    Modem,
    /// Telnet zum CMS (unbekannte Werte fallen hierauf zurück).
    #[default]
    #[serde(other)]
    Telnet,
}

/// Unterabschnitt `[calls.winlink.packet]`: Winlink über ein Packet-Gateway.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", default)]
pub struct WinlinkPacket {
    /// „Packet nutzen“.
    pub enabled: bool,
    /// Port (Kennung); 0 = erster vorhandener.
    pub port: u32,
    /// Gateway-Rufzeichen mit SSID.
    pub gateway: String,
    /// Weg zum Gateway (Digipeater/Knoten wie beim PR-Box-Abruf über Funk).
    pub via: String,
    /// Abgleich-Intervall in Minuten; 0 = aus, sonst mindestens 10.
    pub interval_min: u32,
}

impl WinlinkPacket {
    /// Eingeschaltet, Gateway ein gültiges Rufzeichen mit SSID, Weg lesbar.
    pub fn ready(&self) -> bool {
        self.enabled
            && gateway_valid(&self.gateway)
            && crate::mail::radio::route::parse_route(&self.via, &self.gateway).is_ok()
    }
}

/// Packet eingeschaltet ohne Gateway.
pub const MSG_GATEWAY_MISSING: &str = "Gateway-Rufzeichen fehlt";
/// Gateway kein Rufzeichen mit SSID.
pub const MSG_GATEWAY_SSID: &str = "Gateway-Rufzeichen mit SSID angeben (z. B. OE2XZR-11)";

impl WinlinkPacket {
    /// Prüft Gateway und Weg beim Speichern (Weg wie beim PR-Box-Abruf
    /// über Funk); ohne Gateway und ausgeschaltet gilt der Weg als nicht
    /// eingerichtet.
    pub fn validate(&self) -> Result<(), String> {
        let g = self.gateway.trim();
        if g.is_empty() {
            return if self.enabled {
                Err(MSG_GATEWAY_MISSING.into())
            } else {
                Ok(())
            };
        }
        if !gateway_valid(g) {
            return Err(MSG_GATEWAY_SSID.into());
        }
        crate::mail::radio::route::parse_route(&self.via, g).map(|_| ())
    }
}

/// Unterabschnitt `[calls.winlink.modem]`: Winlink über ein Funkmodem
/// (externer Modem-Port, ARDOP oder VARA).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", default)]
pub struct WinlinkModem {
    /// „Funkmodem nutzen“.
    pub enabled: bool,
    /// Port (Kennung); 0 = kein Port gewählt (nie der erste vorhandene).
    pub port: u32,
    /// Gateway-Rufzeichen, SSID nicht nötig.
    pub gateway: String,
    /// Abgleich-Intervall in Minuten; 0 = aus, sonst mindestens 10.
    pub interval_min: u32,
}

impl WinlinkModem {
    /// Eingeschaltet, Port gewählt, Gateway ein gültiges Rufzeichen.
    pub fn ready(&self) -> bool {
        self.enabled && self.port != 0 && modem_gateway_valid(&self.gateway)
    }

    /// Prüft Gateway (leer erlaubt) und Intervall beim Speichern.
    pub fn validate(&self) -> Result<(), String> {
        let g = self.gateway.trim();
        if !g.is_empty() && !modem_gateway_valid(g) {
            return Err(MSG_MODEM_GATEWAY.into());
        }
        if self.interval_min != 0 && self.interval_min < MAIL_RADIO_INTERVAL_MIN {
            return Err(MSG_MODEM_INTERVAL.into());
        }
        Ok(())
    }
}

/// Gateway des Wegs Funkmodem kein Rufzeichen.
pub const MSG_MODEM_GATEWAY: &str = "Gateway-Rufzeichen über Funkmodem ungültig";
/// Intervall des Wegs Funkmodem zu kurz.
pub const MSG_MODEM_INTERVAL: &str =
    "Abgleich-Intervall über Funkmodem: 0 oder mindestens 10 Minuten";

/// AX.25-taugliches Rufzeichen, mit oder ohne SSID.
fn modem_gateway_valid(g: &str) -> bool {
    hamterm_ax25::Callsign::parse(&g.to_ascii_uppercase()).is_ok()
}

/// Rufzeichen mit SSID (`-0` bis `-15`) ohne Leer- oder Steuerzeichen.
fn gateway_valid(g: &str) -> bool {
    g.contains('-') && hamterm_ax25::Callsign::parse(&g.to_ascii_uppercase()).is_ok()
}

impl Default for WinlinkSettings {
    fn default() -> Self {
        use crate::mail::winlink::telnet::{CMS_HOST, CMS_PORT};
        WinlinkSettings {
            enabled: false,
            call: String::new(),
            host: CMS_HOST.into(),
            port: CMS_PORT,
            telnet_enabled: true,
            interval_min: 0,
            prefer: WinlinkRoute::Telnet,
            packet: WinlinkPacket::default(),
            modem: WinlinkModem::default(),
        }
    }
}

impl WinlinkSettings {
    /// Telnet-Weg bereit: Winlink und Telnet eingeschaltet, Host und Port eingetragen.
    pub fn ready(&self) -> bool {
        self.enabled && self.telnet_enabled && !self.host.trim().is_empty() && self.port != 0
    }

    /// Winlink-Rufzeichen (groß), sonst `own_call` ohne SSID.
    pub fn effective_call(&self, own_call: &str) -> String {
        let c = self.call.trim();
        if !c.is_empty() {
            return c.to_ascii_uppercase();
        }
        own_call
            .trim()
            .split('-')
            .next()
            .unwrap_or("")
            .to_ascii_uppercase()
    }
}

/// Bis zur Registrierung von hamterm beim Winlink-Team laufen Release-Bauten nur im
/// Testbetrieb ([`winlink_test_mode`]): Telnet zu [`WINLINK_TEST_HOST`], kein Packet,
/// kein Funkmodem.
/// Entwicklungsbauten und Tests (debug) sehen Winlink uneingeschränkt; ein Release
/// ohne Einschränkung entsteht mit der Umgebungsvariable `HAMTERM_WINLINK` beim Bauen.
pub const WINLINK_RELEASED: bool =
    cfg!(debug_assertions) || option_env!("HAMTERM_WINLINK").is_some();

/// Server im Testbetrieb (fest, nicht einstellbar).
pub const WINLINK_TEST_HOST: &str = "cms-z.winlink.org";
/// Telnet-Port im Testbetrieb.
pub const WINLINK_TEST_PORT: u16 = 8772;

/// Testbetrieb: Winlink nur über Telnet zu [`WINLINK_TEST_HOST`].
pub fn winlink_test_mode() -> bool {
    !WINLINK_RELEASED
}

impl Settings {
    /// Notfallfunktionen an (nur mit bestätigtem Rechtshinweis).
    pub fn emergency_on(&self) -> bool {
        let e = &self.advanced.emergency;
        e.enabled && e.validate().is_ok()
    }

    /// Wirksame Winlink-Einstellung. Vorübergehend, bis das Winlink-Team
    /// freigibt: Winlink ist nur mit eingeschalteten Notfallfunktionen
    /// wirksam; im Testbetrieb zudem nur über Telnet zum Testserver (die
    /// gespeicherten Werte bleiben). Einzige Stelle der Kopplung.
    pub fn winlink_effective(&self, w: &WinlinkSettings) -> WinlinkSettings {
        self.winlink_effective_in(w, WINLINK_RELEASED)
    }

    /// Nur für Tests (auch der Brücke): `released` statt [`WINLINK_RELEASED`].
    #[doc(hidden)]
    pub fn winlink_effective_in(&self, w: &WinlinkSettings, released: bool) -> WinlinkSettings {
        let mut e = w.clone();
        e.enabled &= self.emergency_on();
        if !released {
            e.host = WINLINK_TEST_HOST.into();
            e.port = WINLINK_TEST_PORT;
            e.packet.enabled = false;
            e.modem.enabled = false;
            e.prefer = WinlinkRoute::Telnet;
        }
        e
    }

    /// Lädt `settings.toml` aus `dir`. Fehlt die Datei oder ist sie
    /// unlesbar/kaputt, gibt es die Voreinstellungen mit `load_note`.
    pub fn load(dir: &Path) -> Settings {
        Settings::load_migrating(dir).0
    }

    /// Wie [`Settings::load`]; zusätzlich `true`, wenn alte Einstellungen
    /// (ein Rufzeichen mit SSID, Stand vor mehreren Rufzeichen) übernommen
    /// wurden. Dann sollte der Aufrufer einmal speichern, damit der Hinweis
    /// zur Übernahme nicht bei jedem Start erscheint.
    pub fn load_migrating(dir: &Path) -> (Settings, bool) {
        let path = dir.join(FILE_NAME);
        let note = match std::fs::read_to_string(&path) {
            Ok(s) => match Settings::parse_toml(&s) {
                Ok((mut settings, mut notes, migrated)) => {
                    settings.ui.normalize_theme();
                    notes.extend(settings.sanitize());
                    if !notes.is_empty() {
                        settings.load_note = Some(notes.join("; "));
                    }
                    return (settings, migrated);
                }
                Err(e) => format!(
                    "Einstellungen {} fehlerhaft, Voreinstellungen verwendet: {e}",
                    path.display()
                ),
            },
            Err(e) if e.kind() == io::ErrorKind::NotFound => format!(
                "Keine Einstellungen unter {}, Voreinstellungen verwendet",
                path.display()
            ),
            Err(e) => format!(
                "Einstellungen {} nicht lesbar, Voreinstellungen verwendet: {e}",
                path.display()
            ),
        };
        (
            Settings {
                load_note: Some(note),
                ..Settings::default()
            },
            false,
        )
    }

    /// Liest Einstellungen aus TOML. Ein Port, der sich nicht lesen lässt
    /// (unbekannte Art, z. B. aus einer neueren hamterm-Version, oder
    /// fehlende Felder), wird mit einem Hinweis verworfen; alles andere
    /// bleibt erhalten. Andere Fehler machen die ganze Datei ungültig.
    pub fn from_toml(text: &str) -> Result<(Settings, Vec<String>), String> {
        Settings::parse_toml(text).map(|(s, n, _)| (s, n))
    }

    /// Wie [`Settings::from_toml`]; zusätzlich, ob alte Einstellungen übernommen wurden.
    fn parse_toml(text: &str) -> Result<(Settings, Vec<String>, bool), String> {
        let v: serde_json::Value = toml::from_str(text).map_err(|e| e.to_string())?;
        let (mut s, notes, migrated) = Settings::parse_json_value(v)?;
        for c in &mut s.calls {
            c.mail.radio.reset_unused_box_type();
        }
        if let Some(m) = &mut s.pending_mail {
            m.radio.reset_unused_box_type();
        }
        Ok((s, notes, migrated))
    }

    /// Wie [`Settings::from_toml`] für einen JSON-Wert.
    pub fn from_json_value(v: serde_json::Value) -> Result<(Settings, Vec<String>), String> {
        Settings::parse_json_value(v).map(|(s, n, _)| (s, n))
    }

    fn parse_json_value(mut v: serde_json::Value) -> Result<(Settings, Vec<String>, bool), String> {
        let mut notes = Vec::new();
        if let Some(ports) = v.get_mut("ports").and_then(|p| p.as_array_mut()) {
            ports.retain(|p| match PortSettings::deserialize(p) {
                Ok(_) => true,
                Err(e) => {
                    notes.push(dropped_port_note(p, &e.to_string()));
                    false
                }
            });
        }
        let migration = crate::own_calls::migrate_legacy(&mut v);
        let mut migrated = migration.is_some();
        notes.extend(migration);
        // Danach das alte oberste [mail] (erst Station, dann Mail).
        let had_mail = v.get("mail").is_some();
        let target = crate::own_calls::migrate_legacy_mail(&mut v, &mut notes);
        migrated |= had_mail;
        let mut s = Settings::deserialize(v).map_err(|e| e.to_string())?;
        if target.is_some() {
            s.pending_mail_owner = target;
        }
        Ok((s, notes, migrated))
    }

    /// Bringt Link-Parameter in sinnvolle Grenzen (paclen 1–256,
    /// maxframe 1–7, n2 ≥ 1, 1000 ≤ t1_min ≤ t1_init ≤ t1_max ≤ 30000,
    /// t3 ≥ 10000). Liefert je angepasstem Port einen Hinweis.
    pub fn sanitize(&mut self) -> Vec<String> {
        let mut notes = Vec::new();
        // Eine von Hand bearbeitete Datei kann den Rechtshinweis nicht umgehen.
        if self.advanced.emergency.validate().is_err() {
            notes.push("Notfallfunktionen ohne bestätigten Rechtshinweis, ausgeschaltet".into());
            self.advanced.emergency.enabled = false;
        }
        notes.extend(self.sanitize_calls());
        self.monitor.lines = self.monitor.normalized_lines();
        self.beacon.interval_min = self
            .beacon
            .interval_min
            .clamp(BEACON_INTERVAL_MIN, BEACON_INTERVAL_MAX);
        let n = self.terminal.max_entries;
        let clamped = n.clamp(TERMINAL_MAX_ENTRIES_MIN, TERMINAL_MAX_ENTRIES_MAX);
        if clamped != n {
            notes.push(format!(
                "Einträge je Tab {n} ungültig ({TERMINAL_MAX_ENTRIES_MIN} bis {TERMINAL_MAX_ENTRIES_MAX}), {clamped} verwendet"
            ));
            self.terminal.max_entries = clamped;
        }
        let first_port = self.ports.first().map(|p| p.id.0);
        // Winlink über Packet nutzt nie ein externes Modem.
        let first_packet_port = self
            .ports
            .iter()
            .find(|p| !p.is_ext_modem())
            .map(|p| p.id.0);
        for c in &mut self.calls {
            let mail = &mut c.mail;
            let m = mail.interval_min;
            if m != 0 && !(MAIL_INTERVAL_MIN..=MAIL_INTERVAL_MAX).contains(&m) {
                let cl = m.clamp(MAIL_INTERVAL_MIN, MAIL_INTERVAL_MAX);
                notes.push(format!(
                    "Mail-Intervall {m} von {} ungültig (0 oder {MAIL_INTERVAL_MIN} bis {MAIL_INTERVAL_MAX}), {cl} verwendet",
                    c.call
                ));
                mail.interval_min = cl;
            }
            let w = c.winlink.interval_min;
            if w != 0 && !(MAIL_INTERVAL_MIN..=MAIL_INTERVAL_MAX).contains(&w) {
                let cl = w.clamp(MAIL_INTERVAL_MIN, MAIL_INTERVAL_MAX);
                notes.push(format!(
                    "Winlink-Intervall {w} von {} ungültig (0 oder {MAIL_INTERVAL_MIN} bis {MAIL_INTERVAL_MAX}), {cl} verwendet",
                    c.call
                ));
                c.winlink.interval_min = cl;
            }
            // Winlink-Rufzeichen und Host: getrimmt; Leer- oder Steuerzeichen
            // darin machen sie unbrauchbar (Rufzeichen leer = eigenes, Host =
            // Vorgabe).
            let bad = |v: &str| v.chars().any(|ch| ch.is_whitespace() || ch.is_control());
            let wl = &mut c.winlink;
            wl.call = wl.call.trim().to_string();
            if bad(&wl.call) {
                notes.push(format!(
                    "Winlink-Rufzeichen von {} ungültig, eigenes Rufzeichen verwendet",
                    c.call
                ));
                c.winlink.call.clear();
            }
            let wl = &mut c.winlink;
            wl.host = wl.host.trim().to_string();
            if bad(&wl.host) {
                notes.push(format!(
                    "Winlink-Host von {} ungültig, Vorgabe verwendet",
                    c.call
                ));
                c.winlink.host = WinlinkSettings::default().host;
            }
            // Packet-Gateway: groß und getrimmt, ungültig = leer; Intervall
            // über Funk mindestens 10 Minuten.
            let pk = &mut c.winlink.packet;
            pk.gateway = pk.gateway.trim().to_ascii_uppercase();
            if !pk.gateway.is_empty() && !gateway_valid(&pk.gateway) {
                notes.push(format!(
                    "Winlink-Gateway von {} ungültig (Rufzeichen mit SSID), entfernt",
                    c.call
                ));
                c.winlink.packet.gateway.clear();
            }
            let pk = &mut c.winlink.packet;
            if pk.interval_min != 0 && pk.interval_min < MAIL_RADIO_INTERVAL_MIN {
                notes.push(format!(
                    "Winlink-Intervall über Packet von {} auf {MAIL_RADIO_INTERVAL_MIN} Minuten angehoben",
                    c.call
                ));
                pk.interval_min = MAIL_RADIO_INTERVAL_MIN;
            }
            // Port 0 = erster Port, der kein externes Modem ist; wie beim
            // PR-Box-Abruf über Funk erst bei eingetragenem Gateway.
            if pk.port == 0 && !pk.gateway.is_empty() {
                if let Some(p) = first_packet_port {
                    pk.port = p;
                }
            }
            // Funkmodem: Gateway und Intervall wie bei Packet; der Port
            // bleibt 0, bis einer gewählt ist.
            let md = &mut c.winlink.modem;
            md.gateway = md.gateway.trim().to_ascii_uppercase();
            if !md.gateway.is_empty() && !modem_gateway_valid(&md.gateway) {
                notes.push(format!(
                    "Winlink-Gateway über Funkmodem von {} ungültig, entfernt",
                    c.call
                ));
                md.gateway.clear();
            }
            if md.interval_min != 0 && md.interval_min < MAIL_RADIO_INTERVAL_MIN {
                notes.push(format!(
                    "Winlink-Intervall über Funkmodem von {} auf {MAIL_RADIO_INTERVAL_MIN} Minuten angehoben",
                    c.call
                ));
                md.interval_min = MAIL_RADIO_INTERVAL_MIN;
            }
            let mail = &mut c.mail;
            let radio_before = mail.radio.clone();
            mail.radio.clamp();
            if mail.radio != radio_before {
                notes.push(format!(
                    "Mail-Einstellungen für Funk von {} auf gültige Werte angepasst",
                    c.call
                ));
            }
            // Port 0 = erster vorhandener Port, aber erst bei eingerichtetem Funkweg
            // (sonst bliebe jede Voreinstellung nach dem Laden verändert).
            if mail.radio.port == 0 && mail.radio_configured() {
                if let Some(p) = first_port {
                    mail.radio.port = p;
                }
            }
        }
        for p in &mut self.ports {
            // Soundkarte: Funk-Datenrate ist die Baud des Modems (abgeleitet,
            // daher ohne Hinweis); übrige Port-Arten nur 1200 oder 9600.
            let modem_baud = p.modem().map(|m| m.baud);
            if let Some(b) = modem_baud {
                p.link.radio_baud = b;
            }
            let before = p.link.clone();
            clamp_link(&mut p.link);
            if modem_baud.is_none() && !RADIO_BAUDS.contains(&p.link.radio_baud) {
                p.link.radio_baud = hamterm_ax25::DEFAULT_RADIO_BAUD;
            }
            if p.link != before {
                notes.push(format!(
                    "Link-Parameter für Port „{}“ auf gültige Werte angepasst",
                    p.name
                ));
            }
            if let PortKind::KissTcp { channel, .. } | PortKind::KissSerial { channel, .. } =
                &mut p.kind
            {
                if *channel > KISS_CHANNEL_MAX {
                    notes.push(format!(
                        "KISS-Kanal {channel} für Port „{}“ ungültig (0 bis {KISS_CHANNEL_MAX}), 0 verwendet",
                        p.name
                    ));
                    *channel = 0;
                }
            }
            if let PortKind::KissSerial { data_band, .. } = &mut p.kind {
                if *data_band > 1 {
                    notes.push(format!(
                        "Datenband {data_band} für Port „{}“ ungültig, Band A verwendet",
                        p.name
                    ));
                    *data_band = 0;
                }
            }
        }
        notes
    }

    /// Speichert nach `dir/settings.toml` (Ordner wird angelegt). Schreibt
    /// erst in eine temporäre Datei und benennt dann um, damit ein Abbruch
    /// keine halbe Datei hinterlässt.
    pub fn save(&self, dir: &Path) -> io::Result<()> {
        std::fs::create_dir_all(dir)?;
        let text = toml::to_string_pretty(self).map_err(io::Error::other)?;
        let tmp = dir.join(format!("{FILE_NAME}.tmp"));
        std::fs::write(&tmp, text)?;
        std::fs::rename(&tmp, dir.join(FILE_NAME))
    }
}

/// Hinweis für einen verworfenen Port (Name, Kennung und Art, soweit lesbar).
fn dropped_port_note(p: &serde_json::Value, err: &str) -> String {
    let name = p
        .get("name")
        .or_else(|| p.pointer("/axudp/name"))
        .and_then(|n| n.as_str())
        .unwrap_or("");
    let id = p
        .get("id")
        .or_else(|| p.pointer("/axudp/id"))
        .map(|i| i.to_string())
        .unwrap_or_else(|| "?".into());
    let kind = p
        .pointer("/kind/type")
        .and_then(|t| t.as_str())
        .unwrap_or("?");
    format!("Port „{name}“ (Kennung {id}, Art „{kind}“) nicht lesbar, verworfen: {err}")
}

fn clamp_link(l: &mut LinkParams) {
    l.paclen = l.paclen.clamp(1, 256);
    l.maxframe = l.maxframe.clamp(1, 7);
    l.n2 = l.n2.max(1);
    l.t1_min_ms = l.t1_min_ms.clamp(1000, 30_000);
    l.t1_max_ms = l.t1_max_ms.clamp(l.t1_min_ms, 30_000);
    l.t1_init_ms = l.t1_init_ms.clamp(l.t1_min_ms, l.t1_max_ms);
    l.t3_ms = l.t3_ms.max(10_000);
}

#[cfg(test)]
mod tests {
    use super::*;
    use hamterm_transport::PortId;

    #[test]
    fn advanced_defaults_on_and_old_files_load() {
        let s: Settings = toml::from_str("").unwrap();
        assert!(s.advanced.hamterm_mode);
        let s: Settings = toml::from_str(
            "[advanced]
hamterm_mode = false
",
        )
        .unwrap();
        assert!(!s.advanced.hamterm_mode);
    }

    #[test]
    fn emergency_defaults_off_and_old_files_load() {
        let s: Settings = toml::from_str(
            "[advanced]
hamterm_mode = false
",
        )
        .unwrap();
        assert_eq!(s.advanced.emergency, EmergencySettings::default());
        assert!(!s.advanced.emergency.enabled);
        assert!(!s.advanced.emergency.auto_accept_encryption);
        assert_eq!(s.advanced.emergency.legal_ack_at, None);
        let s: Settings = toml::from_str(
            "[advanced.emergency]
enabled = true
legal_ack_at = 1700000000
auto_accept_encryption = true
",
        )
        .unwrap();
        assert!(s.advanced.emergency.enabled && s.advanced.emergency.auto_accept_encryption);
        assert_eq!(s.advanced.emergency.legal_ack_at, Some(1_700_000_000));
        assert!(s.advanced.hamterm_mode);
    }

    #[test]
    fn emergency_without_legal_ack_is_refused_and_sanitized() {
        let mut s = Settings::default();
        s.advanced.emergency.enabled = true;
        assert!(s.advanced.emergency.validate().is_err());
        let notes = s.sanitize();
        assert_eq!(notes.len(), 1);
        assert!(!s.advanced.emergency.enabled);
        s.advanced.emergency.enabled = true;
        s.advanced.emergency.legal_ack_at = Some(1);
        assert!(s.advanced.emergency.validate().is_ok());
        assert!(s.sanitize().is_empty());
        assert!(s.advanced.emergency.enabled);
    }

    fn sample() -> Settings {
        let mut s = Settings::default();
        s.ports.push(PortSettings {
            id: PortId(1),
            name: "Hub".into(),
            enabled: true,
            kind: PortKind::Axudp {
                remote_host: "44.143.40.90".into(),
                remote_port: 10094,
                local_port: 10094,
                keepalive: true,
            },
            link: LinkParams {
                paclen: 128,
                ..Default::default()
            },
            tx_charset: Charset::Utf8,
        });
        s.set_single_call("OE2WAO", 1);
        s.calls[0].locator = "JN67NT".into();
        s.ui.colors.insert("rx".into(), "#00ff00".into());
        s
    }

    #[test]
    fn settings_roundtrip_and_broken_file() {
        let dir = tempfile::tempdir().unwrap();
        let s = sample();
        s.save(dir.path()).unwrap();
        assert_eq!(Settings::load(dir.path()), s);

        std::fs::write(dir.path().join(FILE_NAME), "ports = [[[ Müll \u{0}").unwrap();
        let l = Settings::load(dir.path());
        assert!(l.load_note.as_deref().unwrap().contains("fehlerhaft"));
        assert_eq!(
            Settings {
                load_note: None,
                ..l
            },
            Settings::default()
        );
    }

    #[test]
    fn units_default_for_old_files_and_round_trip() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join(FILE_NAME), "[ui]\nlang = \"de\"\n").unwrap();
        let l = Settings::load(dir.path());
        assert_eq!(
            (
                l.ui.dist_unit.as_str(),
                l.ui.temp_unit.as_str(),
                l.ui.coord_format.as_str()
            ),
            ("metric", "c", "dd")
        );
        let mut s = Settings::default();
        s.ui.dist_unit = "imperial".into();
        s.ui.temp_unit = "f".into();
        s.ui.coord_format = "loc".into();
        s.save(dir.path()).unwrap();
        let l = Settings::load(dir.path());
        assert_eq!(
            (
                l.ui.dist_unit.as_str(),
                l.ui.temp_unit.as_str(),
                l.ui.coord_format.as_str()
            ),
            ("imperial", "f", "loc")
        );
        // Ein gespeichertes „dm“ bleibt erhalten.
        std::fs::write(dir.path().join(FILE_NAME), "[ui]\ncoord_format = \"dm\"\n").unwrap();
        assert_eq!(Settings::load(dir.path()).ui.coord_format, "dm");
    }

    #[test]
    fn term_style_defaults_to_messenger_for_old_files() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join(FILE_NAME),
            "[ui]
theme = \"light\"
",
        )
        .unwrap();
        let l = Settings::load(dir.path());
        assert_eq!(l.ui.term_style, "messenger");
        assert!(l.ui.term_times);
        assert_eq!(l.ui.theme, "light");

        let mut s = sample();
        s.ui.term_style = "simple".into();
        s.save(dir.path()).unwrap();
        assert_eq!(Settings::load(dir.path()).ui.term_style, "simple");
    }

    #[test]
    fn link_params_are_clamped_on_load() {
        let dir = tempfile::tempdir().unwrap();
        let mut s = sample();
        s.ports[0].link = LinkParams {
            paclen: 0,
            maxframe: 9,
            n2: 0,
            t1_init_ms: 99_000,
            t1_min_ms: 10,
            t1_max_ms: 500_000,
            t3_ms: 5,
            radio_baud: 4800,
        };
        s.save(dir.path()).unwrap();
        let l = Settings::load(dir.path());
        assert_eq!(
            l.ports[0].link,
            LinkParams {
                paclen: 1,
                maxframe: 7,
                n2: 1,
                t1_init_ms: 30_000,
                t1_min_ms: 1000,
                t1_max_ms: 30_000,
                t3_ms: 10_000,
                radio_baud: 1200,
            }
        );
        assert!(l.load_note.as_deref().unwrap().contains("angepasst"));
        // gültige Werte bleiben unverändert, ohne Hinweis
        let mut ok = sample();
        assert!(ok.sanitize().is_empty());
        assert_eq!(ok, sample());
        let mut big = sample();
        big.ports[0].link.paclen = 4000;
        big.ports[0].link.t1_min_ms = 5000;
        big.ports[0].link.t1_init_ms = 2000;
        assert_eq!(big.sanitize().len(), 1);
        assert_eq!(big.ports[0].link.paclen, 256);
        assert_eq!(big.ports[0].link.t1_init_ms, 5000);
    }

    #[test]
    fn default_accent_is_theme_default_and_font_is_plex() {
        let ui = UiSettings::default();
        // Leer = Akzentfarbe des Farbschemas (Bernstein), keine feste Farbe.
        assert_eq!(ui.accent, "");
        assert_eq!(ui.theme, "dark");
        assert_eq!(ui.font, "IBM Plex Mono");
    }

    #[test]
    fn monitor_format_defaults_to_hamterm_when_missing() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join(FILE_NAME), "[monitor]\ntime = true\n").unwrap();
        let s = Settings::load(dir.path());
        assert_eq!(s.monitor.format, MonitorFormat::Hamterm);
    }

    #[test]
    fn monitor_lines_default_and_steps() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join(FILE_NAME),
            "[monitor]
time = true
",
        )
        .unwrap();
        assert_eq!(Settings::load(dir.path()).monitor.lines, 500);
        for (given, want) in [
            (2000u16, 2000u16),
            (50, 500),
            (9999, 5000),
            (1500, 1000),
            (5000, 5000),
        ] {
            let mut s = Settings::default();
            s.monitor.lines = given;
            let text = toml::to_string(&s).unwrap();
            let mut back: Settings = toml::from_str(&text).unwrap();
            back.sanitize();
            assert_eq!(back.monitor.lines, want, "{given}");
        }
    }

    #[test]
    fn monitor_format_roundtrip_tnc() {
        let mut s = Settings::default();
        s.monitor.format = MonitorFormat::Tnc;
        let text = toml::to_string(&s).unwrap();
        assert!(text.contains("format = \"tnc\""), "{text}");
        let back: Settings = toml::from_str(&text).unwrap();
        assert_eq!(back.monitor.format, MonitorFormat::Tnc);
    }

    #[test]
    fn older_file_gets_new_defaults_for_dock_and_notify() {
        // Datei aus 0.1.0: ohne `dock_open` und ohne `[notify]`.
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join(FILE_NAME),
            "[monitor]\ntime = true\nhex = true\n",
        )
        .unwrap();
        let s = Settings::load(dir.path());
        assert!(s.monitor.hex);
        assert!(s.monitor.dock_open);
        assert_eq!(
            s.notify,
            NotifySettings {
                flash: true,
                toast: false,
                badge: false,
                sound: false
            }
        );
    }

    #[test]
    fn legacy_theme_values_are_normalized_on_load() {
        for (alt, neu) in [
            ("auto", "system"),
            ("system", "system"),
            ("light", "light"),
            ("dark", "dark"),
            ("bunt", "system"),
        ] {
            let dir = tempfile::tempdir().unwrap();
            std::fs::write(
                dir.path().join(FILE_NAME),
                format!(
                    "[ui]
theme = \"{alt}\"
"
                ),
            )
            .unwrap();
            let l = Settings::load(dir.path());
            assert_eq!(l.ui.theme, neu, "{alt}");
            // Die Umstellung ist kein Fehler und erzeugt keinen Hinweis.
            assert_eq!(l.load_note, None, "{alt}");
        }
    }

    #[test]
    fn invalid_ssid_falls_back_to_zero_with_note() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join(FILE_NAME),
            "[station]
call = \"OE2WAO\"
ssid = 77
",
        )
        .unwrap();
        let l = Settings::load(dir.path());
        assert_eq!(l.calls[0].profiles.len(), 1, "SSID 0: ein Pool 0–15");
        assert_eq!(l.calls[0].profiles[0].ssids, (0..=15).collect::<Vec<u8>>());
        assert!(l.load_note.as_deref().unwrap().contains("SSID"));
        let mut ok = sample();
        ok.calls[0].profiles[0].ssids = vec![15];
        assert!(ok.sanitize().is_empty());
        assert_eq!(ok.calls[0].profiles[0].ssids, vec![15]);
    }

    #[test]
    fn load_migrating_reports_migration_once_after_save() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join(FILE_NAME),
            "[station]
call = \"OE2WAO\"
ssid = 1
",
        )
        .unwrap();
        let (s, migrated) = Settings::load_migrating(dir.path());
        assert!(migrated);
        assert!(s.load_note.is_some());
        s.save(dir.path()).unwrap();
        let (again, migrated) = Settings::load_migrating(dir.path());
        assert!(!migrated);
        assert_eq!(again.load_note, None);
        assert_eq!(again.calls, s.calls);
        // Ohne alte Felder: keine Übernahme.
        let (_, migrated) = Settings::load_migrating(tempfile::tempdir().unwrap().path());
        assert!(!migrated);
    }

    #[test]
    fn missing_file_gives_default_with_note() {
        let dir = tempfile::tempdir().unwrap();
        let l = Settings::load(dir.path());
        assert!(l.load_note.is_some());
        assert_eq!(l.station, Station::default());
        assert!(l.ports.is_empty());
    }

    #[test]
    fn partial_file_fills_defaults() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join(FILE_NAME),
            "[station]\ncall = \"OE2WAO\"\nssid = 1\n",
        )
        .unwrap();
        let l = Settings::load(dir.path());
        // Einziger Hinweis: Übernahme der alten Station.
        assert!(l.load_note.as_deref().unwrap().contains("übernommen"));
        assert_eq!(l.default_call(), Some("OE2WAO"));
        assert!(l.station.auto_ssid);
        assert_eq!(l.ui, UiSettings::default());
    }

    #[test]
    fn older_file_gets_incoming_and_text_defaults() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join(FILE_NAME),
            "[station]
call = \"OE2WAO\"
",
        )
        .unwrap();
        let l = Settings::load(dir.path());
        assert_eq!(l.incoming.accept, AcceptMode::All);
        assert!(!l.incoming.focus_tab);
        assert!(l.texts.ctext_known.enabled);
        assert!(l.texts.ctext_unknown.enabled);
        assert_eq!(l.texts.ctext_known.text, DEFAULT_CTEXT_KNOWN);
        assert_eq!(l.texts.ctext_unknown.text, DEFAULT_CTEXT_UNKNOWN);
        assert_eq!(l.calls[0].qth, "");
        assert_eq!(l.ui.date_format, DateFormat::Auto);
    }

    #[test]
    fn date_format_roundtrip_lowercase() {
        let dir = tempfile::tempdir().unwrap();
        let mut s = sample();
        s.ui.date_format = DateFormat::Us;
        s.save(dir.path()).unwrap();
        let raw = std::fs::read_to_string(dir.path().join(FILE_NAME)).unwrap();
        assert!(raw.contains("date_format = \"us\""));
        assert_eq!(Settings::load(dir.path()).ui.date_format, DateFormat::Us);
    }

    #[test]
    fn incoming_and_texts_roundtrip() {
        let dir = tempfile::tempdir().unwrap();
        let mut s = sample();
        s.incoming.accept = AcceptMode::Known;
        s.incoming.focus_tab = true;
        s.texts.ctext_known.text = "Hallo %name%
Zeile 2
"
        .into();
        s.texts.ctext_unknown.enabled = false;
        s.calls[0].note = "Zeile 1
Zeile 2"
            .into();
        s.calls[0].qth = "Salzburg".into();
        s.save(dir.path()).unwrap();
        let raw = std::fs::read_to_string(dir.path().join(FILE_NAME)).unwrap();
        assert!(raw.contains("accept = \"known\""));
        assert_eq!(Settings::load(dir.path()), s);
    }

    #[test]
    fn terminal_settings_default_and_clamp() {
        let d = Settings::default();
        assert!(d.terminal.restore_tabs);
        assert_eq!(d.terminal.max_entries, 1500);
        let mut s = sample();
        s.terminal.max_entries = 5;
        assert_eq!(s.sanitize().len(), 1);
        assert_eq!(s.terminal.max_entries, TERMINAL_MAX_ENTRIES_MIN);
        s.terminal.max_entries = 1_000_000;
        s.sanitize();
        assert_eq!(s.terminal.max_entries, TERMINAL_MAX_ENTRIES_MAX);
    }

    #[test]
    fn sanitize_drops_invalid_own_website() {
        let mut s = sample();
        s.calls[0].website = "javascript:alert(1)".into();
        let notes = s.sanitize();
        assert_eq!(notes.len(), 1);
        assert_eq!(s.calls[0].website, "");
        let mut ok = sample();
        ok.calls[0].website = "https://oe2wao.example".into();
        assert!(ok.sanitize().is_empty());
        assert_eq!(ok.calls[0].website, "https://oe2wao.example");
    }

    #[test]
    fn settings_without_diagnostics_section_loads_default() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join(FILE_NAME),
            "[station]
call = \"OE2WAO\"
[monitor]
hex = true
",
        )
        .unwrap();
        let l = Settings::load(dir.path());
        assert!(l.load_note.as_deref().unwrap().contains("übernommen"));
        assert_eq!(l.default_call(), Some("OE2WAO"));
        assert_eq!(l.diagnostics.log_level, LogLevel::Info);

        // Gespeicherte Stufe kommt wieder; Werte kleingeschrieben.
        let mut s = l.clone();
        s.diagnostics.log_level = LogLevel::Debug;
        s.save(dir.path()).unwrap();
        let text = std::fs::read_to_string(dir.path().join(FILE_NAME)).unwrap();
        assert!(text.contains("[diagnostics]"), "{text}");
        assert!(text.contains("log_level = \"debug\""), "{text}");
        assert_eq!(
            Settings::load(dir.path()).diagnostics.log_level,
            LogLevel::Debug
        );
    }

    #[test]
    fn mail_defaults_and_old_file_without_section() {
        let m = MailSettings::default();
        assert!(!m.tcp_ready());
        assert_eq!((m.pop3_port, m.smtp_port, m.nntp_port), (8110, 8025, 8119));
        assert_eq!(m.interval_min, 15);
        assert_eq!(m.charset, MailCharset::Latin1);
        let s: Settings = toml::from_str(
            "[station]
call = \"OE2WAO\"
",
        )
        .unwrap();
        assert!(s.calls.is_empty());
        let s: Settings = toml::from_str(
            "[[calls]]
call = \"OE2WAO\"
[calls.mail]
host = \"x\"
charset = \"cp437\"
",
        )
        .unwrap();
        let m = &s.calls[0].mail;
        assert_eq!(m.charset, MailCharset::Cp437);
        assert!(m.tcp_ready());
        assert_eq!(m.pop3_port, 8110);
        assert_eq!(
            Settings::default().default_call_mail(),
            &MailSettings::default()
        );
    }

    #[test]
    fn winlink_settings_roundtrip_and_defaults() {
        use crate::mail::winlink::telnet::{CMS_HOST, CMS_PORT};
        let d = WinlinkSettings::default();
        assert!(!d.enabled);
        assert_eq!(d.call, "");
        assert_eq!((d.host.as_str(), d.port), (CMS_HOST, CMS_PORT));
        assert_eq!(d.interval_min, 0);
        assert!(!d.ready());
        // Ohne Abschnitt: Vorgabe.
        let s: Settings = toml::from_str("[[calls]]\ncall = \"OE2WAO\"\n").unwrap();
        assert_eq!(s.calls[0].winlink, WinlinkSettings::default());
        // Abschnitt `[calls.winlink]`, fehlende Felder mit Vorgabe.
        let s: Settings = toml::from_str(
            "[[calls]]\ncall = \"OE2WAO\"\n[calls.winlink]\nenabled = true\ncall = \"oe2wao-5\"\ninterval_min = 30\n",
        )
        .unwrap();
        let w = &s.calls[0].winlink;
        assert!(w.enabled && w.ready());
        assert_eq!(
            (w.host.as_str(), w.port, w.interval_min),
            (CMS_HOST, CMS_PORT, 30)
        );
        assert_eq!(w.effective_call("OE2WAO-1"), "OE2WAO-5");
        assert_eq!(d.effective_call("oe2wao-1"), "OE2WAO");
        // Hin und zurück über die Datei.
        let text = toml::to_string_pretty(&s).unwrap();
        assert!(text.contains("[calls.winlink]"), "{text}");
        let back: Settings = toml::from_str(&text).unwrap();
        assert_eq!(back.calls[0].winlink, s.calls[0].winlink);
        // Ohne Host oder Port nicht nutzbar.
        let mut w2 = w.clone();
        w2.host = " ".into();
        assert!(!w2.ready());
        w2.host = "127.0.0.1".into();
        w2.port = 0;
        assert!(!w2.ready());
        // Intervall wie beim Mail-Abgleich: 0 oder 5..1440.
        let mut s = s;
        s.calls[0].winlink.interval_min = 2;
        let notes = s.sanitize();
        assert_eq!(s.calls[0].winlink.interval_min, MAIL_INTERVAL_MIN);
        assert!(notes.iter().any(|n| n.contains("Winlink")), "{notes:?}");
        s.calls[0].winlink.interval_min = 0;
        s.sanitize();
        assert_eq!(s.calls[0].winlink.interval_min, 0);
        // Rufzeichen und Host getrimmt; mit Leer-/Steuerzeichen darin verworfen.
        s.calls[0].winlink.call = "  oe2wao-5 ".into();
        s.calls[0].winlink.host = " 127.0.0.1\t".into();
        let notes = s.sanitize();
        assert_eq!(s.calls[0].winlink.call, "oe2wao-5");
        assert_eq!(s.calls[0].winlink.host, "127.0.0.1");
        assert!(notes.is_empty(), "{notes:?}");
        s.calls[0].winlink.call = "OE2 WAO".into();
        s.calls[0].winlink.host = "cms.\u{7}winlink.org".into();
        let notes = s.sanitize();
        assert_eq!(s.calls[0].winlink.call, "");
        assert_eq!(s.calls[0].winlink.host, CMS_HOST);
        assert_eq!(
            notes.iter().filter(|n| n.contains("Winlink")).count(),
            2,
            "{notes:?}"
        );
    }

    #[test]
    fn winlink_packet_defaults_and_roundtrip() {
        let d = WinlinkSettings::default();
        assert_eq!(d.prefer, WinlinkRoute::Telnet);
        let p = &d.packet;
        assert!(!p.enabled);
        assert_eq!((p.port, p.interval_min), (0, 0));
        assert!(p.gateway.is_empty() && p.via.is_empty());
        assert!(!p.ready());
        // Alte Dateien ohne `packet`/`prefer` laden mit Vorgabe.
        let s: Settings =
            toml::from_str("[[calls]]\ncall = \"OE2WAO\"\n[calls.winlink]\nenabled = true\n")
                .unwrap();
        assert_eq!(s.calls[0].winlink.packet, WinlinkPacket::default());
        assert_eq!(s.calls[0].winlink.prefer, WinlinkRoute::Telnet);
        // Hin und zurück.
        let mut s = s;
        let w = &mut s.calls[0].winlink;
        w.prefer = WinlinkRoute::Packet;
        w.packet = WinlinkPacket {
            enabled: true,
            port: 2,
            gateway: "OE2XZR-11".into(),
            via: "V OE2XGR".into(),
            interval_min: 30,
        };
        assert!(w.packet.ready());
        let text = toml::to_string_pretty(&s).unwrap();
        assert!(text.contains("prefer = \"packet\""), "{text}");
        let back: Settings = toml::from_str(&text).unwrap();
        assert_eq!(back.calls[0].winlink, s.calls[0].winlink);
        // ready: Gateway mit SSID, Weg parsebar, eingeschaltet.
        let mut p = back.calls[0].winlink.packet.clone();
        p.gateway = "OE2XZR".into();
        assert!(!p.ready());
        p.gateway = "OE2XZR-11".into();
        p.via = "V".into();
        assert!(!p.ready());
        p.via = String::new();
        assert!(p.ready());
        p.enabled = false;
        assert!(!p.ready());
    }

    /// Speichern aus Optionen → Winlink prüft Gateway und Weg wie der
    /// PR-Box-Abruf über Funk (gleiche Fehlertexte für den Weg).
    #[test]
    fn winlink_packet_validate() {
        let mut p = WinlinkPacket::default();
        assert_eq!(p.validate(), Ok(()));
        // Weg ohne Gateway, ausgeschaltet: noch nicht eingerichtet.
        p.via = "V".into();
        assert_eq!(p.validate(), Ok(()));
        p.enabled = true;
        assert_eq!(p.validate(), Err(MSG_GATEWAY_MISSING.to_string()));
        p.gateway = "OE2XZR".into();
        assert_eq!(p.validate(), Err(MSG_GATEWAY_SSID.to_string()));
        p.gateway = "OE2XZR-11".into();
        assert_eq!(p.validate(), Err("Rufzeichen nach V fehlt".to_string()));
        p.via = "OE2XZR, OE2XZR-16".into();
        assert!(p.validate().unwrap_err().contains("OE2XZR-16"));
        p.via = "V OE2XGR, OE2XZR".into();
        assert_eq!(p.validate(), Ok(()));
        p.enabled = false;
        p.gateway = "oe2 xzr-11".into();
        assert_eq!(p.validate(), Err(MSG_GATEWAY_SSID.to_string()));
    }

    #[test]
    fn winlink_packet_sanitize() {
        let mut s: Settings = toml::from_str("[[calls]]\ncall = \"OE2WAO\"\n").unwrap();
        s.calls[0].winlink.packet.gateway = "oe2xzr-11 ".into();
        let notes = s.sanitize();
        assert_eq!(s.calls[0].winlink.packet.gateway, "OE2XZR-11");
        assert!(notes.is_empty(), "{notes:?}");
        s.calls[0].winlink.packet.gateway = "OE2 XZR-11".into();
        let notes = s.sanitize();
        assert_eq!(s.calls[0].winlink.packet.gateway, "");
        assert!(notes.iter().any(|n| n.contains("Winlink")), "{notes:?}");
        s.calls[0].winlink.packet.interval_min = 5;
        let notes = s.sanitize();
        assert_eq!(s.calls[0].winlink.packet.interval_min, 10);
        assert!(notes.iter().any(|n| n.contains("Winlink")), "{notes:?}");
        s.calls[0].winlink.packet.interval_min = 0;
        assert!(s.sanitize().is_empty());
        assert_eq!(s.calls[0].winlink.packet.interval_min, 0);
        // Unbekannter Weg (prefer) wird Telnet.
        let s: Settings = toml::from_str(
            "[[calls]]\ncall = \"OE2WAO\"\n[calls.winlink]\nprefer = \"satellit\"\n",
        )
        .unwrap();
        assert_eq!(s.calls[0].winlink.prefer, WinlinkRoute::Telnet);
    }

    #[test]
    fn mail_tcp_enabled_compat_and_radio() {
        let one = |m: &str| -> MailSettings {
            let s: Settings =
                serde_json::from_str(&format!(r#"{{"calls":[{{"call":"A1B","mail":{m}}}]}}"#))
                    .unwrap();
            s.calls[0].mail.clone()
        };
        assert!(one(r#"{"host":"prbox.example"}"#).tcp_enabled);
        assert!(!one(r#"{"host":""}"#).tcp_enabled);
        let m = one(r#"{"host":"h","tcp_enabled":false}"#);
        assert!(!m.tcp_enabled && !m.tcp_ready());
        assert!(m.any_configured());
        let mut r = MailRadioSettings::default();
        assert_eq!((r.interval_min, r.board_titles), (30, 30));
        for (i, want) in [(5, 10), (0, 0), (10, 10), (45, 45)] {
            r.interval_min = i;
            r.clamp();
            assert_eq!(r.interval_min, want);
        }
        for (t, want) in [(500, 200), (3, 10), (30, 30)] {
            r.board_titles = t;
            r.clamp();
            assert_eq!(r.board_titles, want);
        }
        let mut m = MailSettings::default();
        assert!(!m.radio_configured() && !m.radio_ready() && m.validate().is_ok());
        m.radio.box_call = "OE2XZR-8".into();
        assert!(m.radio_configured() && !m.radio_ready());
        m.radio.enabled = true;
        assert!(m.radio_ready() && m.validate().is_ok());
        // V auch hinter einem Knoten (Digi für den Schritt zur Box).
        m.radio.via = "OE2XZR, V DB0ABC".into();
        assert!(m.validate().is_ok());
        m.radio.via = "OE2XZR, V".into();
        assert!(m.validate().is_err());
        let s: Settings = toml::from_str(
            "[[calls]]\ncall = \"OE2WAO\"\n[calls.mail.radio]\nbox_type = \"openbcm\"\nbox_call = \"A1B\"\n",
        )
        .unwrap();
        assert_eq!(s.calls[0].mail.radio.box_type, BoxType::OpenBcm);
        for (text, erwartet) in [
            ("bpq", BoxType::Bpq),
            ("fbb", BoxType::Fbb),
            ("auto", BoxType::Auto),
        ] {
            let s: Settings = toml::from_str(&format!(
                "[[calls]]
call = \"OE2WAO\"
[calls.mail.radio]
box_type = \"{text}\"
"
            ))
            .unwrap();
            assert_eq!(s.calls[0].mail.radio.box_type, erwartet);
        }
        assert_eq!(MailRadioSettings::default().box_type, BoxType::Auto);
    }

    /// Alte Dateien schreiben `box_type = "openbcm"` auch ohne Einrichtung:
    /// beim Laden steht der Boxtyp dann auf Automatisch. Eine Einrichtung
    /// (Box-Rufzeichen oder eingeschaltet) bleibt unverändert.
    #[test]
    fn unused_radio_box_type_loads_as_auto() {
        let dir = tempfile::tempdir().unwrap();
        let file = |radio: &str| {
            std::fs::write(
                dir.path().join(FILE_NAME),
                format!(
                    "[[calls]]\ncall = \"OE2WAO\"\n[calls.mail.radio]\nbox_type = \"openbcm\"\n{radio}"
                ),
            )
            .unwrap();
            Settings::load(dir.path()).calls[0].mail.radio.box_type
        };
        assert_eq!(file("enabled = false\nbox_call = \"\"\n"), BoxType::Auto);
        assert_eq!(file(""), BoxType::Auto);
        assert_eq!(file("box_call = \"OE0BOX\"\n"), BoxType::OpenBcm);
        assert_eq!(file("enabled = true\n"), BoxType::OpenBcm);
        // Andere Typen bleiben.
        std::fs::write(
            dir.path().join(FILE_NAME),
            "[[calls]]\ncall = \"OE2WAO\"\n[calls.mail.radio]\nbox_type = \"fbb\"\n",
        )
        .unwrap();
        assert_eq!(
            Settings::load(dir.path()).calls[0].mail.radio.box_type,
            BoxType::Fbb
        );
    }

    #[test]
    fn radio_port_defaults_to_first_port() {
        let mut s = Settings::default();
        s.ports.push(sample().ports[0].clone());
        let id = s.ports[0].id;
        s.set_single_call("OE2WAO", 0);
        s.sanitize();
        assert_eq!(s.calls[0].mail.radio.port, 0);
        s.calls[0].mail.radio.box_call = "OE2XZR-8".into();
        s.sanitize();
        assert_eq!(s.calls[0].mail.radio.port, id.0);
    }

    #[test]
    fn winlink_packet_port_defaults_to_first_port() {
        let mut s = Settings::default();
        s.ports.push(sample().ports[0].clone());
        let id = s.ports[0].id;
        s.set_single_call("OE2WAO", 0);
        s.sanitize();
        // Ohne Gateway bleibt die Voreinstellung unverändert.
        assert_eq!(s.calls[0].winlink.packet.port, 0);
        s.calls[0].winlink.packet.gateway = "oe2xzr-11".into();
        s.sanitize();
        assert_eq!(s.calls[0].winlink.packet.port, id.0);
        // Ein gesetzter Port bleibt.
        s.calls[0].winlink.packet.port = 7;
        s.sanitize();
        assert_eq!(s.calls[0].winlink.packet.port, 7);
    }

    #[test]
    fn winlink_packet_port_zero_skips_modem_ports() {
        let mut s = Settings::default();
        s.ports.push(ext_modem(7, 8515));
        s.set_single_call("OE0ABC", 0);
        s.calls[0].winlink.packet.gateway = "OE0RMS-10".into();
        s.sanitize();
        // Nur ein Modemport: 0 bleibt.
        assert_eq!(s.calls[0].winlink.packet.port, 0);
        let other = sample().ports[0].clone();
        let id = other.id.0;
        s.ports.push(other);
        s.sanitize();
        assert_eq!(s.calls[0].winlink.packet.port, id);
    }

    #[test]
    fn winlink_modem_validate() {
        let mut m = WinlinkModem::default();
        assert_eq!(m.validate(), Ok(()));
        m.enabled = true;
        assert_eq!(m.validate(), Ok(()));
        m.gateway = "oe0rms".into();
        m.interval_min = MAIL_RADIO_INTERVAL_MIN;
        assert_eq!(m.validate(), Ok(()));
        m.gateway = "OE0 RMS".into();
        assert_eq!(m.validate(), Err(MSG_MODEM_GATEWAY.to_string()));
        m.gateway = "OE0RMS-10".into();
        m.interval_min = MAIL_RADIO_INTERVAL_MIN - 1;
        assert_eq!(m.validate(), Err(MSG_MODEM_INTERVAL.to_string()));
        m.interval_min = 0;
        assert_eq!(m.validate(), Ok(()));
    }

    #[test]
    fn mail_interval_is_clamped() {
        for (given, want) in [(0, 0), (1, 5), (5, 5), (30, 30), (1440, 1440), (9999, 1440)] {
            let mut s = Settings::default();
            s.set_single_call("OE2WAO", 0);
            s.calls[0].mail.interval_min = given;
            let notes = s.sanitize();
            assert_eq!(s.calls[0].mail.interval_min, want, "{given}");
            assert_eq!(notes.is_empty(), given == want, "{given}");
        }
    }

    #[test]
    fn mail_effective_user_and_home_bbs() {
        let mut m = MailSettings::default();
        assert_eq!(m.effective_user("OE2WAO-1"), "OE2WAO");
        assert_eq!(m.effective_user("oe2wao"), "OE2WAO");
        m.user = "DL1ABC".into();
        assert_eq!(m.effective_user("OE2WAO-1"), "DL1ABC");
        m.host = "prbox.oe2xzr.hamnet.radio".into();
        assert_eq!(m.effective_home_bbs(), "OE2XZR");
        m.host = "mailbox.example.org".into();
        assert_eq!(m.effective_home_bbs(), "MAILBOX");
        m.host = "192.168.1.5".into();
        assert_eq!(m.effective_home_bbs(), "");
        m.host = "44.143.1.2".into();
        assert_eq!(m.effective_home_bbs(), "");
        m.host = "fe80::1".into();
        assert_eq!(m.effective_home_bbs(), "");
        m.home_bbs = "oe2abc".into();
        assert_eq!(m.effective_home_bbs(), "OE2ABC");
    }

    #[test]
    fn mail_settings_roundtrip() {
        let mut s = Settings::default();
        s.set_single_call("OE2WAO", 0);
        s.calls[0].mail.host = "box.hamnet".into();
        s.calls[0].mail.charset = MailCharset::Utf8;
        let d = tempfile::tempdir().unwrap();
        s.save(d.path()).unwrap();
        assert_eq!(Settings::load(d.path()).calls[0].mail, s.calls[0].mail);
    }

    #[test]
    fn transfer_defaults_old_file_and_roundtrip() {
        let t = TransferSettings::default();
        assert!(t.autobin_receive);
        assert!(t.download_dir.is_empty());
        assert!(t.effective_download_dir().ends_with("hamterm"));
        let s: Settings = toml::from_str(
            "[station]
call = \"OE2WAO\"
",
        )
        .unwrap();
        assert_eq!(s.transfer, TransferSettings::default());
        let s: Settings = toml::from_str(
            "[transfer]
autobin_receive = false
",
        )
        .unwrap();
        assert!(!s.transfer.autobin_receive);
        let d = tempfile::tempdir().unwrap();
        let mut s = Settings::default();
        s.transfer.download_dir = d.path().to_string_lossy().into_owned();
        s.transfer.autobin_receive = false;
        assert_eq!(s.transfer.effective_download_dir(), d.path());
        s.save(d.path()).unwrap();
        let text = std::fs::read_to_string(d.path().join(FILE_NAME)).unwrap();
        assert!(text.contains("[transfer]"), "{text}");
        assert_eq!(Settings::load(d.path()).transfer, s.transfer);
    }

    #[test]
    fn relative_download_dir_falls_back_to_default() {
        for rel in ["Funk", "./dl", r"..\x", "dl/sub"] {
            let t = TransferSettings {
                download_dir: rel.into(),
                autobin_receive: true,
            };
            assert_eq!(
                t.effective_download_dir(),
                crate::transfer::files::default_download_dir(),
                "{rel}"
            );
        }
    }

    fn kiss_tcp(id: u32, host: &str, port: u16, channel: u8) -> PortSettings {
        PortSettings {
            id: PortId(id),
            name: format!("tcp{id}"),
            enabled: true,
            kind: PortKind::KissTcp {
                host: host.into(),
                port,
                channel,
                tnc: Default::default(),
            },
            link: LinkParams::default(),
            tx_charset: Charset::default(),
        }
    }

    fn kiss_serial(id: u32, device: &str) -> PortSettings {
        PortSettings {
            id: PortId(id),
            name: format!("ser{id}"),
            enabled: true,
            kind: PortKind::KissSerial {
                device: device.into(),
                baud: 9600,
                channel: 0,
                init: KissInit::Kenwood,
                init_lines: vec![],
                exit_kiss: false,
                data_band: 0,
                tnc: Default::default(),
            },
            link: LinkParams::default(),
            tx_charset: Charset::default(),
        }
    }

    #[test]
    fn port_enabled_and_tnc_defaults_on_load() {
        // Ältere Dateien ohne `enabled`/`tnc`: Port an, Parameter des Geräts.
        let p: PortSettings = serde_json::from_str(
            r#"{"id":3,"name":"D72","kind":{"type":"kiss_serial","device":"COM16"}}"#,
        )
        .unwrap();
        assert!(p.enabled);
        let PortKind::KissSerial { tnc, .. } = &p.kind else {
            panic!("{:?}", p.kind)
        };
        assert_eq!(tnc, &TncSettings::default());
        assert!(tnc.use_device);
        let Some(PortConfig::KissSerial(c)) = p.port_config() else {
            unreachable!()
        };
        assert_eq!(c.tnc, None);
        // Eigene Parameter gehen an den Port-Task.
        let p: PortSettings = serde_json::from_str(
            r#"{"id":2,"name":"Dw","enabled":false,"kind":{"type":"kiss_tcp","tnc":{"use_device":false,"txdelay_ms":250}}}"#,
        )
        .unwrap();
        assert!(!p.enabled);
        let Some(PortConfig::KissTcp(c)) = p.port_config() else {
            unreachable!()
        };
        let t = c.tnc.unwrap();
        assert_eq!((t.txdelay_ms, t.persist, t.slottime_ms), (250, 63, 100));
        // Ausschalten ändert die Konfiguration des Port-Tasks nicht.
        let mut q = p.clone();
        q.enabled = true;
        assert!(p.same_transport(&q));
        assert_eq!(serde_json::to_value(&q).unwrap()["enabled"], true);
    }

    #[test]
    fn disabled_ports_may_share_a_device_and_tnc_times_checked() {
        let mut b = kiss_serial(2, "COM5");
        b.enabled = false;
        assert!(validate_ports(&[kiss_serial(1, "COM5"), b.clone()]).is_ok());
        b.enabled = true;
        assert!(validate_ports(&[kiss_serial(1, "COM5"), b]).is_err());
        // Doppelte Kennung bleibt auch ausgeschaltet ein Fehler.
        let mut c = kiss_serial(1, "COM6");
        c.enabled = false;
        assert!(validate_ports(&[kiss_serial(1, "COM5"), c]).is_err());
        let mut d = kiss_tcp(4, "127.0.0.1", 8001, 0);
        if let PortKind::KissTcp { tnc, .. } = &mut d.kind {
            tnc.txdelay_ms = 2560;
        }
        let e = validate_ports(&[d]).unwrap_err();
        assert!(e.contains("2550"), "{e}");
    }

    #[test]
    fn axudp_keepalive_defaults_on_and_off_survives_toml() {
        let mut s = Settings::default();
        s.ports.push(serde_json::from_str::<PortSettings>(
            r#"{"id":1,"name":"Hub","kind":{"type":"axudp","remote_host":"h","remote_port":1,"local_port":2}}"#,
        ).unwrap());
        assert!(matches!(
            s.ports[0].kind,
            PortKind::Axudp {
                keepalive: true,
                ..
            }
        ));
        if let PortKind::Axudp { keepalive, .. } = &mut s.ports[0].kind {
            *keepalive = false;
        }
        let back: Settings = toml::from_str(&toml::to_string(&s).unwrap()).unwrap();
        assert!(matches!(
            back.ports[0].kind,
            PortKind::Axudp {
                keepalive: false,
                ..
            }
        ));
        let Some(PortConfig::Axudp(c)) = back.ports[0].port_config() else {
            panic!()
        };
        assert!(!c.keepalive);
    }

    #[test]
    fn old_axudp_json_loads_as_axudp() {
        let old = r#"{"axudp":{"id":3,"name":"Hub","remote_host":"44.143.40.90","remote_port":10094,"local_port":10095},"link":{"paclen":128,"maxframe":3,"n2":5,"t1_init_ms":4000,"t1_min_ms":1500,"t1_max_ms":20000,"t3_ms":120000},"tx_charset":"Cp437"}"#;
        let p: PortSettings = serde_json::from_str(old).unwrap();
        assert_eq!(p.id, PortId(3));
        assert_eq!(p.name, "Hub");
        assert_eq!(
            p.kind,
            PortKind::Axudp {
                remote_host: "44.143.40.90".into(),
                remote_port: 10094,
                local_port: 10095,
                keepalive: true,
            }
        );
        assert_eq!(
            p.link,
            LinkParams {
                paclen: 128,
                maxframe: 3,
                n2: 5,
                t1_init_ms: 4000,
                t1_min_ms: 1500,
                t1_max_ms: 20000,
                t3_ms: 120_000,
                radio_baud: 1200,
            }
        );
        assert_eq!(p.tx_charset, Charset::Cp437);
        let v: serde_json::Value = serde_json::to_value(&p).unwrap();
        assert_eq!(v["kind"]["type"], "axudp");
        assert_eq!(v["kind"]["local_port"], 10095);
        assert_eq!(v["id"], 3);
        assert_eq!(v["name"], "Hub");
        assert!(v.get("axudp").is_none(), "{v}");
        assert_eq!(serde_json::from_value::<PortSettings>(v).unwrap(), p);
    }

    #[test]
    fn old_settings_toml_with_axudp_loads_and_saves_new_form() {
        // Datei aus 0.6.0 und früher.
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join(FILE_NAME),
            r#"[station]
call = "OE2WAO"

[[ports]]
tx_charset = "Utf8"

[ports.axudp]
id = 1
name = "Hub"
remote_host = "44.143.40.90"
remote_port = 10094
local_port = 10094

[ports.link]
paclen = 128
"#,
        )
        .unwrap();
        let l = Settings::load(dir.path());
        assert!(l.load_note.as_deref().unwrap().contains("übernommen"));
        assert_eq!(l.calls[0].profiles[0].ports, vec![1], "alte Port-Form");
        assert_eq!(l.ports.len(), 1);
        let p = &l.ports[0];
        assert_eq!((p.id, p.name.as_str()), (PortId(1), "Hub"));
        assert_eq!(p.link.paclen, 128);
        assert_eq!(p.link.radio_baud, 1200);
        assert_eq!(p.tx_charset, Charset::Utf8);
        assert!(p.is_axudp());
        l.save(dir.path()).unwrap();
        let text = std::fs::read_to_string(dir.path().join(FILE_NAME)).unwrap();
        assert!(!text.contains("[ports.axudp]"), "{text}");
        assert!(text.contains("type = \"axudp\""), "{text}");
        assert_eq!(
            Settings::load(dir.path()),
            Settings {
                load_note: None,
                ..l
            }
        );
    }

    #[test]
    fn port_without_kind_or_axudp_is_an_error() {
        assert!(serde_json::from_str::<PortSettings>(r#"{"id":1,"name":"x"}"#).is_err());
        assert!(
            serde_json::from_str::<PortSettings>(r#"{"name":"x","kind":{"type":"kiss_tcp"}}"#)
                .is_err()
        );
    }

    #[test]
    fn kiss_defaults() {
        let p: PortSettings =
            serde_json::from_str(r#"{"id":2,"name":"Dw","kind":{"type":"kiss_tcp"}}"#).unwrap();
        assert_eq!(
            p.kind,
            PortKind::KissTcp {
                host: "127.0.0.1".into(),
                port: 8001,
                channel: 0,
                tnc: Default::default(),
            }
        );
        assert_eq!(p.link, LinkParams::default());
        assert_eq!(p.link.radio_baud, 1200);
        let p: PortSettings = serde_json::from_str(
            r#"{"id":3,"name":"D75","kind":{"type":"kiss_serial","device":"COM5"}}"#,
        )
        .unwrap();
        assert_eq!(
            p.kind,
            PortKind::KissSerial {
                device: "COM5".into(),
                baud: 9600,
                channel: 0,
                init: KissInit::None,
                init_lines: vec![],
                exit_kiss: false,
                data_band: 0,
                tnc: Default::default(),
            }
        );
        let v = serde_json::to_value(&p).unwrap();
        assert_eq!(v["kind"]["type"], "kiss_serial");
        assert_eq!(v["kind"]["init"], "none");
        let p: PortSettings = serde_json::from_str(
            r#"{"id":4,"name":"D72","kind":{"type":"kiss_serial","device":"COM6","init":"custom","init_lines":["KISS ON"],"exit_kiss":true}}"#,
        )
        .unwrap();
        assert!(matches!(
            &p.kind,
            PortKind::KissSerial { init: KissInit::Custom, init_lines, exit_kiss: true, .. }
                if init_lines == &["KISS ON"]
        ));
    }

    #[test]
    fn kiss_ports_roundtrip_in_toml() {
        let dir = tempfile::tempdir().unwrap();
        let mut s = sample();
        s.ports.push(kiss_tcp(2, "127.0.0.1", 8001, 1));
        let mut ser = kiss_serial(3, "/dev/ttyACM0");
        ser.link.radio_baud = 9600;
        if let PortKind::KissSerial {
            init, init_lines, ..
        } = &mut ser.kind
        {
            *init = KissInit::Custom;
            *init_lines = vec!["KISS ON".into(), "RESTART".into()];
        }
        s.ports.push(ser);
        s.save(dir.path()).unwrap();
        let text = std::fs::read_to_string(dir.path().join(FILE_NAME)).unwrap();
        assert!(text.contains("type = \"kiss_tcp\""), "{text}");
        assert!(text.contains("init = \"custom\""), "{text}");
        assert_eq!(Settings::load(dir.path()), s);
    }

    #[test]
    fn port_config_per_kind() {
        let mut p = kiss_serial(3, " COM5 ");
        p.link.radio_baud = 9600;
        match p.port_config().unwrap() {
            PortConfig::KissSerial(c) => {
                assert_eq!(c.device, "COM5");
                assert_eq!(c.radio_baud, 9600);
                assert_eq!(c.init, KissInit::Kenwood);
                assert_eq!(c.id, PortId(3));
            }
            other => panic!("{other:?}"),
        }
        assert!(p.is_serial());
        match kiss_tcp(2, "dw.local", 8002, 1).port_config().unwrap() {
            PortConfig::KissTcp(c) => {
                assert_eq!((c.host.as_str(), c.port, c.channel), ("dw.local", 8002, 1))
            }
            other => panic!("{other:?}"),
        }
        match sample().ports[0].port_config().unwrap() {
            PortConfig::Axudp(c) => assert_eq!((c.name.as_str(), c.local_port), ("Hub", 10094)),
            other => panic!("{other:?}"),
        }
        // Funk-Datenrate gehört zur Konfiguration des seriellen Ports, nicht zu TCP.
        let mut q = p.clone();
        q.link.radio_baud = 1200;
        assert!(!p.same_transport(&q));
        let t = kiss_tcp(2, "dw.local", 8002, 1);
        let mut u = t.clone();
        u.link.radio_baud = 9600;
        u.name = "anders".into();
        assert!(t.same_transport(&u));
    }

    fn soundcard(id: u32, input: &str, output: &str, ptt_device: &str) -> PortSettings {
        PortSettings {
            id: PortId(id),
            name: format!("snd{id}"),
            enabled: true,
            kind: PortKind::Soundcard {
                input_device: input.into(),
                output_device: output.into(),
                channel: AudioChannel::Mono,
                modem: ModemSettings::default(),
                tx_level: 50,
                ptt: PttKind::Rts,
                ptt_device: ptt_device.into(),
                civ_address: 0xA4,
                civ_baud: 115_200,
                ptt_gpio: 3,
                tnc: Default::default(),
            },
            link: LinkParams::default(),
            tx_charset: Charset::default(),
        }
    }

    #[test]
    fn soundcard_port_roundtrips_json() {
        let p = PortSettings {
            kind: PortKind::Soundcard {
                input_device: "USB Audio In".into(),
                output_device: "USB Audio Out".into(),
                channel: AudioChannel::Left,
                modem: ModemSettings::default(),
                tx_level: 70,
                ptt: PttKind::Civ,
                ptt_device: "COM7".into(),
                civ_address: 0x94,
                civ_baud: 19_200,
                ptt_gpio: 3,
                tnc: TncSettings {
                    use_device: false,
                    txdelay_ms: 400,
                    ..Default::default()
                },
            },
            ..soundcard(4, "", "", "")
        };
        let j = serde_json::to_string(&p).unwrap();
        assert!(j.contains(r#""type":"soundcard""#), "{j}");
        assert!(j.contains(r#""channel":"left""#), "{j}");
        assert!(j.contains(r#""modem":{"mode":"afsk","baud":1200"#), "{j}");
        assert!(j.contains(r#""ptt":"civ""#), "{j}");
        let back: PortSettings = serde_json::from_str(&j).unwrap();
        assert_eq!(back, p);
        // Nur der Typ: Vorgaben.
        let j = r#"{"id":5,"name":"x","kind":{"type":"soundcard"}}"#;
        let d: PortSettings = serde_json::from_str(j).unwrap();
        assert_eq!(
            d.kind,
            PortKind::Soundcard {
                input_device: String::new(),
                output_device: String::new(),
                channel: AudioChannel::Mono,
                modem: ModemSettings::default(),
                tx_level: 50,
                ptt: PttKind::Rts,
                ptt_device: String::new(),
                civ_address: 0xA4,
                civ_baud: 115_200,
                ptt_gpio: 3,
                tnc: TncSettings::default(),
            }
        );
        // TOML wie die Einstellungsdatei.
        let dir = tempfile::tempdir().unwrap();
        let mut s = sample();
        s.ports.push(p);
        s.save(dir.path()).unwrap();
        assert_eq!(Settings::load(dir.path()), s);
    }

    #[test]
    fn port_config_soundcard() {
        let mut p = soundcard(6, "In", "Out", "COM5");
        if let PortKind::Soundcard {
            tnc, tx_level, ptt, ..
        } = &mut p.kind
        {
            *tnc = TncSettings {
                use_device: true,
                txdelay_ms: 450,
                persist: 100,
                slottime_ms: 50,
                txtail_ms: 20,
                full_duplex: true,
            };
            *tx_level = 35;
            *ptt = PttKind::Dtr;
        }
        let PortKind::Soundcard { tnc, .. } = &p.kind else {
            unreachable!()
        };
        let expect = tnc.values();
        assert_eq!(expect.txdelay_ms, 450);
        assert!(expect.full_duplex);
        match p.port_config().unwrap() {
            PortConfig::Soundcard(c) => {
                assert_eq!(c.input_device, "In");
                assert_eq!(c.output_device, "Out");
                assert_eq!(c.tnc, expect);
                assert_eq!(c.modems.len(), 1);
                let m = &c.modems[0];
                assert_eq!(m.id, PortId(6));
                assert_eq!(m.tx_level, 35);
                assert_eq!(m.modem, hamterm_modem::ModemParams::AFSK1200);
                assert_eq!(m.txdelay_ms, 450);
                assert_eq!(m.txtail_ms, 20);
                assert_eq!(c.ptt.kind, PttKind::Dtr);
                assert_eq!(c.ptt.device, "COM5");
            }
            other => panic!("{other:?}"),
        }
        assert!(p.holds_device());
        assert!(!p.is_serial());
        assert!(kiss_serial(1, "COM5").holds_device());
        assert!(!kiss_tcp(1, "h", 1, 0).holds_device());
    }

    #[test]
    fn validate_rejects_empty_devices() {
        let e = validate_ports(&[soundcard(1, "", "Out", "COM5")]).unwrap_err();
        assert!(e.contains("Eingangsgerät"), "{e}");
        let e = validate_ports(&[soundcard(1, "In", "  ", "COM5")]).unwrap_err();
        assert!(e.contains("Ausgangsgerät"), "{e}");
        assert!(validate_ports(&[soundcard(1, "In", "Out", "COM5")]).is_ok());
    }

    #[test]
    fn validate_rejects_missing_ptt_device() {
        let e = validate_ports(&[soundcard(1, "In", "Out", " ")]).unwrap_err();
        assert!(e.contains("PTT"), "{e}");
        // ohne PTT-Steuerung kein Gerät nötig
        let mut p = soundcard(1, "In", "Out", "");
        if let PortKind::Soundcard { ptt, .. } = &mut p.kind {
            *ptt = PttKind::None;
        }
        assert!(validate_ports(&[p]).is_ok());
    }

    #[test]
    fn cm108_ptt_gpio_checked_and_passed_on() {
        let with_gpio = |g: u8| {
            let mut p = soundcard(1, "In", "Out", r"\\?\hid#vid_0d8c&pid_0012#1");
            if let PortKind::Soundcard { ptt, ptt_gpio, .. } = &mut p.kind {
                *ptt = PttKind::Cm108;
                *ptt_gpio = g;
            }
            p
        };
        for g in [0, 9] {
            let e = validate_ports(&[with_gpio(g)]).unwrap_err();
            assert!(e.contains("GPIO"), "{e}");
        }
        let p = with_gpio(4);
        assert!(validate_ports(std::slice::from_ref(&p)).is_ok());
        match p.port_config().unwrap() {
            PortConfig::Soundcard(c) => {
                assert_eq!(c.ptt.kind, PttKind::Cm108);
                assert_eq!(c.ptt.gpio, 4);
            }
            other => panic!("{other:?}"),
        }
        let j = serde_json::to_string(&p).unwrap();
        assert!(j.contains(r#""ptt":"cm108""#), "{j}");
        assert!(j.contains(r#""ptt_gpio":4"#), "{j}");
        // Ohne CM108 ist der GPIO-Wert egal.
        let mut q = soundcard(2, "In2", "Out2", "COM5");
        if let PortKind::Soundcard { ptt_gpio, .. } = &mut q.kind {
            *ptt_gpio = 0;
        }
        assert!(validate_ports(&[q]).is_ok());
        // Dasselbe HID-Gerät an zwei Ports ist doppelt belegt.
        let mut b = with_gpio(3);
        b.id = PortId(2);
        if let PortKind::Soundcard {
            input_device,
            output_device,
            ..
        } = &mut b.kind
        {
            *input_device = "In2".into();
            *output_device = "Out2".into();
        }
        let e = validate_ports(&[p, b]).unwrap_err();
        assert!(e.contains("doppelt"), "{e}");
    }

    fn ext_modem(id: u32, port: u16) -> PortSettings {
        let kind =
            format!(r#"{{"type":"external_modem","modem":"ardop","port":{port},"ptt":"none"}}"#);
        PortSettings {
            id: PortId(id),
            name: format!("ardop{id}"),
            enabled: true,
            kind: serde_json::from_str(&kind).unwrap(),
            link: LinkParams::default(),
            tx_charset: Charset::default(),
        }
    }

    #[test]
    fn ext_modem_defaults_and_roundtrip() {
        let j = r#"{"id":5,"name":"x","kind":{"type":"external_modem","modem":"ardop"}}"#;
        let d: PortSettings = serde_json::from_str(j).unwrap();
        assert_eq!(
            d.kind,
            PortKind::ExternalModem {
                modem: ExtModemType::Ardop,
                host: "127.0.0.1".into(),
                port: 8515,
                bandwidth: 500,
                attempts: 5,
                listen: false,
                ptt: PttKind::Rts,
                ptt_device: String::new(),
                civ_address: 0xA4,
                civ_baud: 115_200,
                ptt_gpio: 3,
                program: String::new(),
                args: String::new(),
            }
        );
        assert!(d.port_config().is_none());
        assert!(d.holds_device());
        assert!(!d.is_serial());
        let mut p = ext_modem(4, 8600);
        if let PortKind::ExternalModem {
            listen,
            program,
            args,
            bandwidth,
            ..
        } = &mut p.kind
        {
            *listen = true;
            *program = r"C:\ardop\ardopcf.exe".into();
            *args = "{port} -G 8514".into();
            *bandwidth = 2000;
        }
        let j = serde_json::to_string(&p).unwrap();
        assert!(j.contains(r#""type":"external_modem""#), "{j}");
        assert!(j.contains(r#""modem":"ardop""#), "{j}");
        assert_eq!(serde_json::from_str::<PortSettings>(&j).unwrap(), p);
        let dir = tempfile::tempdir().unwrap();
        let mut s = sample();
        s.ports.push(p);
        s.save(dir.path()).unwrap();
        assert_eq!(Settings::load(dir.path()), s);
    }

    #[test]
    fn validate_ext_modem() {
        let with = |f: &dyn Fn(&mut PortKind)| {
            let mut p = ext_modem(1, 8515);
            f(&mut p.kind);
            validate_ports(&[p])
        };
        assert_eq!(with(&|_| {}), Ok(()));
        let err = |f: &dyn Fn(&mut PortKind)| with(f).unwrap_err();
        assert_eq!(
            err(&|k| if let PortKind::ExternalModem { host, .. } = k {
                *host = "  ".into();
            }),
            "Port „ardop1“: Host fehlt"
        );
        for n in [0u16, 65535] {
            assert_eq!(
                err(&|k| if let PortKind::ExternalModem { port, .. } = k {
                    *port = n;
                }),
                format!("Port „ardop1“: Port {n} ungültig (1 bis 65534)")
            );
        }
        assert_eq!(
            err(&|k| if let PortKind::ExternalModem { bandwidth, .. } = k {
                *bandwidth = 2300;
            }),
            "Port „ardop1“: Bandbreite 2300 gibt es bei ARDOP nicht"
        );
        for n in [1u8, 16] {
            assert_eq!(
                err(&|k| if let PortKind::ExternalModem { attempts, .. } = k {
                    *attempts = n;
                }),
                format!("Port „ardop1“: Verbindungsversuche {n} ungültig (2 bis 15)")
            );
        }
        // Die ARDOP-Bandbreiten gelten nicht für VARA (eigene: `validate_vara`).
        assert_eq!(
            with(&|k| if let PortKind::ExternalModem {
                modem, bandwidth, ..
            } = k
            {
                *modem = ExtModemType::VaraHf;
                *bandwidth = 2300;
            }),
            Ok(())
        );
        assert_eq!(
            err(&|k| if let PortKind::ExternalModem { ptt, .. } = k {
                *ptt = PttKind::Rts;
            }),
            "Port „ardop1“: keine Schnittstelle für die PTT angegeben"
        );
        assert_eq!(
            err(&|k| if let PortKind::ExternalModem {
                ptt,
                ptt_device,
                ptt_gpio,
                ..
            } = k
            {
                *ptt = PttKind::Cm108;
                *ptt_device = "hid".into();
                *ptt_gpio = 9;
            }),
            "Port „ardop1“: GPIO 9 ungültig (1 bis 8)"
        );
    }

    #[test]
    fn validate_vara() {
        let vara = |id: u32, m: ExtModemType, bw: u32, n: u8| {
            let mut p = ext_modem(id, 8300);
            if let PortKind::ExternalModem {
                modem,
                bandwidth,
                attempts,
                ..
            } = &mut p.kind
            {
                *modem = m;
                *bandwidth = bw;
                *attempts = n;
            }
            p
        };
        let hf = |bw| validate_ports(&[vara(1, ExtModemType::VaraHf, bw, 5)]);
        for bw in [500, 2300, 2750] {
            assert_eq!(hf(bw), Ok(()));
        }
        assert_eq!(
            hf(1000).unwrap_err(),
            "Port „ardop1“: Bandbreite 1000 Hz für VARA HF ungültig (500, 2300 oder 2750)"
        );
        // VARA kennt keine Versuchszahl, VARA FM auch keine Bandbreite.
        assert_eq!(
            validate_ports(&[vara(1, ExtModemType::VaraHf, 2300, 0)]),
            Ok(())
        );
        assert_eq!(
            validate_ports(&[vara(1, ExtModemType::VaraFm, 1000, 0)]),
            Ok(())
        );
        assert_eq!(
            validate_ports(&[
                vara(1, ExtModemType::VaraHf, 2300, 5),
                vara(2, ExtModemType::VaraFm, 2300, 5),
            ])
            .unwrap_err(),
            "Ports „ardop1“ und „ardop2“ nutzen dasselbe Modem (127.0.0.1:8300)"
        );
    }

    #[test]
    fn ext_modem_same_host_and_port_clash() {
        let a = ext_modem(1, 8515);
        let mut b = ext_modem(2, 8515);
        if let PortKind::ExternalModem { host, .. } = &mut b.kind {
            *host = "localhost".into();
        }
        assert_eq!(
            validate_ports(&[a.clone(), b.clone()]).unwrap_err(),
            "Ports „ardop1“ und „ardop2“ nutzen dasselbe Modem (localhost:8515)"
        );
        // Ausgeschaltet belegt nichts; anderer Port ist frei.
        b.enabled = false;
        assert_eq!(validate_ports(&[a.clone(), b]), Ok(()));
        assert_eq!(validate_ports(&[a, ext_modem(2, 8525)]), Ok(()));
    }

    #[test]
    fn ext_modem_overlapping_data_port_clashes() {
        for (first, second) in [(8515, 8516), (8516, 8515)] {
            assert_eq!(
                validate_ports(&[ext_modem(1, first), ext_modem(2, second)]).unwrap_err(),
                format!(
                    "Ports „ardop1“ und „ardop2“: Datenport überschneidet sich (127.0.0.1:{second})"
                )
            );
        }
        assert_eq!(
            validate_ports(&[ext_modem(1, 8515), ext_modem(2, 8517)]),
            Ok(())
        );
    }

    #[test]
    fn ext_modem_ptt_device_conflict() {
        let with_ptt = |mut p: PortSettings, dev: &str| {
            if let PortKind::ExternalModem {
                ptt, ptt_device, ..
            } = &mut p.kind
            {
                *ptt = PttKind::Rts;
                *ptt_device = dev.into();
            }
            p
        };
        let a = with_ptt(ext_modem(1, 8515), "COM5");
        // Groß-/Kleinschreibung zählt nur unter Windows nicht (same_device).
        let other_dev = if cfg!(windows) { "com5" } else { "COM5" };
        for other in [
            with_ptt(ext_modem(2, 8525), other_dev),
            soundcard(2, "In", "Out", "COM5"),
            kiss_serial(2, "COM5"),
        ] {
            for ports in [[a.clone(), other.clone()], [other.clone(), a.clone()]] {
                let e = validate_ports(&ports).unwrap_err();
                assert!(e.contains("PTT-Schnittstelle"), "{e}");
            }
        }
    }

    fn ext_modem_settings() -> Settings {
        let mut s = Settings::default();
        s.ports.push(ext_modem(7, 8515));
        let profile = |id, ssids: &[u8], ports: &[u32]| SsidProfile {
            id,
            ssids: ssids.to_vec(),
            ports: ports.to_vec(),
            ..Default::default()
        };
        s.calls = vec![
            CallSettings {
                call: "oe2wao".into(),
                profiles: vec![profile(1, &[2, 0], &[7]), profile(2, &[9], &[1])],
                ..Default::default()
            },
            CallSettings {
                call: "kein rufzeichen".into(),
                profiles: vec![profile(3, &[1], &[7])],
                ..Default::default()
            },
            CallSettings {
                call: "N0CALL".into(),
                profiles: vec![profile(4, &[5], &[7]), profile(5, &[5, 6], &[7])],
                ..Default::default()
            },
        ];
        s
    }

    #[test]
    fn ext_modem_calls_main_first_then_pool() {
        let s = ext_modem_settings();
        assert_eq!(
            s.ext_modem_calls(PortId(7)),
            ["OE2WAO", "OE2WAO-2", "N0CALL-5", "N0CALL-6"]
        );
        assert!(s.ext_modem_calls(PortId(99)).is_empty());
    }

    #[test]
    fn new_modem_programs_lists_only_changes() {
        let set = |s: &mut Settings, prog: &str, a: &str| {
            if let PortKind::ExternalModem { program, args, .. } = &mut s.ports[0].kind {
                *program = prog.into();
                *args = a.into();
            }
        };
        let old = ext_modem_settings();
        let mut new = old.clone();
        assert!(old.new_modem_programs(&new).is_empty());
        set(&mut new, " ardopcf ", "{port}");
        let entry = vec![(
            "ardop7".to_string(),
            "ardopcf".to_string(),
            "{port}".to_string(),
        )];
        assert_eq!(old.new_modem_programs(&new), entry);
        // Unverändert (bis auf Leerraum): keine Rückfrage.
        let mut same = new.clone();
        set(&mut same, "ardopcf", " {port} ");
        assert!(new.new_modem_programs(&same).is_empty());
        // Andere Argumente zählen, ein geleertes Programm nicht.
        let mut other = new.clone();
        set(&mut other, "ardopcf", "{port} -x");
        assert_eq!(new.new_modem_programs(&other).len(), 1);
        set(&mut other, "", "");
        assert!(new.new_modem_programs(&other).is_empty());
        // Neuer Port mit Programm.
        let mut added = old.clone();
        added.ports.clear();
        assert_eq!(added.new_modem_programs(&new), entry);
    }

    #[test]
    fn ext_modem_config_passed_on() {
        let mut s = ext_modem_settings();
        if let PortKind::ExternalModem {
            host,
            listen,
            ptt,
            ptt_device,
            ptt_gpio,
            program,
            args,
            ..
        } = &mut s.ports[0].kind
        {
            *host = " 127.0.0.1 ".into();
            *listen = true;
            *ptt = PttKind::Cm108;
            *ptt_device = " hid ".into();
            *ptt_gpio = 4;
            *program = " ardopcf ".into();
            *args = "{port}".into();
        }
        s.incoming.accept = AcceptMode::All;
        let c = s.ext_modem_config(PortId(7)).unwrap();
        assert_eq!(c.id, PortId(7));
        assert_eq!(c.name, "ardop7");
        assert_eq!(c.modem, ExtModemType::Ardop);
        assert_eq!((c.host.as_str(), c.port), ("127.0.0.1", 8515));
        assert_eq!(c.calls, s.ext_modem_calls(PortId(7)));
        assert_eq!((c.bandwidth, c.attempts, c.listen), (500, 5, true));
        assert_eq!(
            c.ptt,
            PttConfig {
                kind: PttKind::Cm108,
                device: "hid".into(),
                civ_address: 0xA4,
                civ_baud: 115_200,
                gpio: 4,
            }
        );
        assert_eq!((c.program.as_str(), c.args.as_str()), ("ardopcf", "{port}"));
        s.incoming.accept = AcceptMode::Known;
        assert!(s.ext_modem_config(PortId(7)).unwrap().listen);
        s.incoming.accept = AcceptMode::None;
        assert!(!s.ext_modem_config(PortId(7)).unwrap().listen);
        assert_eq!(validate_ports(&s.ports), Ok(()), "listen bleibt erlaubt");
        // Andere Port-Arten haben keine.
        assert!(sample().ext_modem_config(PortId(1)).is_none());
    }

    #[test]
    fn ext_modem_restart_on_change() {
        let mut s = ext_modem_settings();
        s.incoming.accept = AcceptMode::All;
        assert!(s.same_port_transport(&s.clone(), PortId(7)));
        let changes: [fn(&mut PortKind); 10] = [
            |k| set_ext(k, |e| *e.listen = true),
            |k| set_ext(k, |e| *e.program = "x".into()),
            |k| set_ext(k, |e| *e.args = "x".into()),
            |k| set_ext(k, |e| *e.host = "10.0.0.1".into()),
            |k| set_ext(k, |e| *e.port = 9000),
            |k| set_ext(k, |e| *e.bandwidth = 200),
            |k| set_ext(k, |e| *e.attempts = 3),
            |k| set_ext(k, |e| *e.ptt = PttKind::Dtr),
            |k| set_ext(k, |e| *e.ptt_device = "COM9".into()),
            |k| *k = sample().ports[0].kind.clone(),
        ];
        for (i, change) in changes.iter().enumerate() {
            let mut n = s.clone();
            change(&mut n.ports[0].kind);
            assert!(!s.same_port_transport(&n, PortId(7)), "Änderung {i}");
            assert!(!n.same_port_transport(&s, PortId(7)), "Änderung {i}");
        }
        // Rufzeichen und Annahme-Regel wirken auf das Modem.
        let mut n = s.clone();
        n.calls[0].profiles[0].ssids.push(3);
        assert!(!s.same_port_transport(&n, PortId(7)));
        let mut a = s.clone();
        set_ext(&mut a.ports[0].kind, |e| *e.listen = true);
        let mut b = a.clone();
        b.incoming.accept = AcceptMode::None;
        assert!(!a.same_port_transport(&b, PortId(7)));
    }

    struct ExtFields<'a> {
        host: &'a mut String,
        port: &'a mut u16,
        bandwidth: &'a mut u32,
        attempts: &'a mut u8,
        listen: &'a mut bool,
        ptt: &'a mut PttKind,
        ptt_device: &'a mut String,
        program: &'a mut String,
        args: &'a mut String,
    }

    fn set_ext(k: &mut PortKind, f: impl FnOnce(ExtFields)) {
        let PortKind::ExternalModem {
            host,
            port,
            bandwidth,
            attempts,
            listen,
            ptt,
            ptt_device,
            program,
            args,
            ..
        } = k
        else {
            panic!("kein Modemport")
        };
        f(ExtFields {
            host,
            port,
            bandwidth,
            attempts,
            listen,
            ptt,
            ptt_device,
            program,
            args,
        });
    }

    #[test]
    fn validate_rejects_bad_tx_level_and_times() {
        let mut p = soundcard(1, "In", "Out", "COM5");
        if let PortKind::Soundcard { tx_level, .. } = &mut p.kind {
            *tx_level = 101;
        }
        let e = validate_ports(&[p]).unwrap_err();
        assert!(e.contains("Sendepegel"), "{e}");
        let mut p = soundcard(1, "In", "Out", "COM5");
        if let PortKind::Soundcard { tnc, .. } = &mut p.kind {
            tnc.txdelay_ms = 6000;
            tnc.txtail_ms = 4000;
        }
        let e = validate_ports(&[p]).unwrap_err();
        assert!(e.contains("TXDELAY und TXTAIL"), "{e}");
        let mut p = soundcard(1, "In", "Out", "COM5");
        if let PortKind::Soundcard { tnc, .. } = &mut p.kind {
            tnc.txdelay_ms = 5000;
        }
        let e = validate_ports(&[p]).unwrap_err();
        assert!(e.contains("TNC-Zeiten"), "{e}");
    }

    #[test]
    fn validate_rejects_duplicate_input_device() {
        let a = soundcard(1, "USB Audio", "Out1", "COM5");
        let b = soundcard(2, "usb audio", "Out2", "COM6");
        let e = validate_ports(&[a.clone(), b.clone()]).unwrap_err();
        assert!(e.contains("gleiches Eingangsgerät"), "{e}");
        // ausgeschaltet: erlaubt
        let mut off = b;
        off.enabled = false;
        assert!(validate_ports(&[a.clone(), off]).is_ok());
        // anderes Gerät: erlaubt
        assert!(validate_ports(&[a, soundcard(2, "Other", "Out2", "COM6")]).is_ok());
    }

    #[test]
    fn validate_rejects_duplicate_output_device() {
        let a = soundcard(1, "In1", "USB Audio Out", "COM5");
        let b = soundcard(2, "In2", "usb audio out", "COM6");
        let e = validate_ports(&[a.clone(), b.clone()]).unwrap_err();
        assert!(e.contains("gleiches Ausgangsgerät"), "{e}");
        // ausgeschaltet: erlaubt
        let mut off = b;
        off.enabled = false;
        assert!(validate_ports(&[a.clone(), off]).is_ok());
        // anderes Gerät: erlaubt
        assert!(validate_ports(&[a, soundcard(2, "In2", "Other", "COM6")]).is_ok());
    }

    #[test]
    fn validate_rejects_ptt_device_used_by_kiss_port() {
        let e = validate_ports(&[kiss_serial(1, "COM5"), soundcard(2, "In", "Out", "COM5")])
            .unwrap_err();
        assert!(e.contains("PTT") && e.contains("COM5"), "{e}");
        // Reihenfolge egal
        assert!(
            validate_ports(&[soundcard(2, "In", "Out", "COM5"), kiss_serial(1, "COM5")]).is_err()
        );
        // PTT ohne Steuerung beansprucht nichts
        let mut p = soundcard(2, "In", "Out", "COM5");
        if let PortKind::Soundcard { ptt, .. } = &mut p.kind {
            *ptt = PttKind::None;
        }
        assert!(validate_ports(&[kiss_serial(1, "COM5"), p]).is_ok());
        // ausgeschaltetes KISS belegt nichts
        let mut k = kiss_serial(1, "COM5");
        k.enabled = false;
        assert!(validate_ports(&[k, soundcard(2, "In", "Out", "COM5")]).is_ok());
        // zwei Soundkarten mit gleichem PTT-Gerät
        let e = validate_ports(&[
            soundcard(1, "In1", "Out1", "COM5"),
            soundcard(2, "In2", "Out2", "COM5"),
        ])
        .unwrap_err();
        assert!(e.contains("PTT"), "{e}");
    }

    fn fsk9600() -> ModemSettings {
        ModemSettings {
            mode: ModemModeSetting::Fsk,
            baud: 9600,
            ..ModemSettings::default()
        }
    }

    /// Weiteres Modem am Grundport `base`.
    fn modem_port(id: u32, base: u32, modem: ModemSettings) -> PortSettings {
        PortSettings {
            id: PortId(id),
            name: format!("modem{id}"),
            enabled: true,
            kind: PortKind::SoundcardModem {
                base: PortId(base),
                modem,
                tx_level: 40,
                txdelay_ms: 100,
                txtail_ms: 30,
            },
            link: LinkParams::default(),
            tx_charset: Charset::default(),
        }
    }

    fn set_modem(p: &mut PortSettings, m: ModemSettings) {
        match &mut p.kind {
            PortKind::Soundcard { modem, .. } | PortKind::SoundcardModem { modem, .. } => {
                *modem = m
            }
            _ => panic!("kein Soundkarten-Port"),
        }
    }

    #[test]
    fn modem_settings_defaults() {
        let d = ModemSettings::default();
        assert_eq!(d.mode, ModemModeSetting::Afsk);
        assert_eq!(
            (d.baud, d.afsk_mid_hz, d.afsk_shift_hz, d.scrambler),
            (1200, 1700, 1000, true)
        );
        assert_eq!(d.params(), ModemParams::AFSK1200);
        assert_eq!(
            fsk9600().params(),
            ModemParams {
                mode: hamterm_modem::ModemMode::Fsk { scrambler: true },
                baud: 9600
            }
        );
    }

    #[test]
    fn soundcard_reads_old_modem_string() {
        // Alte Datei: `"modem":"afsk1200"` und keine neuen Felder.
        let j = r#"{"id":5,"name":"x","kind":{"type":"soundcard","input_device":"In","output_device":"Out","modem":"afsk1200"}}"#;
        let p: PortSettings = serde_json::from_str(j).unwrap();
        let PortKind::Soundcard { modem, .. } = &p.kind else {
            panic!("{p:?}")
        };
        assert_eq!(*modem, ModemSettings::default());
        assert_eq!(modem.params(), ModemParams::AFSK1200);
        // Speichern und wieder lesen: derselbe Wert (JSON und TOML).
        let back: PortSettings = serde_json::from_str(&serde_json::to_string(&p).unwrap()).unwrap();
        assert_eq!(back, p);
        let dir = tempfile::tempdir().unwrap();
        let mut s = sample();
        s.ports.push(p.clone());
        s.save(dir.path()).unwrap();
        assert_eq!(Settings::load(dir.path()), s);
        // Gleiche Kanal-Konfiguration wie vor der Umstellung.
        let ch = s.sound_channels();
        assert_eq!(ch.len(), 1);
        assert_eq!(ch[0].modems[0].modem, ModemParams::AFSK1200);
        // Altes TOML mit `modem = "afsk1200"`.
        let toml_text = r#"
[[ports]]
id = 5
name = "x"
[ports.kind]
type = "soundcard"
input_device = "In"
output_device = "Out"
modem = "afsk1200"
"#;
        let s: Settings = toml::from_str(toml_text).unwrap();
        assert_eq!(s.ports[0].kind, p.kind);
        // Unbekanntes Verfahren als Text: Fehler.
        let bad = r#"{"id":5,"kind":{"type":"soundcard","modem":"afsk300"}}"#;
        assert!(serde_json::from_str::<PortSettings>(bad).is_err());
    }

    /// FX.25: fehlt es (bis 0.9.3), ist es aus; die Einstellung erreicht das
    /// Modem, macht aber aus zwei gleichen Modems keine verschiedenen.
    #[test]
    fn fx25_setting() {
        let j = r#"{"mode":"afsk","baud":1200}"#;
        let old: ModemSettings = serde_json::from_str(j).unwrap();
        assert_eq!(old.fx25, 0);
        let fx = |fx25| ModemSettings {
            fx25,
            ..ModemSettings::default()
        };
        let p = modem_port(2, 1, fx(32));
        assert_eq!(p.modem_port_config().unwrap().fx25, 32);
        let base = |fx25| {
            let mut b = soundcard(1, "In", "Out", "COM9");
            set_modem(&mut b, fx(fx25));
            b
        };
        assert_eq!(base(64).modem_port_config().unwrap().fx25, 64);
        assert!(validate_ports(&[base(64)]).is_ok());
        let e = validate_ports(&[base(0), p]).unwrap_err();
        assert!(e.contains("gleiches Modem"), "{e}");
        let e = validate_ports(&[base(20)]).unwrap_err();
        assert!(e.contains("FX.25"), "{e}");
    }

    #[test]
    fn soundcard_modem_roundtrip() {
        let p = modem_port(
            7,
            1,
            ModemSettings {
                mode: ModemModeSetting::Fsk,
                baud: 4800,
                afsk_mid_hz: 1500,
                afsk_shift_hz: 800,
                scrambler: false,
                fx25: 32,
            },
        );
        let j = serde_json::to_string(&p).unwrap();
        assert!(j.contains(r#""type":"soundcard_modem""#), "{j}");
        assert!(j.contains(r#""base":1"#), "{j}");
        assert!(j.contains(r#""mode":"fsk""#), "{j}");
        assert!(j.contains(r#""afsk_mid_hz":1500"#), "{j}");
        assert!(j.contains(r#""scrambler":false"#), "{j}");
        assert!(j.contains(r#""txdelay_ms":100"#), "{j}");
        let back: PortSettings = serde_json::from_str(&j).unwrap();
        assert_eq!(back, p);
        let dir = tempfile::tempdir().unwrap();
        let mut s = sample();
        // Beim Laden setzt `sanitize` die Funk-Datenrate aus dem Modem.
        let mut p = p;
        p.link.radio_baud = 4800;
        s.ports.push(p);
        s.save(dir.path()).unwrap();
        assert_eq!(Settings::load(dir.path()), s);
        // Fehlende Modem-Felder: Vorgaben.
        let j = r#"{"id":8,"kind":{"type":"soundcard_modem","base":1,"modem":{"mode":"fsk","baud":9600}}}"#;
        let d: PortSettings = serde_json::from_str(j).unwrap();
        let PortKind::SoundcardModem { modem, .. } = d.kind else {
            panic!()
        };
        assert_eq!(modem, fsk9600());
    }

    #[test]
    fn sound_channels_groups_modems() {
        let mut s = sample();
        s.ports.push(soundcard(11, "In", "Out", "COM5"));
        s.ports.push(modem_port(12, 11, fsk9600()));
        let mut off = modem_port(13, 11, ModemSettings::default());
        off.enabled = false;
        s.ports.push(off);
        let ch = s.sound_channels();
        assert_eq!(ch.len(), 1);
        let ids: Vec<PortId> = ch[0].modems.iter().map(|m| m.id).collect();
        assert_eq!(ids, [PortId(11), PortId(12)]);
        let m2 = &ch[0].modems[1];
        assert_eq!(m2.modem, fsk9600().params());
        assert_eq!((m2.tx_level, m2.txdelay_ms, m2.txtail_ms), (40, 100, 30));
        // Grundport gleich wie `port_config` (ohne weitere Modems).
        let Some(PortConfig::Soundcard(mut lone)) = s.ports[1].port_config() else {
            panic!()
        };
        assert_eq!(lone.modems.len(), 1);
        lone.modems.push(m2.clone());
        assert_eq!(ch[0], lone);
        // Kanal-Zugehörigkeit.
        assert_eq!(s.ports[1].sound_base(), Some(PortId(11)));
        assert_eq!(s.ports[2].sound_base(), Some(PortId(11)));
        assert_eq!(s.ports[0].sound_base(), None);
        assert_eq!(s.sound_channel(PortId(11)).as_ref(), Some(&ch[0]));
        assert!(s.sound_channel(PortId(12)).is_none());
        // Grundport aus: kein Kanal, das Modem bleibt still.
        s.ports[1].enabled = false;
        assert!(s.sound_channels().is_empty());
        assert!(s.sound_channel(PortId(11)).is_none());
    }

    #[test]
    fn lone_soundcard_channel_equals_port_config() {
        let mut s = sample();
        s.ports.push(soundcard(11, "In", "Out", "COM5"));
        let Some(PortConfig::Soundcard(c)) = s.ports[1].port_config() else {
            panic!()
        };
        assert_eq!(s.sound_channels(), vec![c]);
        // Ein weiteres Modem hat keinen eigenen Port-Task.
        assert!(modem_port(12, 11, fsk9600()).port_config().is_none());
        assert!(modem_port(12, 11, fsk9600()).holds_device());
    }

    #[test]
    fn same_port_transport_compares_whole_channel() {
        let mut a = sample();
        a.ports.push(soundcard(11, "In", "Out", "COM5"));
        a.ports.push(modem_port(12, 11, fsk9600()));
        let hub = a.ports[0].id;
        // Unverändert: gleicher Kanal für beide Mitglieder.
        let b = a.clone();
        assert!(a.same_port_transport(&b, PortId(11)));
        assert!(a.same_port_transport(&b, PortId(12)));
        assert!(a.same_port_transport(&b, hub));
        // Nur Link-Parameter des Modems: kein Neustart.
        let mut b = a.clone();
        b.ports[2].link.paclen = 100;
        b.ports[2].name = "anders".into();
        assert!(a.same_port_transport(&b, PortId(11)));
        // Sendepegel, TXDelay und Kanalzugriff: kein Neustart.
        let mut b = a.clone();
        if let PortKind::SoundcardModem {
            tx_level,
            txdelay_ms,
            ..
        } = &mut b.ports[2].kind
        {
            (*tx_level, *txdelay_ms) = (90, 210);
        }
        if let PortKind::Soundcard { tnc, .. } = &mut b.ports[1].kind {
            (tnc.persist, tnc.slottime_ms) = (192, 20);
        }
        assert!(a.same_port_transport(&b, PortId(11)));
        assert!(a.same_port_transport(&b, PortId(12)));
        assert!(a.same_port_transport(&b, hub));
        // Anderes Modem: der ganze Kanal startet neu.
        let mut b = a.clone();
        set_modem(
            &mut b.ports[2],
            ModemSettings {
                fx25: 32,
                ..fsk9600()
            },
        );
        assert!(!a.same_port_transport(&b, PortId(11)));
        assert!(!a.same_port_transport(&b, PortId(12)));
        assert!(a.same_port_transport(&b, hub));
        // Weiteres Modem ausgeschaltet: Grundport startet neu.
        let mut b = a.clone();
        b.ports[2].enabled = false;
        assert!(!a.same_port_transport(&b, PortId(11)));
        // Weiteres Modem dazu: Grundport startet neu.
        let mut b = a.clone();
        b.ports.push(modem_port(13, 11, ModemSettings::default()));
        assert!(!a.same_port_transport(&b, PortId(11)));
        // Grundport geändert: auch das Modem startet neu.
        let mut b = a.clone();
        set_modem(&mut b.ports[1], fsk9600());
        set_modem(&mut b.ports[2], ModemSettings::default());
        assert!(!a.same_port_transport(&b, PortId(12)));
        // Modem an anderen Grundport gehängt.
        let mut b = a.clone();
        b.ports.push(soundcard(14, "In2", "Out2", "COM6"));
        if let PortKind::SoundcardModem { base, .. } = &mut b.ports[2].kind {
            *base = PortId(14);
        }
        assert!(!a.same_port_transport(&b, PortId(12)));
        // Port fehlt auf einer Seite: verschieden.
        assert!(!a.same_port_transport(&b, PortId(14)));
        // Andere Port-Arten wie `PortSettings::same_transport`.
        let mut b = a.clone();
        b.ports[0].link.paclen = 100;
        assert!(a.same_port_transport(&b, hub));
    }

    #[test]
    fn kiss_tnc_params_change_live_but_giving_them_up_restarts() {
        let with = |use_device, persist| {
            let mut s = sample();
            let mut p = kiss_serial(9, "COM7");
            if let PortKind::KissSerial { tnc, .. } = &mut p.kind {
                (tnc.use_device, tnc.persist) = (use_device, persist);
            }
            s.ports.push(p);
            s
        };
        let same = |a: &Settings, b: &Settings| a.same_port_transport(b, PortId(9));
        assert!(same(&with(false, 63), &with(false, 192)));
        assert!(same(&with(true, 63), &with(false, 192)));
        assert!(same(&with(true, 63), &with(true, 192)));
        assert!(!same(&with(false, 63), &with(true, 63)));
        let mut b = with(false, 63);
        if let Some(PortKind::KissSerial { device, .. }) = b.ports.last_mut().map(|p| &mut p.kind) {
            *device = "COM8".into();
        }
        assert!(!same(&with(false, 63), &b));
    }

    #[test]
    fn validate_rejects_modem_without_soundcard_base() {
        let sc = soundcard(1, "In", "Out", "COM5");
        assert!(validate_ports(&[sc.clone(), modem_port(2, 1, fsk9600())]).is_ok());
        // Grundport fehlt.
        let e = validate_ports(&[sc.clone(), modem_port(2, 9, fsk9600())]).unwrap_err();
        assert!(e.contains("Grundport") && e.contains("fehlt"), "{e}");
        // Grundport ist keine Soundkarte (umgestellt).
        let e = validate_ports(&[kiss_serial(1, "COM7"), modem_port(2, 1, fsk9600())]).unwrap_err();
        assert!(e.contains("keine Soundkarte"), "{e}");
        // Grundport ist selbst ein weiteres Modem.
        let e = validate_ports(&[
            sc.clone(),
            modem_port(2, 1, fsk9600()),
            modem_port(3, 2, ModemSettings::default()),
        ])
        .unwrap_err();
        assert!(e.contains("keine Soundkarte"), "{e}");
        // Grundport ausgeschaltet: kein Fehler.
        let mut off = sc;
        off.enabled = false;
        assert!(validate_ports(&[off, modem_port(2, 1, fsk9600())]).is_ok());
    }

    #[test]
    fn validate_rejects_duplicate_modem_on_channel() {
        let sc = soundcard(1, "In", "Out", "COM5");
        // Gleich wie der Grundport (AFSK 1200).
        let e =
            validate_ports(&[sc.clone(), modem_port(2, 1, ModemSettings::default())]).unwrap_err();
        assert!(e.contains("doppelt"), "{e}");
        // Zwei gleiche weitere Modems.
        let e = validate_ports(&[
            sc.clone(),
            modem_port(2, 1, fsk9600()),
            modem_port(3, 1, fsk9600()),
        ])
        .unwrap_err();
        assert!(e.contains("doppelt"), "{e}");
        // Anderer Scrambler, andere Töne oder andere Baud: erlaubt.
        let other_scr = ModemSettings {
            scrambler: false,
            ..fsk9600()
        };
        let other_tones = ModemSettings {
            afsk_mid_hz: 1800,
            ..ModemSettings::default()
        };
        let other_baud = ModemSettings {
            baud: 300,
            ..ModemSettings::default()
        };
        assert!(validate_ports(&[
            sc.clone(),
            modem_port(2, 1, fsk9600()),
            modem_port(3, 1, other_scr),
            modem_port(4, 1, other_tones),
            modem_port(5, 1, other_baud),
        ])
        .is_ok());
        // Bei FSK zählen die Töne nicht.
        let fsk_tones = ModemSettings {
            afsk_mid_hz: 1800,
            ..fsk9600()
        };
        assert!(validate_ports(&[
            sc.clone(),
            modem_port(2, 1, fsk9600()),
            modem_port(3, 1, fsk_tones)
        ])
        .is_err());
        // Ausgeschaltetes Duplikat: erlaubt.
        let mut off = modem_port(3, 1, fsk9600());
        off.enabled = false;
        assert!(validate_ports(&[sc.clone(), modem_port(2, 1, fsk9600()), off]).is_ok());
        // Gleiches Modem an verschiedenen Kanälen: erlaubt.
        assert!(validate_ports(&[
            sc,
            soundcard(2, "In2", "Out2", "COM6"),
            modem_port(3, 1, fsk9600()),
            modem_port(4, 2, fsk9600()),
        ])
        .is_ok());
    }

    #[test]
    fn validate_rejects_bad_afsk_tones() {
        let sc = soundcard(1, "In", "Out", "COM5");
        let tones = |mid, shift| ModemSettings {
            baud: 300,
            afsk_mid_hz: mid,
            afsk_shift_hz: shift,
            ..ModemSettings::default()
        };
        // Grenzen genau: 100 Hz und 6000 Hz.
        assert!(validate_ports(&[sc.clone(), modem_port(2, 1, tones(600, 1000))]).is_ok());
        assert!(validate_ports(&[sc.clone(), modem_port(2, 1, tones(5500, 1000))]).is_ok());
        let e = validate_ports(&[sc.clone(), modem_port(2, 1, tones(599, 1000))]).unwrap_err();
        assert!(e.contains("Töne"), "{e}");
        let e = validate_ports(&[sc.clone(), modem_port(2, 1, tones(5501, 1000))]).unwrap_err();
        assert!(e.contains("Töne"), "{e}");
        // Auch am Grundport.
        let mut p = sc.clone();
        set_modem(&mut p, tones(300, 1000));
        assert!(validate_ports(&[p]).is_err());
        // Bei FSK zählen die Töne nicht.
        let fsk = ModemSettings {
            afsk_mid_hz: 0,
            ..fsk9600()
        };
        assert!(validate_ports(&[sc, modem_port(2, 1, fsk)]).is_ok());
    }

    #[test]
    fn validate_rejects_bad_baud() {
        let sc = soundcard(1, "In", "Out", "COM5");
        let baud = |b| ModemSettings {
            baud: b,
            ..fsk9600()
        };
        let afsk = |b| ModemSettings {
            baud: b,
            ..ModemSettings::default()
        };
        assert!(validate_ports(&[sc.clone(), modem_port(2, 1, baud(50))]).is_ok());
        // FSK höchstens 9600 Bd (mindestens 4 Abtastwerte je Bit bei 48 kHz).
        assert!(validate_ports(&[sc.clone(), modem_port(2, 1, baud(9600))]).is_ok());
        let e = validate_ports(&[sc.clone(), modem_port(2, 1, baud(9601))]).unwrap_err();
        assert!(e.contains("FSK") && e.contains("9600"), "{e}");
        let e = validate_ports(&[sc.clone(), modem_port(2, 1, baud(19_200))]).unwrap_err();
        assert!(e.contains("FSK"), "{e}");
        // AFSK bis 19200 Bd.
        assert!(validate_ports(&[sc.clone(), modem_port(2, 1, afsk(19_200))]).is_ok());
        let e = validate_ports(&[sc.clone(), modem_port(2, 1, baud(49))]).unwrap_err();
        assert!(e.contains("Baud"), "{e}");
        let e = validate_ports(&[sc.clone(), modem_port(2, 1, afsk(19_201))]).unwrap_err();
        assert!(e.contains("Baud"), "{e}");
        let mut p = sc.clone();
        set_modem(&mut p, baud(0));
        assert!(validate_ports(&[p]).is_err());
        // Funk-Datenrate gilt bei Soundkarten-Ports nicht (kommt aus dem Modem).
        let mut p = sc;
        set_modem(&mut p, baud(4800));
        p.link.radio_baud = 4800;
        assert!(validate_ports(&[p]).is_ok());
    }

    #[test]
    fn validate_checks_modem_port_level_and_times() {
        let sc = soundcard(1, "In", "Out", "COM5");
        let mut p = modem_port(2, 1, fsk9600());
        if let PortKind::SoundcardModem { tx_level, .. } = &mut p.kind {
            *tx_level = 101;
        }
        let e = validate_ports(&[sc.clone(), p]).unwrap_err();
        assert!(e.contains("Sendepegel"), "{e}");
        let mut p = modem_port(2, 1, fsk9600());
        if let PortKind::SoundcardModem { txdelay_ms, .. } = &mut p.kind {
            *txdelay_ms = 3000;
        }
        let e = validate_ports(&[sc, p]).unwrap_err();
        assert!(e.contains("TXDELAY"), "{e}");
    }

    #[test]
    fn sanitize_sets_radio_baud_from_modem() {
        let mut s = sample();
        let mut sc = soundcard(11, "In", "Out", "COM5");
        set_modem(
            &mut sc,
            ModemSettings {
                baud: 300,
                ..ModemSettings::default()
            },
        );
        s.ports.push(sc);
        let mut m = modem_port(
            2,
            1,
            ModemSettings {
                baud: 4800,
                ..fsk9600()
            },
        );
        m.link.radio_baud = 1200;
        s.ports.push(m);
        let mut ser = kiss_serial(13, "COM6");
        ser.link.radio_baud = 4800;
        s.ports.push(ser);
        let notes = s.sanitize();
        assert_eq!(s.ports[1].link.radio_baud, 300);
        assert_eq!(s.ports[2].link.radio_baud, 4800);
        // Übrige Port-Arten wie bisher nur 1200 oder 9600.
        assert_eq!(s.ports[3].link.radio_baud, 1200);
        // Abgeleiteter Wert: kein Hinweis dafür.
        assert_eq!(notes.len(), 1, "{notes:?}");
    }

    #[test]
    fn duplicate_ports_rejected() {
        let hub = sample().ports[0].clone();
        assert!(validate_ports(&[
            hub.clone(),
            kiss_tcp(2, "127.0.0.1", 8001, 0),
            kiss_serial(3, "COM5")
        ])
        .is_ok());
        // gleiches Gerät
        let e = validate_ports(&[kiss_serial(1, "COM5"), kiss_serial(2, "COM5")]).unwrap_err();
        assert!(e.contains("gleiches Gerät COM5"), "{e}");
        if cfg!(windows) {
            assert!(validate_ports(&[kiss_serial(1, "COM5"), kiss_serial(2, "com5")]).is_err());
        }
        // gleiche Host+Port+Kanal; anderer Kanal ist erlaubt
        let e = validate_ports(&[
            kiss_tcp(1, "127.0.0.1", 8001, 0),
            kiss_tcp(2, "127.0.0.1", 8001, 0),
        ])
        .unwrap_err();
        assert!(e.contains("Kanal 0"), "{e}");
        assert!(validate_ports(&[
            kiss_tcp(1, "127.0.0.1", 8001, 0),
            kiss_tcp(2, "127.0.0.1", 8001, 1)
        ])
        .is_ok());
        // gleicher lokaler UDP-Port wie bisher
        let mut hub2 = hub.clone();
        hub2.id = PortId(9);
        if let PortKind::Axudp { remote_host, .. } = &mut hub2.kind {
            *remote_host = "44.1.2.3".into();
        }
        let e = validate_ports(&[hub.clone(), hub2]).unwrap_err();
        assert!(e.contains("UDP-Port 10094"), "{e}");
        // gleiche Kennung
        assert!(validate_ports(&[kiss_tcp(1, "a", 1, 0), kiss_serial(1, "COM7")]).is_err());
    }

    #[test]
    fn invalid_channel_and_radio_baud_rejected_and_sanitized() {
        let e = validate_ports(&[kiss_tcp(1, "127.0.0.1", 8001, 16)]).unwrap_err();
        assert!(e.contains("Kanal 16"), "{e}");
        let mut p = kiss_serial(1, "COM5");
        p.link.radio_baud = 4800;
        let e = validate_ports(&[p.clone()]).unwrap_err();
        assert!(e.contains("4800"), "{e}");
        p.link.radio_baud = 9600;
        assert!(validate_ports(&[p]).is_ok());

        let mut s = sample();
        s.ports.push(kiss_tcp(2, "127.0.0.1", 8001, 20));
        let mut ser = kiss_serial(3, "COM5");
        ser.link.radio_baud = 2400;
        s.ports.push(ser);
        let notes = s.sanitize();
        assert_eq!(notes.len(), 2, "{notes:?}");
        assert!(matches!(
            s.ports[1].kind,
            PortKind::KissTcp { channel: 0, .. }
        ));
        assert_eq!(s.ports[2].link.radio_baud, 1200);
    }

    #[test]
    fn data_band_checked_sanitized_and_passed_on() {
        let mut p = kiss_serial(1, "COM5");
        if let PortKind::KissSerial {
            init, data_band, ..
        } = &mut p.kind
        {
            *init = KissInit::KenwoodTn;
            *data_band = 1;
        }
        assert!(validate_ports(&[p.clone()]).is_ok());
        let Some(PortConfig::KissSerial(c)) = p.port_config() else {
            panic!("seriell erwartet");
        };
        assert_eq!((c.init, c.data_band), (KissInit::KenwoodTn, 1));
        let json = serde_json::to_string(&p).unwrap();
        assert!(json.contains(r#""init":"kenwood_tn""#), "{json}");
        assert!(json.contains(r#""data_band":1"#), "{json}");

        if let PortKind::KissSerial { data_band, .. } = &mut p.kind {
            *data_band = 2;
        }
        let e = validate_ports(&[p.clone()]).unwrap_err();
        assert!(e.contains("Datenband 2"), "{e}");
        let mut s = sample();
        s.ports.push(p);
        let notes = s.sanitize();
        assert!(notes.iter().any(|n| n.contains("Datenband 2")), "{notes:?}");
        let last = s.ports.last().unwrap();
        assert!(matches!(
            last.kind,
            PortKind::KissSerial { data_band: 0, .. }
        ));
    }

    #[test]
    fn unknown_port_kind_drops_only_that_port() {
        let v: serde_json::Value = serde_json::from_str(
            r#"{
                "station": {"call": "OE2WAO", "ssid": 3},
                "ui": {"theme": "light"},
                "ports": [
                    {"id": 1, "name": "Hub", "kind": {"type": "axudp", "remote_host": "44.143.40.90", "remote_port": 10094, "local_port": 10094}},
                    {"id": 2, "name": "AGW", "kind": {"type": "agwpe"}}
                ]
            }"#,
        )
        .unwrap();
        let (s, notes) = Settings::from_json_value(v).unwrap();
        assert_eq!(s.ports.len(), 1);
        assert_eq!(
            (s.ports[0].id, s.ports[0].name.as_str()),
            (PortId(1), "Hub")
        );
        assert!(s.ports[0].is_axudp());
        // Übernahme nur mit dem lesbaren Port.
        assert_eq!(s.calls[0].call, "OE2WAO");
        assert_eq!(s.calls[0].profiles[0].ssids[0], 3);
        assert!(s.calls[0].profiles.iter().all(|p| p.ports == vec![1]));
        assert_eq!(s.ui.theme, "light");
        assert_eq!(notes.len(), 2, "{notes:?}");
        assert!(
            notes[0].contains("AGW")
                && notes[0].contains("agwpe")
                && notes[0].contains("verworfen"),
            "{}",
            notes[0]
        );
    }

    #[test]
    fn unknown_port_kind_in_file_keeps_rest_with_note() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join(FILE_NAME),
            r#"[station]
call = "OE2WAO"

[monitor]
hex = true

[[ports]]
id = 1
name = "Hub"

[ports.kind]
type = "axudp"
remote_host = "44.143.40.90"
remote_port = 10094
local_port = 10094

[[ports]]
id = 2
name = "AGW"

[ports.kind]
type = "agwpe"
"#,
        )
        .unwrap();
        let l = Settings::load(dir.path());
        assert_eq!(l.default_call(), Some("OE2WAO"));
        assert!(l.monitor.hex);
        assert_eq!(l.ports.len(), 1);
        assert_eq!(l.ports[0].name, "Hub");
        let note = l.load_note.as_deref().unwrap();
        assert!(
            note.contains("agwpe") && !note.contains("Voreinstellungen"),
            "{note}"
        );
        // Kaputtes TOML bleibt ein Fehler der ganzen Datei.
        assert!(Settings::from_toml("ports = [[[").is_err());
    }

    #[test]
    fn empty_host_or_device_rejected() {
        let e = validate_ports(&[kiss_tcp(1, "  ", 8001, 0)]).unwrap_err();
        assert!(e.contains("kein Host"), "{e}");
        let e = validate_ports(&[kiss_serial(1, "")]).unwrap_err();
        assert!(e.contains("keine serielle Schnittstelle"), "{e}");
    }

    #[test]
    fn duplicate_detection_normalises_host_and_device() {
        for (a, b) in [
            ("localhost", "127.0.0.1"),
            ("127.0.0.1", "::1"),
            ("[::1]", "LOCALHOST"),
            ("Dw.Local", "dw.local "),
        ] {
            assert!(
                validate_ports(&[kiss_tcp(1, a, 8001, 0), kiss_tcp(2, b, 8001, 0)]).is_err(),
                "{a} / {b}"
            );
        }
        assert!(validate_ports(&[
            kiss_tcp(1, "localhost", 8001, 0),
            kiss_tcp(2, "192.168.1.5", 8001, 0)
        ])
        .is_ok());
        assert!(same_device_on(r"\\.\COM10", "COM10", false));
        assert!(same_device_on(r"\\.\COM10", "com10", true));
        assert!(!same_device_on("COM10", "com10", false));
        assert!(!same_device_on("/dev/ttyACM0", "/dev/ttyACM1", true));
        assert!(validate_ports(&[kiss_serial(1, r"\\.\COM5"), kiss_serial(2, "COM5")]).is_err());
    }

    #[test]
    fn winlink_telnet_defaults_on_and_old_files_load() {
        let s: Settings =
            toml::from_str("[[calls]]\ncall = \"OE2WAO\"\n[calls.winlink]\nenabled = true\n")
                .unwrap();
        assert!(s.calls[0].winlink.telnet_enabled);
        assert!(WinlinkSettings::default().telnet_enabled);
        let mut s = s;
        s.calls[0].winlink.telnet_enabled = false;
        let back: Settings = toml::from_str(&toml::to_string(&s).unwrap()).unwrap();
        assert!(!back.calls[0].winlink.telnet_enabled);
    }

    #[test]
    fn winlink_ready_needs_telnet() {
        let mut w = WinlinkSettings {
            enabled: true,
            host: "cms.winlink.org".into(),
            port: 8772,
            telnet_enabled: false,
            ..WinlinkSettings::default()
        };
        assert!(!w.ready());
        w.telnet_enabled = true;
        assert!(w.ready());
    }

    #[test]
    fn winlink_effective_follows_emergency() {
        let mut s = Settings::default();
        let mut w = WinlinkSettings {
            enabled: true,
            telnet_enabled: false,
            host: "h.example".into(),
            ..WinlinkSettings::default()
        };
        w.packet.gateway = "OE2XZR-11".into();
        let e = s.winlink_effective(&w);
        assert!(!e.enabled);
        assert_eq!(
            (e.telnet_enabled, &e.packet, &e.host),
            (w.telnet_enabled, &w.packet, &w.host)
        );
        s.advanced.emergency.enabled = true;
        s.advanced.emergency.legal_ack_at = Some(1);
        assert!(s.winlink_effective(&w).enabled);
        w.enabled = false;
        assert!(!s.winlink_effective(&w).enabled);
    }

    #[test]
    fn winlink_test_mode_forces_telnet_to_cms_z() {
        let mut s = Settings::default();
        s.advanced.emergency.enabled = true;
        s.advanced.emergency.legal_ack_at = Some(1);
        let mut w = WinlinkSettings {
            enabled: true,
            host: "cms.winlink.org".into(),
            port: 8772,
            prefer: WinlinkRoute::Packet,
            ..WinlinkSettings::default()
        };
        w.packet.enabled = true;
        w.packet.gateway = "OE2XZR-11".into();
        let e = s.winlink_effective_in(&w, false);
        assert!(e.enabled && e.telnet_enabled);
        assert_eq!((e.host.as_str(), e.port), ("cms-z.winlink.org", 8772));
        assert!(!e.packet.enabled);
        assert_eq!(e.prefer, WinlinkRoute::Telnet);
        // Ein gespeicherter anderer Port und ausgeschaltetes Telnet.
        w.port = 1234;
        w.telnet_enabled = false;
        let e = s.winlink_effective_in(&w, false);
        assert_eq!((e.port, e.telnet_enabled), (8772, false));
        // Mit Freigabe bleiben Host, Port, Packet und Weg.
        let full = s.winlink_effective_in(&w, true);
        assert_eq!(full, w);
        s.advanced.emergency.enabled = false;
        assert!(!s.winlink_effective_in(&w, false).enabled);
    }

    #[test]
    fn winlink_effective_needs_legal_ack() {
        let mut s = Settings::default();
        s.advanced.emergency.enabled = true;
        s.advanced.emergency.legal_ack_at = None;
        let w = WinlinkSettings {
            enabled: true,
            ..WinlinkSettings::default()
        };
        assert!(!s.winlink_effective(&w).enabled);
    }

    #[test]
    fn winlink_modem_roundtrip() {
        let toml_text = "[[calls]]\ncall = \"OE0ABC\"\n[calls.winlink]\nenabled = true\nprefer = \"modem\"\n\
            [calls.winlink.modem]\nenabled = true\nport = 3\ngateway = \"OE0RMS\"\ninterval_min = 30\n";
        let s: Settings = toml::from_str(toml_text).unwrap();
        let w = &s.calls[0].winlink;
        assert_eq!(w.prefer, WinlinkRoute::Modem);
        let want = WinlinkModem {
            enabled: true,
            port: 3,
            gateway: "OE0RMS".into(),
            interval_min: 30,
        };
        assert_eq!(w.modem, want);
        let text = toml::to_string_pretty(&s).unwrap();
        assert!(text.contains("prefer = \"modem\""), "{text}");
        assert!(text.contains("[calls.winlink.modem]"), "{text}");
        let back: Settings = toml::from_str(&text).unwrap();
        assert_eq!(back.calls[0].winlink, s.calls[0].winlink);
    }

    #[test]
    fn winlink_modem_defaults_when_missing() {
        let s: Settings =
            toml::from_str("[[calls]]\ncall = \"OE0ABC\"\n[calls.winlink]\nenabled = true\n")
                .unwrap();
        let w = &s.calls[0].winlink;
        assert_eq!(w.modem, WinlinkModem::default());
        assert_eq!(w.prefer, WinlinkRoute::Telnet);
        let d = WinlinkModem::default();
        assert!(!d.enabled && d.gateway.is_empty());
        assert_eq!((d.port, d.interval_min), (0, 0));
        assert!(!d.ready());
    }

    #[test]
    fn modem_gateway_without_ssid_ok() {
        let mut m = WinlinkModem {
            enabled: true,
            port: 3,
            gateway: "OE0RMS".into(),
            interval_min: 0,
        };
        assert!(m.ready());
        m.gateway = "oe0rms-10".into();
        assert!(m.ready());
        for bad in ["", "OE0RMS-99", "OE 0RMS"] {
            m.gateway = bad.into();
            assert!(!m.ready(), "{bad:?}");
        }
        m.gateway = "OE0RMS".into();
        m.port = 0;
        assert!(!m.ready());
        m.port = 3;
        m.enabled = false;
        assert!(!m.ready());
    }

    #[test]
    fn winlink_modem_sanitize() {
        let mut s: Settings = toml::from_str("[[calls]]\ncall = \"OE0ABC\"\n").unwrap();
        s.ports.push(sample().ports[0].clone());
        s.calls[0].winlink.modem.gateway = "oe0rms ".into();
        assert!(s.sanitize().is_empty());
        assert_eq!(s.calls[0].winlink.modem.gateway, "OE0RMS");
        // Port 0 bleibt „kein Port gewählt“.
        assert_eq!(s.calls[0].winlink.modem.port, 0);
        s.calls[0].winlink.modem.gateway = "OE 0RMS".into();
        let notes = s.sanitize();
        assert_eq!(s.calls[0].winlink.modem.gateway, "");
        assert!(notes.iter().any(|n| n.contains("Winlink")), "{notes:?}");
        s.calls[0].winlink.modem.interval_min = 5;
        let notes = s.sanitize();
        assert_eq!(
            s.calls[0].winlink.modem.interval_min,
            MAIL_RADIO_INTERVAL_MIN
        );
        assert!(notes.iter().any(|n| n.contains("Funkmodem")), "{notes:?}");
        s.calls[0].winlink.modem.interval_min = 0;
        assert!(s.sanitize().is_empty());
        assert_eq!(s.calls[0].winlink.modem.interval_min, 0);
    }

    #[test]
    fn winlink_test_mode_turns_modem_off() {
        let mut s = Settings::default();
        s.advanced.emergency.enabled = true;
        s.advanced.emergency.legal_ack_at = Some(1);
        let mut w = WinlinkSettings {
            enabled: true,
            prefer: WinlinkRoute::Modem,
            ..WinlinkSettings::default()
        };
        w.modem.enabled = true;
        w.modem.port = 3;
        w.modem.gateway = "OE0RMS".into();
        let e = s.winlink_effective_in(&w, false);
        assert!(!e.modem.enabled);
        assert_eq!(e.prefer, WinlinkRoute::Telnet);
        let full = s.winlink_effective_in(&w, true);
        assert!(full.modem.enabled);
        assert_eq!(full.prefer, WinlinkRoute::Modem);
    }
}
