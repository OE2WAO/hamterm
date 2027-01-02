// Typisierte Brücke zur Rust-Engine (Tauri-Befehle und Ereignis "engine").
//
// Hinweise für die Oberfläche (aus dem Review der Engine):
// - Tabs/Sitzungen ausschließlich aus Ereignissen aufbauen (SessionOpened,
//   SessionState), nicht aus dem Ergebnis von `connect`.
// - `SessionOpened` kann vor dem Auflösen des `connect`-Versprechens
//   eintreffen.
// - `Delivered` für eine Sendekennung kann vor dem Auflösen des
//   `send`-Versprechens eintreffen; Kennungen daher auch nachträglich
//   zuordnen können.
// - Befehle können bis zu ca. 10 s dauern (ApplySettings je Port bis 1 s).
// - Fehler kommen als abgelehntes Versprechen mit Text (string).

import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import type { TrackSample } from "./trackGraph";

export type { UnlistenFn };

export type SessionId = number;
export type PortId = number;

export type LinkState =
  | "Disconnected"
  | "Connecting"
  | "Connected"
  | "TimerRecovery"
  | "Disconnecting";
export type DisconnectReason = "Local" | "Remote" | "Timeout" | "Refused";
/**
 * `Busy`: lokaler UDP-Port belegt oder gesperrt (Portnummer).
 * `Reconnecting`: KISS-Port getrennt, baut sich selbst neu auf (Grund als fertiger Text).
 * `Off`: Port in den Einstellungen ausgeschaltet.
 */
export type PortStatus = "Up" | "Off" | { Busy: number } | { Error: string } | { Reconnecting: string };

export interface LinkStats {
  tx_frames: number;
  rx_frames: number;
  retries: number;
  rtt_ms: number | null;
  tx_bytes: number;
  rx_bytes: number;
  // Momentaufnahme des Links (Zeitgeber, Fenster); ältere Ereignisse ohne.
  t1_ms?: number;
  t1_running?: boolean;
  t2_ms?: number;
  t2_running?: boolean;
  t3_ms?: number;
  tries?: number;
  n2?: number;
  unacked?: number;
  queued?: number;
  maxframe?: number;
  // Wirksames Fenster (nach Verlust verkleinert, höchstens maxframe).
  window?: number;
  paclen?: number;
  peer_busy?: boolean;
  // Laufzeit-Modell für T1; null vor der ersten Messung.
  rtt_base_ms?: number | null;
  rtt_per_byte_us?: number | null;
  rtt_dev_ms?: number | null;
}

export interface FrameSummary {
  src: string;
  dst: string;
  via: [string, boolean][];
  kind: string;
  category: "Info" | "Ui" | "Status";
  ns: number | null;
  nr: number | null;
  pf: string | null;
  pid: number | null;
  len: number;
}

export interface MonitorEntry {
  /** ms seit 1970 (UTC) */
  time_ms: number;
  port: PortId;
  dir: "Tx" | "Rx" | "Debug";
  summary: FrameSummary | null;
  text: string;
  raw: number[];
  /** Gepackter hamterm-Chat: entpackter Klartext (unter den Bytes in `text`). */
  plain?: string | null;
  /** Gepackter Chat, Verlauf fehlt bis zum nächsten Neuvorladen. */
  plain_missing?: boolean;
  /** Empfangener Frame: Spurpunkt der Position, die die Karte aus ihm übernahm. */
  aprs?: { key: string; ms: number };
}

/** Rohframe eines Spurpunkts. */
export interface AprsTrackFrame {
  ms: number;
  raw: string;
}

/** Ergebnis einer Stationsdaten-Anfrage; `changed` enthält JSON-Schlüssel (name, qth, locator, email, website, note). */
export type PeerInfoOutcome =
  | { kind: "Merged"; entry: string; created: boolean; changed: string[] }
  | { kind: "NoAnswer" }
  | { kind: "Unreadable" }
  | { kind: "Empty" }
  | { kind: "Failed"; message: string };

/** Grund, warum ein Knoten den nächsten Schritt des Pfads nicht erreichte. */
export type StepFailure =
  | { kind: "Node"; line: string }
  | { kind: "Timeout"; secs: number }
  | { kind: "Disconnected" }
  | { kind: "SendFailed"; message: string }
  | { kind: "Reset" };

/** Stand einer Verbindung über einen Pfad (Knoten); `step` 1 = AX.25-Aufbau zum ersten Knoten. */
export interface PathInfo {
  /** Ziel am Ende des Pfads. */
  target: string;
  /** Pfad in einheitlicher Schreibweise (ohne Ziel). */
  path: string;
  step: number;
  total: number;
  state:
    | { kind: "Connecting" }
    | { kind: "Stepping"; command: string; send: number }
    | { kind: "Done" }
    | { kind: "Failed"; error: { at: string; next: string; why: StepFailure } }
    | { kind: "Aborted" };
}

export type EngineEvent =
  | {
      type: "SessionOpened";
      id: SessionId;
      local: string;
      remote: string;
      port: PortId;
      via: string[];
      incoming: boolean;
      ssid_auto: boolean;
      /** Name des Ports aus den Einstellungen, sonst leer. */
      port_name: string;
    }
  | { type: "RemoteCommand"; id: SessionId; call: string; command: string }
  | { type: "RemoteRing"; id: SessionId; call: string }
  | {
      type: "SessionState";
      id: SessionId;
      state: LinkState;
      reason: DisconnectReason | null;
    }
  | {
      type: "SessionData";
      id: SessionId;
      text: string;
      unverified?: boolean;
      /** Verschlüsselt empfangen mit diesem Schlüssel (je Block). */
      encryption?: EncryptionInfo;
      /** Klartext empfangen, während die Verschlüsselung gilt (Warnung). */
      unencrypted?: boolean;
    }
  /** Stationen hinter der Gegenstelle (Weiterverbindung über Knoten); leer = zurück. */
  | { type: "SessionHops"; id: SessionId; hops: string[] }
  | { type: "Path"; id: SessionId; info: PathInfo }
  | { type: "Delivered"; id: SessionId; send: number }
  /** Begrüßung auf eingehender Verbindung gesendet; `send` wie bei `Delivered`. */
  | { type: "Greeting"; id: SessionId; text: string; send: number; reply?: boolean }
  /** Eingehender Anruf abgewiesen (nur Protokoll, kein Tab). */
  | {
      type: "IncomingRejected";
      local: string;
      remote: string;
      port: PortId;
      port_name: string;
      via: string[];
    }
  | { type: "SessionReset"; id: SessionId }
  /** hamterm-Gegenstelle erkannt (`version`) oder die Erweiterungen sind beendet (`null`). */
  | { type: "PeerDetected"; id: SessionId; call: string; version: string | null }
  /** Stand des hamterm-Modus der Verbindung (aus, angeboten, aktiv) samt Zählern. */
  | { type: "Hamterm"; id: SessionId; info: HamtermInfo }
  /** Systemzeile des hamterm-Modus (Version 3); die Oberfläche formuliert sie. */
  | { type: "HamtermNote"; id: SessionId; note: HamtermNote }
  | { type: "PeerInfoResult"; id: SessionId; call: string; outcome: PeerInfoOutcome }
  /** Die hamterm-Gegenstelle hat die eigenen Stationsangaben abgeholt. */
  | { type: "PeerInfoServed"; id: SessionId; call: string }
  /** Anmeldeabfrage der Zielstation automatisch beantwortet (`sysop`: mit dem SysOp-Passwort). */
  | { type: "LoginAnswered"; id: SessionId; call: string; sysop: boolean }
  /** Anmeldeabfrage erkannt, aber nichts gesendet; `reason` enthält nie das Passwort. */
  | { type: "LoginFailed"; id: SessionId; call: string; sysop: boolean; reason: string }
  | { type: "SessionStats"; id: SessionId; stats: LinkStats }
  /** Verlauf einer Dateiübertragung (Anfang, Fortschritt höchstens 2× je Sekunde, Ende). */
  | { type: "Transfer"; id: SessionId; transfer: TransferInfo }
  /** 7plus-Teil im Terminal erkannt und abgelegt bzw. Satz zusammengesetzt; Fehler mit `message`. */
  | { type: "SevenPlus"; id: SessionId; info: SevenPlusInfo }
  /** //COMP ein- oder ausgeschaltet (`by_peer`: von der Gegenstelle). */
  | { type: "Compression"; id: SessionId; on: boolean; by_peer: boolean }
  | ({ type: "Monitor" } & MonitorEntry)
  | { type: "Trace"; id: number; items: TraceItem[] }
  | { type: "Beacon"; status: BeaconStatus | null; error: string | null }
  | { type: "Port"; id: PortId; status: PortStatus }
  /** Was das Gerät beim Einschalten des Ports gemeldet hat (TH-D74/D75). */
  | { type: "PortDevice"; id: PortId; device: DeviceReport }
  /** Soundkarten-Port: Eingangspegel (dBFS, −100 = Stille) und Kanal belegt (DCD), etwa alle 200 ms. */
  | { type: "PortAudio"; id: PortId; level_dbfs: number; dcd: boolean }
  /** Soundkarten-Port sendet (PTT an) oder nicht. */
  | { type: "PortTransmit"; id: PortId; on: boolean }
  /** Soundkarten-Port: gemessene TXDelay (ms) der direkt gehörten Station `call` (erster Rahmen eines Durchgangs). */
  | { type: "PeerTxDelay"; port: PortId; call: string; ms: number }
  /** Soundkarten-Port: Signalqualität (0–100) und Pegel (dBFS) des letzten Rahmens der direkt gehörten Station. */
  | { type: "PeerSignal"; port: PortId; call: string; quality: number; level_dbfs: number }
  /** Soundkarten-Port: weitere Rahmen mit falscher Prüfsumme (Absender unbekannt). */
  | { type: "PortBadFrames"; id: PortId; count: number }
  /** Soundkarten-Port: weitere mit FX.25 gesendete Rahmen gehört, davon `rescued` nur dank der Fehlerkorrektur lesbar. */
  | { type: "PortFx25"; id: PortId; frames: number; rescued: number }
  /** Port mit externem Modem: Gegenstelle, Bandbreite, Kanal, Sendepuffer. */
  | { type: "PortExtModem"; id: PortId; state: ExtModemPortState }
  /** APRS-Stationen neu oder geändert; `removed`: Schlüssel entfernter Stationen. */
  | { type: "AprsStations"; stations: AprsStation[]; removed: string[] }
  /** Zustand der automatischen APRS-Bake. */
  | { type: "AprsBeacon"; status: AprsBeaconStatus }
  /** Zustand der NET-Verbindung (APRS-IS). */
  | { type: "AprsNet"; status: AprsNetStatus }
  /** APRS-Nachricht neu oder geändert. */
  | { type: "AprsMessage"; msg: AprsMsgRow }
  /** Notfallkennzeichen über APRS (`alert.first`: neu, sonst weitere Aussendung). */
  | { type: "AprsEmergency"; alert: AprsEmergency }
  /** Die Station sendet kein Notfallkennzeichen mehr. */
  | { type: "AprsEmergencyEnded"; key: string }
  /** Eigene Bulletins (bei jeder Änderung alle). */
  | { type: "AprsBulletins"; list: OwnBulletin[] }
  /** Eigenes Bulletin zum ersten Mal gesendet; steht im Logbuch. */
  | { type: "AprsBulletinSent" }
  | { type: "AprsObjects"; list: OwnObject[] }
  /** Eigenes Objekt gesetzt, geändert oder gelöscht; steht im Logbuch. */
  | { type: "AprsObjectSent" }
  /** APRS-Gespräch gelöscht. */
  | { type: "AprsPeerDeleted"; own_call: string; peer: string }
  | { type: "Error"; message: string }
  /** Programmende (vor dem Trennen aller Verbindungen). */
  | { type: "ShuttingDown" };

/** Notfallmeldung einer APRS-Station bzw. eines Objekts. */
export interface AprsEmergency {
  /** Schlüssel in der Stationsliste (Objekte mit `obj:`). */
  key: string;
  name: string;
  /** Absender des Pakets. */
  from: string;
  kind: "Emergency" | "Test";
  sign: "MicE" | "Symbol" | "Keyword" | "Message";
  text: string;
  pos: AprsPosition | null;
  symbol: AprsSymbol | null;
  port: number;
  port_name: string;
  /** Letzter Digipeater (nur Funk). */
  via: string | null;
  local: string;
  time_ms: number;
  first: boolean;
}

export type HamtermState = "off" | "offered" | "active";

/** Zähler im hamterm-Modus: `payload_*` Nutzdaten, `wire_*` Bytes samt Verwaltungsdaten. */
export interface HamtermStats {
  blocks_tx: number;
  blocks_rx: number;
  payload_tx: number;
  payload_rx: number;
  wire_tx: number;
  wire_rx: number;
  /** Chat: Klartext-Byte bzw. Nutzdaten-Byte der Chat-Blöcke je Richtung. */
  chat_raw_tx: number;
  chat_sent_tx: number;
  chat_raw_rx: number;
  chat_sent_rx: number;
}

/** Vertrauensstufe der Gegenstelle (Version 3). */
export type TrustLevel = "unconfirmed" | "confirmed" | "disputed";

/** Verwendeter Schlüssel: Stationsschlüssel oder Gruppe (Name, Kennung hex). */
export interface EncryptionInfo {
  method: "station" | "group";
  group?: string;
  group_id?: string;
}

/** Sicherheitsstand einer authentisierten Gegenstelle (erst nach abgeschlossenem Handshake). */
export interface SecurityInfo {
  peer_call: string;
  peer_fingerprint: string;
  /** Voller öffentlicher Schlüssel (hex): die Aktionen beziehen sich genau darauf. */
  peer_pubkey: string;
  trust: TrustLevel;
  /** Prüfcode des Paars, 8 Gruppen zu 4 Ziffern. */
  check_code: string;
  tag_failures: number;
  /** Eigener Sendezustand: verschlüsselt mit diesem Schlüssel, sonst `null` (Klartext). */
  encryption: EncryptionInfo | null;
  /** Eigene Anfrage zur Verschlüsselung offen. */
  enc_pending?: EncryptionInfo | null;
  /** Anfrage der Gegenstelle wartet auf die eigene Entscheidung. */
  enc_request?: EncryptionInfo | null;
  keychange: boolean;
  new_key: boolean;
  other_keys: boolean;
  /** Gemeldetes und verbundenes Grundrufzeichen verschieden: nichts gespeichert, keine Entscheidung möglich. */
  call_mismatch?: boolean;
}

export type HamtermNote =
  | { kind: "BlocksMissing"; count: number }
  | { kind: "EndedUnverified" }
  | { kind: "UnreadableBlock" }
  | { kind: "SecUnreadable" }
  | { kind: "CallMismatch"; declared: string; seen: string }
  | { kind: "SeenAs"; seen: string }
  | { kind: "NoSignature" }
  | { kind: "EncOn"; by: string; encryption: EncryptionInfo }
  | { kind: "EncOff"; by: string }
  | { kind: "EncEnded" }
  | { kind: "EncRefused"; reason: number }
  | { kind: "SecDiscarded" }
  | { kind: "UnencryptedFile" }
  | { kind: "FileTxPaused" };

export interface HamtermInfo {
  state: HamtermState;
  /** Handshake läuft: keine Echtheitsanzeige. */
  authenticating?: boolean;
  /** Authentisierte Gegenstelle (Version 3), sonst nichts. */
  security?: SecurityInfo | null;
  /** Bekannte Gegenstelle meldet sich ohne Signatur (Herabstufung). */
  no_signature?: boolean;
  /** Verschlüsselung endete ohne eigenes Zutun: Eingabe gesperrt bis „Klartext senden“. */
  plaintext_locked?: boolean;
  /** Vereinbarte Protokollversion (0 = aus). */
  protocol: number;
  peer_version: string | null;
  peer_caps: string;
  reason: string | null;
  stats: HamtermStats;
  /** Wörterbuch-Version der Chat-Kompression (ab Protokoll v2), sonst null. */
  dict: number | null;
}

export type TransferDirection = "rx" | "tx";
/** Übertragungsverfahren ("7plus" nur als Etikett, 7plus meldet ein eigenes Ereignis). */
export type TransferProtocol = "autobin" | "didadit" | "yapp" | "7plus" | "hamterm";
export type TransferState = "waiting" | "running" | "done" | "failed" | "aborted";
/** Kompression beim Senden: keine, Datei als ZIP, //COMP je Paket. */
export type TxCompression = "none" | "zip" | "huffman";

export interface TransferInfo {
  protocol: TransferProtocol;
  direction: TransferDirection;
  /** Empfang: gespeicherter Name; Senden: Name in der Kopfzeile ("x.zip" bei ZIP). */
  name: string;
  /** Empfang: Zielpfad (leer, wenn nicht anlegbar); Senden: gewählte Datei. */
  path: string;
  size: number;
  /** Empfang: empfangen; Senden: bestätigt. */
  done: number;
  state: TransferState;
  /** Empfang: Prüfsumme richtig/falsch, `null` ohne Prüfsumme bzw. beim Senden. */
  crc_ok: boolean | null;
  message: string | null;
  /** Teildatei bleibt liegen und kann fortgesetzt werden (DIDADIT, YAPP). */
  resumable: boolean;
  /** Empfang ohne Erfolg (hamterm, JPEG): Pfad des abgelegten unvollständigen Bildes. */
  incomplete?: string;
}

/** Stand eines 7plus-Satzes nach einem empfangenen Teil (Ereignis `SevenPlus`). */
export interface SevenPlusInfo {
  /** 8.3-Name aus dem Kopf (GROSS), leer wenn der Kopf unlesbar ist. */
  name: string;
  part: number;
  parts: number;
  /** Abgelegte Teile des Satzes (bei Fehlern 0). */
  have: number;
  /** Datei zusammengesetzt (`path`). */
  complete: boolean;
  path: string | null;
  /** Fehlergrund. */
  message: string | null;
}

/** Abschnitt `[transfer]`. */
export interface TransferSettings {
  /** Leer = Standardordner (`defaultDownloadDir`). */
  download_dir: string;
  autobin_receive: boolean;
}

/** Eigene Station (Einstellungen). */
/** Globale Schalter für alle eigenen Rufzeichen (`[station]`). */
export interface StationSettings {
  auto_ssid: boolean;
  /** Bei eingehenden Verbindungen zuerst die hamterm-Kennzeile senden. */
  send_sid: boolean;
  /** Fernsteuerbefehle (//INFO, //RT, …) beantworten; fehlt = an. */
  remote_commands?: boolean;
  /** Kennung der Standard-Unterkonfiguration; ihr Rufzeichen ist das Standard-Rufzeichen. */
  default_profile: number;
}

/** SSID-Unterkonfiguration eines eigenen Rufzeichens. */
export interface SsidProfile {
  /** Eindeutig über alle Rufzeichen. */
  id: number;
  /** Bezeichnung (optional), z. B. „HAMNET“. */
  label: string;
  /** SSIDs 0–15, mindestens eine. */
  ssids: number[];
  /** Port-Kennungen. */
  ports: number[];
}

/** Eigenes Rufzeichen (ohne SSID) mit Angaben und Unterkonfigurationen. */
export interface CallSettings {
  call: string;
  name: string;
  locator: string;
  qth: string;
  email: string;
  website: string;
  note: string;
  /** Verbindungen dieses Rufzeichens nicht ins Logbuch eintragen; fehlt in älteren Tests (= eintragen). */
  no_log?: boolean;
  profiles: SsidProfile[];
  /** Mail-Einstellungen dieses Rufzeichens; fehlt in älteren Tests. */
  mail?: MailSettings;
  /** Winlink-Konto dieses Rufzeichens (`[calls.winlink]`); fehlt in älteren Tests. */
  winlink?: WinlinkSettings;
}

/** Abschnitt `[calls.winlink]`: Winlink über Telnet zum Winlink-Server (CMS) oder ein Packet-Gateway. Passwort über `winlinkSetPassword`. */
export interface WinlinkSettings {
  /** „Winlink nutzen“. */
  enabled: boolean;
  /** Telnet-Weg nutzen; fehlt in älteren Tests (= an). */
  telnet_enabled?: boolean;
  /** Winlink-Rufzeichen; leer = eigenes Rufzeichen ohne SSID. */
  call: string;
  /** Telnet-Host des CMS (Vorgabe cms.winlink.org). */
  host: string;
  /** Telnet-Port (Vorgabe 8772). */
  port: number;
  /** Abgleich-Intervall in Minuten; 0 = aus (ab Werk), sonst 5..1440. */
  interval_min: number;
  /** Bevorzugter Weg, wenn beide eingerichtet sind (Vorgabe Telnet). */
  prefer: WinlinkRoute;
  /** Weg über ein Packet-Gateway. */
  packet: WinlinkPacket;
  /** Weg über ein Funkmodem (externer Modem-Port). */
  modem: WinlinkModem;
}

export type WinlinkRoute = "telnet" | "packet" | "modem";

/** Abschnitt `[calls.winlink.modem]`: Winlink über ein Funkmodem (ARDOP, VARA). */
export interface WinlinkModem {
  /** „Funkmodem nutzen“. */
  enabled: boolean;
  /** Port-Kennung; 0 = keiner gewählt. */
  port: number;
  /** Gateway-Rufzeichen, SSID nicht nötig. */
  gateway: string;
  /** Abgleich-Intervall in Minuten; 0 = aus, sonst mindestens 10. */
  interval_min: number;
}

/** Abschnitt `[calls.winlink.packet]`: Winlink über ein Packet-Gateway. */
export interface WinlinkPacket {
  /** „Packet nutzen“. */
  enabled: boolean;
  /** Port-Kennung; 0 = erster vorhandener. */
  port: number;
  /** Gateway-Rufzeichen mit SSID. */
  gateway: string;
  /** Weg zum Gateway (Digipeater `V …`, Knoten). */
  via: string;
  /** Abgleich-Intervall in Minuten; 0 = aus, sonst mindestens 10. */
  interval_min: number;
}

export type AcceptMode = "all" | "known" | "none";

export interface IncomingSettings {
  accept: AcceptMode;
  focus_tab: boolean;
}

export interface TextTemplate {
  enabled: boolean;
  text: string;
}

export interface TextSettings {
  ctext_known: TextTemplate;
  ctext_unknown: TextTemplate;
  /** Antworten auf //INFO, //NEWS, Abschied bei //QUIT, Mail-Signatur; fehlen in älteren Daten. */
  info?: TextTemplate;
  news?: TextTemplate;
  bye?: TextTemplate;
  mail_signature?: TextTemplate;
}

export type Charset = "Windows1252" | "Utf8" | "Cp437";

export interface LinkParams {
  paclen: number;
  maxframe: number;
  n2: number;
  t1_init_ms: number;
  t1_min_ms: number;
  t1_max_ms: number;
  t3_ms: number;
  /** Funk-Datenrate (1200 oder 9600): Startwert der T1-Berechnung. */
  radio_baud: number;
}

/** Einschaltfolge eines seriellen KISS-TNC. */
export type KissInit = "none" | "kenwood" | "kenwood_tn" | "the_firmware" | "custom";

/**
 * TNC-Parameter eines KISS-Ports. `use_device`: hamterm sendet nichts, es gelten
 * die Einstellungen am Gerät bzw. in Direwolf. Zeiten in ms (0–2550, 10-ms-Schritte).
 */
/** Angaben des Geräts aus der Einschaltfolge; `null`: keine Antwort. */
export interface DeviceReport {
  model: string | null;
  firmware: string | null;
  radio_baud: number | null;
  /** 0 = Band A, 1 = Band B. */
  band: number | null;
  busy: boolean | null;
  /** TNC eingeschaltet bzw. abgelehnt („N“). */
  tnc_on: boolean | null;
}

export interface TncSettings {
  use_device: boolean;
  txdelay_ms: number;
  persist: number;
  slottime_ms: number;
  txtail_ms: number;
  full_duplex: boolean;
}

/** Anbindungsart eines Ports (getaggt über `type`). `tnc` und `data_band` fehlen in älteren Daten. */
export type PortKind =
  /** `keepalive`: leeres Datagramm nach 25 s Sendepause; fehlt in älteren Daten (= an). */
  | { type: "axudp"; remote_host: string; remote_port: number; local_port: number; keepalive?: boolean }
  | { type: "kiss_tcp"; host: string; port: number; channel: number; tnc?: TncSettings }
  | {
      type: "kiss_serial";
      device: string;
      baud: number;
      channel: number;
      init: KissInit;
      init_lines: string[];
      exit_kiss: boolean;
      /** Datenband für `kenwood_tn`: 0 = A, 1 = B. */
      data_band?: number;
      tnc?: TncSettings;
    }
  | {
      type: "soundcard";
      input_device: string;
      output_device: string;
      channel: AudioChannel;
      /** Bis 0.9.3 nur der Text `"afsk1200"`; das Backend sendet die Objektform. */
      modem: ModemSettings | "afsk1200";
      /** Sendepegel 0–100 %. */
      tx_level: number;
      ptt: PttKind;
      /** Serielle Schnittstelle der PTT (RTS/DTR/CI-V), bei CM108 die Kennung des HID-Geräts. */
      ptt_device: string;
      civ_address: number;
      civ_baud: number;
      /** GPIO-Pin der PTT bei CM108 (1–8); fehlt in alten Einstellungen. */
      ptt_gpio?: number;
      tnc?: TncSettings;
    }
  | {
      /** Weiteres Modem auf dem Kanal des Soundkarten-Ports `base` (Tongerät, PTT, Kanalzugriff von dort). */
      type: "soundcard_modem";
      base: PortId;
      modem: ModemSettings | "afsk1200";
      /** Sendepegel 0–100 %. */
      tx_level: number;
      txdelay_ms: number;
      txtail_ms: number;
    }
  | {
      /** Externes Modem (ARDOP, später VARA): eigenes TNC-Programm, über TCP bedient. */
      type: "external_modem";
      modem: ExtModemType;
      host: string;
      /** Befehlsport; der Datenport ist der nächste. */
      port: number;
      /** Bandbreite in Hz. */
      bandwidth: number;
      /** Verbindungsversuche. */
      attempts: number;
      /** Eingehende Rufe annehmen. */
      listen: boolean;
      ptt: PttKind;
      ptt_device: string;
      civ_address: number;
      civ_baud: number;
      ptt_gpio: number;
      /** Modemprogramm, das hamterm startet; leer: keines. */
      program: string;
      args: string;
    };

export type ExtModemType = "ardop" | "vara_hf" | "vara_fm";

/** Zustand eines Ports mit externem Modem (`Event::PortExtModem`). */
export interface ExtModemPortState {
  /** Verbunden mit (Gegenstelle laut Modem); `null` ohne Verbindung. */
  remote: string | null;
  /** Bandbreite der Verbindung in Hz, falls das Modem sie meldet. */
  bandwidth: number | null;
  /** Kanal belegt. */
  busy: boolean;
  /** Noch nicht gesendete Bytes im Modem. */
  buffer: number;
}

/** Verfahren eines Modems der Soundkarte. */
export type ModemMode = "afsk" | "fsk";

/**
 * Kennwerte eines Modems der Soundkarte. Gespeichert werden alle Felder, auch die des
 * nicht gewählten Verfahrens (Töne bei FSK, Scrambler bei AFSK).
 */
export interface ModemSettings {
  mode: ModemMode;
  baud: number;
  /** Mittenfrequenz (AFSK); Töne = Mitte ∓ Shift/2. */
  afsk_mid_hz: number;
  afsk_shift_hz: number;
  /** G3RUH-Scrambler (FSK). */
  scrambler: boolean;
  /** Fehlerkorrektur beim Senden (FX.25): Prüfbyte je Block, 0 = aus. */
  fx25: number;
}

export type AudioChannel = "mono" | "left" | "right";
export type PttKind = "none" | "rts" | "dtr" | "civ" | "cm108";

export type PortKindType = PortKind["type"];

export interface PortSettings {
  id: PortId;
  name: string;
  /** Ausgeschaltet: nicht geöffnet, beim Verbinden nicht wählbar; fehlt = an. */
  enabled?: boolean;
  kind: PortKind;
  link: LinkParams;
  tx_charset: Charset;
}

/** Gefundene serielle Schnittstelle (Beschreibung z. B. „TH-D75“, falls bekannt). */
export interface SerialPortInfo {
  name: string;
  description: string | null;
}

/** CM108-kompatibles HID-Gerät für die PTT: `id` wird gespeichert, `name` angezeigt. */
export interface HidPttDevice {
  id: string;
  name: string;
}

export interface UiSettings {
  theme: string;
  accent: string;
  colors: Record<string, string>;
  font: string;
  size: number;
  density: string;
  /** "messenger" (Standard) oder "simple"; fehlt in älteren Tests. */
  term_style?: string;
  /** Uhrzeit im Stil „Einfach“; fehlt in älteren Tests (= an). */
  term_times?: boolean;
  lang: string;
  date_format: "auto" | "de" | "iso" | "us" | "eu";
  /** Spaltenbreiten in MAIL (Pixel); fehlen in älteren Tests. */
  mail_folders_width?: number;
  mail_list_width?: number;
  /** Breite der Seitenleiste in APRS (Pixel); fehlt in älteren Tests. */
  aprs_side_width?: number;
  /** Einheiten der Anzeige (`lib/units.ts`); fehlen in älteren Tests. */
  dist_unit?: string;
  temp_unit?: string;
  coord_format?: string;
}

/** Anzeigeformat des Monitors. */
export type MonitorFormat = "hamterm" | "tnc";

/** Schalter des Monitors (alle Felder außer Höhe und Format). */
export type MonitorSwitch = Exclude<keyof MonitorSettings, "dock_height" | "format" | "lines">;

export interface MonitorSettings {
  time: boolean;
  hex: boolean;
  info: boolean;
  ui: boolean;
  status: boolean;
  debug: boolean;
  /** Frame-Details (Folgenummern, Poll/Final, PID, Länge) anzeigen. */
  details: boolean;
  /** Angedockter Monitor im Terminal aufgeklappt. */
  dock_open: boolean;
  /** Name des Ports je Frame anzeigen; fehlt = an. */
  port?: boolean;
  /** Höhe des angedockten Monitors (px); fehlt = 236. */
  dock_height?: number;
  /** Anzeigeformat; fehlt = hamterm. */
  format?: MonitorFormat;
  /** Angezeigte Zeilen (500, 1000, 2000, 5000); fehlt = 500. */
  lines?: number;
}

export interface AprsSettings {
  enabled: boolean;
  profile: number;
  ssid: number;
  lat: number | null;
  lon: number | null;
  /** Tabelle + Code, z. B. "/-". */
  symbol: string;
  comment: string;
  /** Digipeaterpfad, durch Komma getrennt. */
  path: string;
  interval_min: number;
  rx_ports: number[];
  tx_ports: number[];
  keep_hours: number;
  /** NET (APRS-IS) einschalten. */
  net_enabled: boolean;
  /** Server nach Priorität, oberster zuerst. */
  net_servers: NetServer[];
  /** Umkreis in km (1 bis 2000). */
  net_radius_km: number;
  /** Zusätzlicher APRS-IS-Filter, ASCII, höchstens 200 Zeichen. */
  net_filter: string;
  /** Eigene Bake auch über NET senden. */
  net_beacon: boolean;
  /** APRS-Anfragen (?APRSP usw.) selbsttätig beantworten. */
  answer_queries: boolean;
  /** Bei einem Notfallkennzeichen warnen (Karte, Meldung, Ton). */
  emergency_alert: boolean;
  /** Ignorierte Absender (ohne SSID: alle SSIDs). */
  ignored: string[];
}

export type NetServer = { addr: string; enabled: boolean };

export interface MapSource {
  url: string;
  enabled: boolean;
}

export interface MapDef {
  id: string;
  name: string;
  ext: string;
  max_zoom: number;
  attribution: string;
  sources: MapSource[];
}

export interface MapSettings {
  maps: MapDef[];
  active: string;
  /** 0 = unbegrenzt. */
  cache_max_mb: number;
  /** 0 = nie. */
  refresh_days: number;
  /** Spurfilter (Taste f); fehlt in alten Einstellungen (dann an). */
  track_filter?: boolean;
  /** Helligkeit (ANSICHT → HELLIGKEIT); fehlt in alten Einstellungen. */
  look?: MapLook;
}

/** Helligkeit wie in aprsmap; Prozentwerte 0–100, Zeiten in Minuten. */
export interface MapLook {
  full_min: number;
  fade_min: number;
  track_points: number;
  text: number;
  symbol: number;
  object: number;
  track: number;
  /** Helligkeit einer Karte ohne eigenen Wert in `map_bright`. */
  map: number;
  /** Helligkeit je Karte (Kennung → %), wie in aprsmap. */
  map_bright?: Record<string, number>;
  gamma: number;
}

/** Felder der Bake in MONITOR (zuletzt eingetragen). */
export interface BeaconSettings {
  open: boolean;
  port: number;
  profile: number;
  ssid: number;
  dest: string;
  via: string;
  text: string;
  interval_min: number;
}

/** Aussendung einer Bake; `text` mit Platzhaltern. */
export interface BeaconSpec {
  port: number;
  profile: number;
  ssid: number;
  dest: string;
  via: string[];
  text: string;
}

/** Laufende Wiederholung einer Bake. */
export interface BeaconStatus {
  port: number;
  from: string;
  dest: string;
  every_min: number;
  next_ms: number;
}

/** Hinweise auf neue Daten bei inaktivem Fenster; ab Werk nur `flash`. */
export interface NotifySettings {
  flash: boolean;
  toast: boolean;
  badge: boolean;
  sound: boolean;
}

/** Abschnitt `[diagnostics]`: Stufe der Protokolldatei. */
export interface DiagnosticsSettings {
  log_level: "error" | "warn" | "info" | "debug";
}

export interface TerminalSettings {
  /** Offene Tabs beim nächsten Start wiederherstellen (ab Werk ein). */
  restore_tabs: boolean;
  /** Einträge je Tab (100 bis 20000, ab Werk 1500). */
  max_entries: number;
}

/** Abschnitt `[advanced]`. */
export interface AdvancedSettings {
  /** hamterm-Modus (Datenkanal zwischen zwei hamterm-Stationen). */
  hamterm_mode: boolean;
  /** Notfallfunktionen (`[advanced.emergency]`); fehlt in älteren Dateien/Tests. */
  emergency?: EmergencySettings;
}

/** Notfallfunktionen (Verschlüsselung), nur nach bestätigtem Rechtshinweis. */
export interface EmergencySettings {
  enabled: boolean;
  /** Unix-Sekunden der Bestätigung des Rechtshinweises. */
  legal_ack_at: number | null;
  auto_accept_encryption: boolean;
}

export interface Settings {
  station: StationSettings;
  /** Eigene Rufzeichen; leer = noch keins eingerichtet (Erststart). */
  calls: CallSettings[];
  ports: PortSettings[];
  ui: UiSettings;
  monitor: MonitorSettings;
  /** Abschnitt `[beacon]`; fehlt in älteren Tests. */
  beacon?: BeaconSettings;
  /** Abschnitte `[aprs]` und `[map]`; fehlen in älteren Dateien. */
  aprs?: AprsSettings;
  map?: MapSettings;
  notify: NotifySettings;
  incoming: IncomingSettings;
  texts: TextSettings;
  diagnostics: DiagnosticsSettings;
  /** Fehlt in älteren Tests. */
  terminal?: TerminalSettings;
  /** Altes `[mail]`, das noch kein Rufzeichen vorfand; das erste Rufzeichen übernimmt es (nur durchreichen). */
  pending_mail?: MailSettings | null;
  /** Abschnitt `[transfer]`; fehlt in älteren Tests. */
  transfer?: TransferSettings;
  /** Abschnitt `[advanced]`; fehlt in älteren Tests. */
  advanced?: AdvancedSettings;
  /** Abschnitt `[update]` (Hinweis auf neue Versionen); fehlt in älteren Tests. */
  update?: { check: boolean };
}

export type MailCharset = "latin1" | "utf8" | "cp437";

/** Boxtyp des Funkwegs. */
export type MailBoxType = "auto" | "openbcm" | "bpq" | "fbb";

/** Abschnitt `[calls.mail.radio]` (Mail über Funk). */
export interface MailRadioSettings {
  enabled: boolean;
  /** Port-Nummer; 0 = erster vorhandener Port. */
  port: number;
  box_call: string;
  via: string;
  box_type: MailBoxType;
  /** Minuten, 0 = aus, sonst mindestens 10. */
  interval_min: number;
  /** Titel je Rubrik, 10..200. */
  board_titles: number;
}

/** Abschnitt `[calls.mail]` (Mail eines Rufzeichens über TCP zur Heimat-Box, dazu `radio`). */
export interface MailSettings {
  /** Mail über TCP eingeschaltet. */
  tcp_enabled: boolean;
  /** Host der Box; leer = kein TCP-Zugang. */
  host: string;
  /** Benutzer; leer = eigenes Rufzeichen ohne SSID (zugleich Tresor-Schlüssel des Passworts). */
  user: string;
  pop3_port: number;
  smtp_port: number;
  nntp_port: number;
  /** Heimat-Box; leer = aus dem Host abgeleitet. */
  home_bbs: string;
  /** Minuten, 0 = aus, sonst 5..1440. */
  interval_min: number;
  charset: MailCharset;
  radio: MailRadioSettings;
}

export interface SsidPreview {
  call: string;
  auto: boolean;
}

// --- Stationsverzeichnis und Verbindungsprotokoll ---
// Ohne nutzbare Datenbank lehnen alle Befehle mit
// "Datenbank nicht verfügbar: …" ab; `storeStatus` liefert den Grund.

export type StationKind = "User" | "Mailbox" | "Digi";

/** Eintrag im Stationsverzeichnis (Rufzeichen normalisiert, `-0` entfällt). */
export interface Station {
  call: string;
  kind: StationKind;
  name: string;
  qth: string;
  locator: string;
  email: string;
  website: string;
  notes: string;
  preferred_port: PortId | null;
  /** Pfad zu dieser Station (einheitlich geschrieben), leer = direkt. */
  path: string;
  /** Alte Anmeldefelder (vor mehreren Rufzeichen): werden nicht mehr gespeichert, immer leer senden. Anmeldungen: `stationLogins`/`saveStationLogin`. */
  login_user: string;
  login_method: LoginMethod;
  login_auto: boolean;
}

export type LoginMethod = "none" | "password" | "numbers";

/** Anmeldung an einer Gegenstelle als ein eigenes Rufzeichen (`own_call` ohne SSID). */
export interface StationLogin {
  call: string;
  own_call: string;
  login_user: string;
  login_method: LoginMethod;
  login_auto: boolean;
}
export type SecretKind = "login" | "sysop";
/** Dazu das TCP-Passwort für Mail (Einstellungsbereich Mail). */
export type AnySecretKind = SecretKind | "mail" | "aprs";

export interface ContactStats {
  /** ms seit 1970 (UTC); nur aus beendeten Sitzungen. */
  last_ms: number | null;
  count: number;
}

/** Info-Spalte: Eintrag nach der Zuordnungsregel, Entfernung vom eigenen Locator. */
export interface StationInfo {
  station: Station | null;
  stats: ContactStats;
  distance_km: number | null;
  bearing_deg: number | null;
  /** Himmelsrichtung, z. B. "SE". */
  compass: string | null;
}

export type EndReason = "Local" | "Remote" | "Timeout" | "Refused" | "Rejected" | "Aborted" | "Shutdown" | "Emergency" | "TestAlarm" | "Bulletin" | "Object" | "ObjectRemoved" | "Unknown";

export interface LogEntry {
  id: number;
  /** Verbindungsversuch, ms seit 1970 (UTC). */
  started_ms: number;
  connected_ms: number | null;
  ended_ms: number | null;
  local: string;
  remote: string;
  via: string[];
  /** Besuchte Stationen (Weiterverbindungen) in Besuchsreihenfolge. */
  visits: string[];
  incoming: boolean;
  port_id: PortId;
  port_name: string;
  rx_bytes: number;
  tx_bytes: number;
  /** `null` = Sitzung läuft noch. */
  end: EndReason | null;
  /** Text einer APRS-Notfallmeldung oder eines eigenen Bulletins (`end`), sonst leer. */
  note?: string;
  /** Position einer Notfallmeldung. */
  pos?: AprsPosition | null;
}

/** Alle Felder optional. */
export interface LogFilter {
  call?: string;
  /** Eigenes Grundrufzeichen (`local`, alle SSIDs); leer = alle. */
  own_call?: string;
  /** `true` = nur eingehende, `false` = nur ausgehende. */
  direction?: boolean | null;
  since_ms?: number | null;
  /** 0 = Standard (500). */
  limit?: number;
}

export const getSettings = (): Promise<Settings> => invoke("get_settings");

/** Speichert; mit `radioLogin` auch die Anmeldung am Box-Kontakt. Hinweise zum Funkweg kommen als Ereignis `mail_hints` (`onMailHints`; das Backend liefert sie auch als Rückgabe, hier nicht genutzt). */
export const saveSettings = async (settings: Settings, radioLogin?: RadioLogin): Promise<void> => {
  await invoke("save_settings", { settings, radioLogin: radioLogin ?? null });
};

export const previewSsid = (remote: string, profile: number): Promise<SsidPreview> =>
  invoke("preview_ssid", { remote, profile });

/** Liefert die Sitzungs-Kennung; Tabs trotzdem aus `SessionOpened` bauen. */
/** `path`: Pfad (Digipeater `V …` und Knoten, z. B. „V DB0ABC, OE2XGR“), leer = direkt; Fehler beim Lesen kommen als Meldung zurück. */
export const connect = (port: number, profile: number, remote: string, path: string): Promise<number> =>
  invoke("connect", { port, profile, remote, path });

/** Liefert die Sendekennung für `Delivered`; leerer Text wird abgelehnt. */
export const send = (session: number, text: string): Promise<number> =>
  invoke("send", { session, text });

/** Sanft trennen; ein zweiter Aufruf trennt sofort. */
export const disconnect = (session: number): Promise<void> => invoke("disconnect", { session });

/** Fordert die Stationsdaten der hamterm-Gegenstelle an; das Ergebnis kommt als `PeerInfoResult`. */
export const fetchPeerInfo = (session: number): Promise<void> => invoke("fetch_peer_info", { session });

/** Datei per AutoBIN, DIDADIT oder YAPP senden; Verlauf als Ereignis `Transfer`. */
export const sendFile = (
  session: number,
  path: string,
  compression: TxCompression,
  protocol: TransferProtocol = "autobin",
): Promise<void> => invoke("send_file", { session, path, compression, protocol });

/** Löscht die Teildatei (`.part`, `.part.json`) zu `path` im Download-Ordner. */
export const discardPartial = (path: string): Promise<void> => invoke("discard_partial", { path });

/** Bisher empfangener Teil bzw. fertiges JPEG zu `path` (Download-Ordner) als `data:`-URL. */
export const partialImage = (path: string): Promise<string> => invoke("partial_image", { path });

/** Bricht die laufende Übertragung des Tabs ab; `direction`: im hamterm-Modus nur diese Richtung (ohne: beide). */
export const abortTransfer = (session: number, direction?: TransferDirection): Promise<void> =>
  invoke("abort_transfer", { session, direction: direction ?? null });

/** Name und Größe einer Datei (Fehler bei Ordnern und fehlenden Dateien). */
/** Name, Größe und Kompressionsvorschlag (`suggest_zip`: ZIP, außer schon gepackte Formate) einer Datei. */
export interface FileInfo {
  name: string;
  size: number;
  suggest_zip: boolean;
}
export const fileInfo = (path: string): Promise<FileInfo> => invoke("file_info", { path });

/** Bereitet ein Bild zum Senden auf (längste Seite max. `maxPx`, JPEG-Qualität 1..100). */
export const prepareImage = (
  path: string,
  maxPx: number | null,
  quality: number,
): Promise<{ path: string; bytes: number; width: number; height: number }> =>
  invoke("prepare_image", { path, maxPx, quality });

/** Legt ein Bild aus der Zwischenablage (PNG/JPEG-Bytes) ab; liefert den Pfad für „Datei übertragen“. */
export const savePastedImage = (bytes: Uint8Array): Promise<string> => invoke("save_pasted_image", bytes);
/** Bild direkt aus der Zwischenablage des Systems (abgelegt als PNG); `null`, wenn dort keines liegt. */
export const pasteClipboardImage = (): Promise<string | null> => invoke("paste_clipboard_image");

/** Standardordner für empfangene Dateien. */
export const defaultDownloadDir = (): Promise<string> => invoke("default_download_dir");

/** Zeigt eine empfangene Datei im Dateimanager (sonst ihren Ordner). */
export const revealFile = (path: string): Promise<void> => invoke("reveal_file", { path });

/** Ergebnis der Textvorschau (Platzhalter ersetzt, unbekannte gemeldet). */
export interface Rendered {
  text: string;
  unknown: string[];
}

/** Textvorschau; `call` wählt das eigene Rufzeichen (Mail-Signatur), ohne `call` das Standard-Rufzeichen. */
export const renderTextPreview = (template: string, known: boolean, call?: string): Promise<Rendered> =>
  invoke("render_text_preview", call === undefined ? { template, known } : { template, known, call });

/** Bake senden; mit `everyMin` danach im Abstand wiederholen. */
export const beaconSend = (spec: BeaconSpec, everyMin: number | null): Promise<void> => invoke("beacon_send", { spec, everyMin });
export const beaconStop = (): Promise<void> => invoke("beacon_stop");

/** TRACE-Spur: Art eines Systemeintrags und Einträge (wie `trace.rs`). */
export type TraceSys = "start" | "connect" | "disconnect" | "gap" | "packed_missing";
export type TraceItem =
  | { kind: "text"; time_ms: number; from: string; text: string }
  | { kind: "sys"; time_ms: number; sys: TraceSys; from: string | null };

/** Startet eine Spur auf einem Port für das Paar a/b; liefert die Kennung. */
export const traceStart = (port: number, a: string, b: string): Promise<number> => invoke("trace_start", { port, a, b });

/** Beendet eine Spur. */
export const traceStop = (id: number): Promise<void> => invoke("trace_stop", { id });

/** Öffnet einen ausgefallenen Port erneut (bei laufendem Port wirkungslos). */
export const retryPort = (port: number): Promise<void> => invoke("retry_port", { port });

/** Liste der seriellen Schnittstellen, nach Namen sortiert (bei Fehlern leer). */
export const serialPorts = (): Promise<SerialPortInfo[]> => invoke("serial_ports");

/** CM108-kompatible HID-Geräte für die PTT (bei Fehlern leer). */
export const cm108Devices = (): Promise<HidPttDevice[]> => invoke("cm108_devices");

/** Tongeräte für die Port-Art Soundkarte (Namen der Ein- und Ausgänge). */
export const audioDevices = (): Promise<{ inputs: string[]; outputs: string[] }> => invoke("audio_devices");

/** Stand der Updateprüfung; `newer` nur, wenn es eine neuere Version gibt. */
export interface UpdateStatus {
  acknowledged: boolean;
  last_ok_ms: number | null;
  newer: { version: string; notes: string; url: string } | null;
  skipped: boolean;
}
export const updateStatus = (): Promise<UpdateStatus> => invoke("update_status");
/** Fragt GitHub; nicht `manual`: nur, wenn eingeschaltet und fällig, ohne Fehler. */
export const updateCheck = (manual: boolean): Promise<UpdateStatus> => invoke("update_check", { manual });
export const updateAck = (): Promise<UpdateStatus> => invoke("update_ack");
export const updateSkip = (version: string | null): Promise<UpdateStatus> => invoke("update_skip", { version });

/** Kennung aller angeschlossenen Geräte; ändert sich beim An- und Abstecken (öffnet kein Tongerät). */
export const deviceFingerprint = (): Promise<string> => invoke("device_fingerprint");

/** Startet den PCAP-Mitschnitt und liefert den Dateipfad. */
export const startCapture = (): Promise<string> => invoke("start_capture");

export const stopCapture = (): Promise<void> => invoke("stop_capture");

/** Öffnet im Systembrowser; nur http/https, sonst Fehler. */
export const openUrl = (url: string): Promise<void> => invoke("open_url", { url });

/** Taskleisten-Symbol blinkt, bis das Fenster aktiv wird. */
export const requestAttention = (): Promise<void> => invoke("request_attention");

/** Zähler im Fenstertitel ("(3) hamterm"); 0 = ohne. */
export const setUnreadTitle = (unread: number): Promise<void> => invoke("set_unread_title", { unread });

/** Benachrichtigung des Betriebssystems. */
export const showNotification = (title: string, body: string): Promise<void> =>
  invoke("show_notification", { title, body });

/** Fehlertext beim Öffnen der Datenbank, sonst `null`. */
export const storeStatus = (): Promise<string | null> => invoke("store_status");

export const listStations = (query: string, kind: StationKind | null = null): Promise<Station[]> =>
  invoke("list_stations", { query, kind });

/** Genauer Treffer (ohne Zuordnungsregel). */
export const getStation = (call: string): Promise<Station | null> => invoke("get_station", { call });

/** Mit `oldCall` wird der Eintrag umbenannt; ohne ist ein vorhandenes Rufzeichen ein Fehler. */
export const saveStation = (station: Station, oldCall: string | null = null): Promise<Station> =>
  invoke("save_station", { station, oldCall });

/** Knoten des Pfads als Kontakte Typ Digi anlegen; liefert Knoten, die schon als anderer Typ eingetragen sind. */
export const ensurePathContacts = (call: string, path: string): Promise<{ call: string; kind: StationKind }[]> =>
  invoke("ensure_path_contacts", { call, path });

/** Gespeichert ja/nein; Fehlertext, wenn der Passwortspeicher nicht lesbar ist.
 *  Mit `ownCall` gelten Login und SysOp für dieses eigene Rufzeichen. */
export const vaultStatus = (
  call: string,
  ownCall: string | null = null,
): Promise<{ login: boolean; sysop: boolean; mail?: boolean }> => invoke("vault_status", { call, ownCall });

/** `null` oder leerer Text entfernt das Passwort. Login und SysOp gelten je
 *  eigenem Rufzeichen (`ownCall` Pflicht). */
export const setStationSecret = (
  call: string,
  kind: AnySecretKind,
  value: string | null,
  ownCall: string | null = null,
): Promise<void> => invoke("set_station_secret", { call, kind, value, ownCall });

/** Klartext nur auf ausdrücklichen Klick (Augen-Knopf im Formular). */
export const revealStationSecret = (
  call: string,
  kind: AnySecretKind,
  ownCall: string | null = null,
): Promise<string | null> => invoke("reveal_station_secret", { call, kind, ownCall });

/** Anmeldungen an der Gegenstelle `call` je eigenem Rufzeichen. */
export const stationLogins = (call: string): Promise<StationLogin[]> => invoke("station_logins", { call });

/** Verfahren `none` mit leerem Benutzer löscht die Anmeldung. */
export const saveStationLogin = (login: StationLogin): Promise<void> => invoke("save_station_login", { login });

export const resetVault = (): Promise<void> => invoke("reset_vault");

export const deleteStation = (call: string): Promise<void> => invoke("delete_station", { call });

export const stationInfo = (call: string): Promise<StationInfo> => invoke("station_info", { call });

/** Gespeicherte Tabs vom letzten Lauf (JSON der Oberfläche) oder `null`. */
export const loadTabs = (): Promise<string | null> => invoke("load_tabs");

/** Neuester Schnappschuss der offenen Tabs (Backend schreibt gedrosselt). */
export const putTabs = (json: string): Promise<void> => invoke("put_tabs", { json });

export const queryLog = (filter: LogFilter = {}): Promise<LogEntry[]> => invoke("query_log", { filter });

/**
 * Abonniert die Engine-Ereignisse. Nur einmal pro Seite aufrufen: die
 * frühen Ereignisse werden nur beim ersten Start der Weiterleitung
 * wiedergegeben, ein zweiter Listener bekäme sie nicht. Erst nach dem
 * Registrieren des Listeners wird die Weiterleitung gestartet, damit frühe
 * Ereignisse (Port bereit, Hinweise zu den Einstellungen) nicht verloren gehen.
 */
export async function onEngineEvent(cb: (e: EngineEvent) => void): Promise<UnlistenFn> {
  const un = await listen<EngineEvent>("engine", (ev) => cb(ev.payload));
  try {
    await invoke("start_events");
  } catch (e) {
    un();
    throw e;
  }
  return un;
}

/** Teile einer Sicherung. */
export type Part = "settings" | "stations" | "log" | "aprs" | "secrets" | "station_key";

export interface BackupInfo {
  encrypted: boolean;
  created: string;
  app_version: string;
  parts: Part[];
}

export interface SafetyEntry {
  path: string;
  created: string;
  size: number;
}

/** `skipped_group_keys`: Gruppenschlüssel, die nicht ins Backup konnten (auf diesem Rechner nicht lesbar); `notes`: Hinweise, z. B. Rufzeichen ohne Stationsschlüssel. */
export interface CreateResult {
  skipped_group_keys: number;
  notes: string[];
}
export const createBackup = (parts: Part[], password: string | null, path: string): Promise<CreateResult> =>
  invoke("create_backup", { parts, password, path });

/** Bei nötigem Passwort ist der Fehler genau `PASSWORD_REQUIRED`. */
export const inspectBackup = (path: string, password: string | null): Promise<BackupInfo> =>
  invoke("inspect_backup", { path, password });

/** Liefert den Pfad der Sicherung vorher. */
export interface RestoreResult {
  safety: string;
  notes: string[];
}
export const restoreBackup = (path: string, password: string | null, parts: Part[]): Promise<RestoreResult> =>
  invoke("restore_backup", { path, password, parts });

export const listSafetyBackups = (): Promise<SafetyEntry[]> => invoke("list_safety_backups");

export const openDataFolder = (sub: "logs" | "backups"): Promise<void> => invoke("open_data_folder", { sub });

export const vaultAvailable = (): Promise<boolean> => invoke("vault_available");

/** Eigener Stationsschlüssel (nie geheimes Material). */
export interface StationKeyInfo {
  fingerprint: string;
  created_ms: number;
}

/** Erzeugt den Schlüssel des Rufzeichens `call` beim ersten Aufruf. */
export const stationKeyInfo = (call: string): Promise<StationKeyInfo> => invoke("station_key_info", { call });

/** Schlüssel exportieren; ohne `password` als Datei ohne Passwort. */
export const exportStationKey = (call: string, path: string, password: string | null): Promise<void> =>
  invoke("export_station_key", { call, path, password });

/** Schlüssel importieren; `password` nur für geschützte Dateien. */
export const importStationKey = (call: string, path: string, password: string | null): Promise<StationKeyInfo> =>
  invoke("import_station_key", { call, path, password });

/** Ob eine Schlüsseldatei mit Passwort geschützt ist. */
export const stationKeyFileProtected = (path: string): Promise<boolean> => invoke("station_key_file_protected", { path });

export const rotateStationKey = (call: string): Promise<StationKeyInfo> => invoke("rotate_station_key", { call });

/** Gruppenschlüssel für die Anzeige; nie der Schlüssel selbst. */
export interface GroupKeyEntry {
  /** Ob dieser Rechner den Schlüssel öffnen kann; `null` = unbekannt (Passwortspeicher gesperrt). */
  readable: boolean | null;
  /** Kennung, hex (4 Byte). */
  id: string;
  name: string;
  created_ms: number;
  /** Vorgeschlagener Dateiname der Austauschdatei. */
  file_name: string;
}

/** Liste; `readable` zeigt, welche Schlüssel dieser Rechner öffnen kann (`null` bei gesperrtem Tresor). */
export const groupKeys = (): Promise<GroupKeyEntry[]> => invoke("group_keys");
/** Verschlüsselung anfragen: Stationsschlüssel (`group` = null) oder Gruppe (Kennung hex). */
export const encryptionRequest = (session: SessionId, group: string | null): Promise<void> =>
  invoke("encryption_request", { session, group });
/** Antwort auf die Anfrage der Gegenstelle. */
export const encryptionAnswer = (session: SessionId, accept: boolean): Promise<void> =>
  invoke("encryption_answer", { session, accept });
/** Verschlüsselung beenden bzw. eigene Anfrage zurückziehen. */
export const encryptionOff = (session: SessionId): Promise<void> => invoke("encryption_off", { session });
/** „Klartext senden“: Sperre nach dem Ende der Verschlüsselung aufheben. */
export const confirmPlaintext = (session: SessionId): Promise<void> => invoke("confirm_plaintext", { session });
export const createGroupKey = (name: string): Promise<GroupKeyEntry> => invoke("create_group_key", { name });
export const importGroupKeyText = (text: string): Promise<GroupKeyEntry> => invoke("import_group_key_text", { text });
export const importGroupKeyFile = (path: string): Promise<GroupKeyEntry> => invoke("import_group_key_file", { path });
export const groupKeyText = (id: string): Promise<string> => invoke("group_key_text", { id });
/** SVG des QR-Codes; vom Programm erzeugt (nie Nutzereingabe). */
export const groupKeyQr = (id: string): Promise<string> => invoke("group_key_qr", { id });
export const exportGroupKey = (id: string, path: string): Promise<void> => invoke("export_group_key", { id, path });
export const deleteGroupKey = (id: string): Promise<void> => invoke("delete_group_key", { id });

/** Status eines gespeicherten Schlüssels einer Gegenstelle. */
export type TrustStatus = "unconfirmed" | "confirmed" | "disputed" | "replaced";

export interface PeerKey {
  /** Öffentlicher Schlüssel, hex (Kennung für die Aktionen). */
  pubkey: string;
  fingerprint: string;
  status: TrustStatus;
  first_seen_ms: number;
  last_seen_ms: number;
  /** Prüfcode mit dem eigenen Schlüssel (Standard-Rufzeichen zuerst); `null`, wenn keiner verfügbar ist. */
  check_code: string | null;
  /** Prüfcode je eigenem Rufzeichen mit Stationsschlüssel (Standard-Rufzeichen zuerst). */
  check_codes?: { own_call: string; code: string }[];
}

export type PeerKeyAction = "confirm" | "add_also" | "replace";

export const peerKeys = (call: string): Promise<PeerKey[]> => invoke("peer_keys", { call });

export const setPeerKeyStatus = (call: string, pubkey: string, action: PeerKeyAction): Promise<void> =>
  invoke("set_peer_key_status", { call, pubkey, action });

export const removePeerKey = (call: string, pubkey: string): Promise<void> => invoke("remove_peer_key", { call, pubkey });

export const createDiagnostics = (path: string, includeCaptures: boolean): Promise<void> =>
  invoke("create_diagnostics", { path, includeCaptures });

/** Dateinamen der Absturzberichte seit dem letzten Start. */
export const startupNotes = (): Promise<string[]> => invoke("startup_notes");

// --- Mail (Phase 3) ---
// Alle Befehle laufen außerhalb des Haupt-Threads; Fehler kommen als Text.
// Passwort: `setStationSecret(user, "mail", …)` mit dem effektiven
// Mail-Benutzer (`mail.user` oder eigenes Rufzeichen ohne SSID).

export type MailFolder = "inbox" | "outbox" | "sent" | "board" | "drafts";

/** Konto einer Mail: PR-Box (bisheriges Konto) oder Winlink. */
export type MailAccount = "prbox" | "winlink";

export interface MailMessage {
  id: number;
  /** Eigenes Grundrufzeichen, dem die Mail gehört. */
  own_call: string;
  /** Konto (PR-Box oder Winlink); fehlt in älteren Tests (= PR-Box). */
  account?: MailAccount;
  folder: MailFolder;
  /** Rubrik (nur `board`), sonst leer. */
  board: string;
  remote_id: string;
  article_no: number | null;
  from_addr: string;
  to_addr: string;
  subject: string;
  /** ms seit 1970 (UTC); `null` = ohne Datum. */
  date_ms: number | null;
  size: number;
  lines: number;
  /** In Listen immer `null`; bei `mailGet` der Text. */
  body: string | null;
  unread: boolean;
  /** Persönlich, lokal gelöscht: wird beim nächsten Abgleich in der Box gelöscht. */
  delete_pending: boolean;
  /** In der Box nicht mehr vorhanden. */
  gone: boolean;
  /** Sendefehler (Postausgang). */
  error: string | null;
  created_ms: number;
  /** Postausgang: Zustellung unklar (Box hat nicht bestätigt); kein automatisches Wiederholen. */
  held: boolean;
  /** Rohbytes gespeichert (7plus-Mail): Text nur zur Anzeige, gesendet wird roh. */
  has_raw: boolean;
  /**
   * Verschlüsselte hamterm-Mail. Empfangen: `body` ist die Rohfassung (über `mailDecrypt` öffnen);
   * Postausgang/Gesendet: `body` ist der eigene Klartext. Fehlt in älteren Tests.
   */
  encrypted?: boolean;
  /** Mail mit Dateianhang (Büroklammer in der Liste). Fehlt in älteren Tests. */
  has_attachment?: boolean;
  /** Text ist für den nächsten Funk-Abruf vorgemerkt. Fehlt in älteren Tests. */
  fetch_pending?: boolean;
  /** Anhänge; nur bei `mailGet` gefüllt (`body` ist dann nur der Text). */
  attachments?: MailAttachment[];
}

/** Anhang einer MIME-Mail. */
export interface MailAttachment {
  /** Schlüssel für Speichern und Vorschau. */
  index: number;
  name: string;
  /** Inhaltstyp laut Mail, z. B. `image/jpeg`. */
  mime: string;
  size: number;
  /** Am Inhalt erkanntes Bild (Vorschau möglich), sonst `null`. */
  image: string | null;
}

export interface MailGroup {
  name: string;
  subscribed: boolean;
  since_ms: number;
  max_age_days: number;
  last_article: number;
  article_count: number;
  /** Ungelesene Artikel (lokal). */
  unread: number;
}

export interface MailCounts {
  inbox_unread: number;
  outbox: number;
  /** Entwürfe (nur lokal); fehlt bei älteren Ständen. */
  drafts?: number;
  /** [Rubrik, ungelesen] der Abos. */
  boards: [string, number][];
}

export interface SyncReport {
  new_personal: number;
  new_board: number;
  sent: number;
  deleted: number;
  /** Anzeigefertig, je mit Schritt ("POP3: …", "SMTP: …", "NNTP: …", "Funk: …"). */
  errors: string[];
  finished_ms: number;
  /** Weg; fehlt in älteren Tests. */
  route?: "tcp" | "radio";
  /** TCP: Box nicht erreichbar (Verbindungsaufbau gescheitert). */
  tcp_unreachable?: boolean;
  duration_ms?: number;
  /** Funk: gesendete/empfangene Bytes. */
  tx_bytes?: number;
  rx_bytes?: number;
  /** Funk: Mails mit Anhang, die auf TCP warten. */
  held_for_tcp?: number;
  /** Funk (BPQ/FBB): Boxtyp und Version, z. B. „BPQMail 6.0.24.1“. */
  box_info?: string;
  /** Funk (BPQ/FBB): ältere Nachrichten außerhalb des Fensters übersprungen. */
  radio_skipped_old?: boolean;
  /** Funk: Boxtyp nicht erkannt oder anders als eingestellt (kein Abgleich). */
  radio_detect_failed?: boolean;
  /** Hinweise (keine Fehler), anzeigefertig. */
  hints?: string[];
}

/** Inhalt des Ereignisses `mail` und von `mailStatus`. */
export interface MailStatus {
  /** Eigenes Grundrufzeichen, dessen Stand das ist; fehlt in älteren Tests. */
  call?: string;
  /** Abgleich dieses Rufzeichens läuft. */
  running: boolean;
  /** Ende des letzten fehlerfreien Abgleichs (über Neustarts gemerkt). */
  last_ok_ms: number | null;
  last_report: SyncReport | null;
  counts: MailCounts;
  /** TCP-Weg bereit (ein und Host eingetragen). Veraltet: `tcp` nutzen. */
  enabled: boolean;
  /** Mail-Passwort (TCP) hinterlegt. */
  has_password: boolean;
  /** Warum zuletzt nicht abgeglichen wurde (kein Passwort, "Schlüsselbund gesperrt …", Einspielen …). */
  note: string | null;
  /** Fortschritt des laufenden Abgleichs; fehlt in älteren Tests. */
  progress?: SyncProgress | null;
  /** Voraussichtlicher Beginn des nächsten Abgleichs (Countdown); fehlt in älteren Tests. */
  next_ms?: number | null;
  /** Weg-Knopf TCP; fehlt in älteren Tests. */
  tcp?: RouteStatus;
  /** Weg-Knopf Funk; fehlt in älteren Tests. */
  radio?: RouteStatus;
  /** Sitzung des laufenden Funk-Abgleichs (Tab „Mail · <Box>“ öffnen/beschriften). */
  radio_session?: number | null;
  /** Box-Rufzeichen des Funkwegs (leer = nicht eingerichtet). */
  radio_box?: string;
}

/** `idle`: ein, zuletzt nicht benutzt; `active`: letzter erfolgreicher Abgleich lief darüber; `running`: läuft; `failed`: letzter Versuch gescheitert (`detail`). */
export type RouteState = "idle" | "active" | "running" | "failed";

/** Zustand eines Wegs (TCP/Funk) für die Weg-Knöpfe. */
export interface RouteStatus {
  configured: boolean;
  enabled: boolean;
  state: RouteState;
  /** Erster Fehlertext des letzten Versuchs (nur bei `failed`). */
  detail: string | null;
}

export type MailRoute = "tcp" | "radio";

/** Lücke `lo..=hi` einer Rubrik; `want`: 0 nur angezeigt, 1 nächsten Block holen, 2 ganz holen. */
export interface MailGap {
  board: string;
  lo: number;
  hi: number;
  want: number;
}

/** „Verzeichnis vollständig holen“: Titel und geschätzte Funkzeit in Sekunden (1200 Bd). */
export interface FullEstimate {
  titles: number;
  seconds: number;
}

/** Anmeldung am Box-Kontakt aus Optionen → Mail → Funk (Passwort über `setStationSecret`). */
export interface RadioLogin {
  login_method: LoginMethod;
  login_user: string;
  /** Eigenes Rufzeichen, dem die Anmeldung gilt (Optionen → Mail: das gewählte). */
  own_call: string;
}

export type SyncPhase =
  | "pop3"
  | "smtp"
  | "nntp"
  | "radio_send"
  | "radio_delete"
  | "radio_personal"
  | "radio_boards"
  | "radio_fetch";

/** `done` von `total`: POP3 neue Mails, SMTP Postausgang, NNTP Rubriken. */
export interface SyncProgress {
  phase: SyncPhase;
  done: number;
  total: number;
  /** Funk: Mail, deren Inhalt gerade geholt wird. */
  mail_id?: number | null;
}

/** Liste ohne Text, neueste zuerst (höchstens 5000); `filter` sucht in Absender und Betreff; ohne `account` die PR-Box. */
export const mailList = (
  call: string,
  folder: MailFolder,
  board = "",
  filter = "",
  account?: MailAccount,
): Promise<MailMessage[]> =>
  invoke("mail_list", account ? { call, folder, board, filter, account } : { call, folder, board, filter });

/** Mail samt Text; Rubrik-Artikel ohne Text werden dabei aus der Box geholt. */
/** Mail samt Text; ein Rubrik-Beitrag ohne Text wird über NNTP geholt, außer `net` = false (nur die Datenbank). */
export const mailGet = (id: number, net = true): Promise<MailMessage> => invoke("mail_get", net ? { id } : { id, net });

export const mailMarkRead = (id: number, read: boolean): Promise<void> => invoke("mail_mark_read", { id, read });

/** Alle Mails eines Ordners bzw. einer Rubrik lokal als gelesen; liefert die Anzahl. */
export const mailMarkAllRead = (call: string, folder: MailFolder, board = "", account?: MailAccount): Promise<number> =>
  invoke("mail_mark_all_read", account ? { call, folder, board, account } : { call, folder, board });

/** Originalkopf (Posteingang/Rubrik); fehlt er bei einem Rubrik-Artikel, holt hamterm ihn aus der Box. */
export const mailHeaders = (id: number): Promise<string> => invoke("mail_headers", { id });

/** Anhang speichern; ohne `path` unter freiem Namen im Download-Ordner. Liefert den Pfad. */
export const mailAttachmentSave = (id: number, index: number, path?: string): Promise<string> =>
  invoke("mail_attachment_save", { id, index, path: path ?? null });

/** Bildvorschau eines Anhangs als `data:`-URL. */
export const mailAttachmentPreview = (id: number, index: number): Promise<string> => invoke("mail_attachment_preview", { id, index });

/** Verteiler des jüngsten eigenen Beitrags an die Rubrik (Kurzname, z. B. OEVSV); leer, wenn keiner. */
export const mailLastDist = (call: string, board: string): Promise<string> => invoke("mail_last_dist", { call, board });

/** Lokal löschen (persönlich: beim nächsten Abgleich auch in der Box); stößt keinen Abgleich an. */
export const mailDelete = (id: number): Promise<void> => invoke("mail_delete", { id });

/** In den Postausgang (prüft Empfänger, Betreff ≤ 80 Zeichen) und Abgleich anstoßen; liefert die Kennung. */
/** Weiterleiten: Anhänge `indices` der Mail `id` mitnehmen. */
export interface MailForward {
  id: number;
  indices: number[];
}

export const mailQueue = (
  call: string,
  to: string,
  subject: string,
  body: string,
  attachments?: string[],
  forward?: MailForward,
): Promise<number> =>
  invoke("mail_queue", {
    call,
    to,
    subject,
    body,
    attachments: attachments?.length ? attachments : null,
    forward: forward?.indices.length ? forward : null,
  });

/** Datei für einen Anhang beim Schreiben. */
export interface MailFileInfo {
  path: string;
  name: string;
  size: number;
}

/** Inhalt eines Entwurfs (alle Felder des Schreibfensters; Anhänge als Pfade). */
export interface DraftData {
  to: string;
  cc: string;
  subject: string;
  body: string;
  files: string[];
  reply_to: number | null;
  /** Schalter „Verschlüsseln“ (bleibt im Entwurf erhalten). */
  encrypt: boolean;
  /** Schalter „Signatur“ (fehlt in alten Entwürfen = an). */
  signature?: boolean;
  /** Rubrik-Beitrag (PR-Box): Rubrik und Verteiler. */
  board: string | null;
  dist: string | null;
}

/** Entwurf zum Öffnen: Anhänge mit Name und Größe, fehlende Dateien in `missing`. */
export interface MailDraft {
  id: number;
  call: string;
  account: MailAccount;
  draft: DraftData;
  files: MailFileInfo[];
  missing: string[];
}

/** Entwurf speichern (`id` = null: neu); liefert die Kennung. Ein anderes Konto verschiebt ihn dorthin. */
export const mailDraftSave = (call: string, account: MailAccount, id: number | null, draft: DraftData): Promise<number> =>
  invoke("mail_draft_save", { call, account, id, draft });
export const mailDraftGet = (id: number): Promise<MailDraft> => invoke("mail_draft_get", { id });
export const mailDraftDelete = (id: number): Promise<void> => invoke("mail_draft_delete", { id });
export const mailDraftMove = (call: string, id: number, account: MailAccount): Promise<boolean> => invoke("mail_draft_move", { call, id, account });

/** Name und Größe gewählter Dateien (Fehler, wenn eine keine Datei ist). */
export const mailFilesInfo = (paths: string[]): Promise<MailFileInfo[]> => invoke("mail_files_info", { paths });

/** Warum „verschlüsseln“ an eine Person gesperrt ist. */
export type MailEncryptBlocked = "emergency_off" | "not_a_call" | "no_key" | "disputed";

/** Gewählter Schlüssel einer Person (nie geheimes Material). */
export interface MailEncryptPerson {
  call: string;
  fingerprint: string;
  status: TrustStatus;
}

export interface MailEncryptTarget {
  target: MailEncryptPerson | null;
  blocked: MailEncryptBlocked | null;
}

/** Schlüssel für eine verschlüsselte Mail an `to` (Person) oder der Grund der Sperre. */
export const mailEncryptTarget = (call: string, to: string): Promise<MailEncryptTarget> => invoke("mail_encrypt_target", { call, to });

/** Verschlüsselt in den Postausgang: an die Person (`group` = null) oder mit Gruppenschlüssel (Kennung hex). */
export const mailQueueEncrypted = (call: string, to: string, subject: string, body: string, group: string | null): Promise<number> =>
  invoke("mail_queue_encrypted", { call, to, subject, body, group });

export type MailOpenError =
  | "malformed"
  | "newer_version"
  | "not_for_this_key"
  | "group_key_missing"
  | "bad_signature"
  | "too_large"
  | "key_unavailable";

/** Status des Absenders aus dem Vertrauensspeicher (nur gelesen). */
export type MailSenderTrust = "confirmed" | "unconfirmed" | "disputed" | "unknown";

export type MailCryptHint =
  | { kind: "from_mismatch"; from: string }
  | { kind: "header_mismatch"; header: string }
  | { kind: "address_mismatch"; actual: string };

export interface MailDecrypted {
  kind: "person" | "group";
  group_id: string | null;
  group_name: string | null;
  subject: string;
  text: string;
  sender_call: string;
  sender_fingerprint: string;
  trust: MailSenderTrust;
  address: string;
  timestamp_ms: number;
  hints: MailCryptHint[];
}

export interface MailDecryptResult {
  mail: MailDecrypted | null;
  error: MailOpenError | null;
}

/** Empfangene verschlüsselte Mail öffnen (jedes Mal aus der gespeicherten Rohfassung). */
export const mailDecrypt = (id: number): Promise<MailDecryptResult> => invoke("mail_decrypt", { id });

/** Mail im Postausgang ändern (Fehlertext wird gelöscht). */
export const mailUpdateOutbox = (id: number, to: string, subject: string, body: string): Promise<void> =>
  invoke("mail_update_outbox", { id, to, subject, body });

/** "Jetzt abgleichen" (ohne Weg: automatische Wahl, Funk ohne Wartezeit) bzw. "Jetzt über TCP/Funk"; Ergebnis bzw. Grund kommt als Ereignis `mail`. */
export const mailSyncNow = (call: string, route?: MailRoute): Promise<void> => invoke("mail_sync_now", { call, route: route ?? null });

/** Weg ein-/ausschalten (speichert die Einstellungen); liefert die neuen Einstellungen, die zusätzlich als Ereignis `settings` kommen (`onSettingsChanged` → `loadSettings`). */
export const mailRouteSetEnabled = (call: string, route: MailRoute, on: boolean): Promise<Settings> =>
  invoke("mail_route_set_enabled", { call, route, on });

/** Laufenden Funk-Abgleich abbrechen (an der Box `Q`, dann trennen). */
export const mailRadioAbort = (call: string): Promise<void> => invoke("mail_radio_abort", { call });

/** Inhalt einer Mail über Funk vormerken; `now` startet sofort einen Funk-Abgleich. */
export const mailRequestFetch = (id: number, now: boolean): Promise<void> => invoke("mail_request_fetch", { id, now });
/** Vormerkung „über Funk holen“ aufheben. */
export const mailCancelFetch = (id: number): Promise<void> => invoke("mail_cancel_fetch", { id });

/** Lücke ab `lo` über Funk holen (nächster Block bzw. `full` ganz); `now` startet sofort. */
export const mailRequestGap = (call: string, board: string, lo: number, full: boolean, now: boolean): Promise<void> =>
  invoke("mail_request_gap", { call, board, lo, full, now });

/** Schätzung für „Verzeichnis vollständig holen“ über Funk. */
export const mailBoardFull = (call: string, board: string): Promise<FullEstimate> => invoke("mail_board_full", { call, board });

/** „Verzeichnis vollständig holen“ über Funk starten. */
export const mailBoardFullStart = (call: string, board: string): Promise<FullEstimate> =>
  invoke("mail_board_full_start", { call, board });

/** Lücken einer Rubrik, aufsteigend. */
export const mailGaps = (call: string, board: string): Promise<MailGap[]> => invoke("mail_gaps", { call, board });

/** Ereignis `settings`: das Backend hat die Einstellungen selbst geändert (z. B. Weg-Knopf); mit `loadSettings` übernehmen. */
export const onSettingsChanged = (cb: (s: Settings) => void): Promise<UnlistenFn> =>
  listen<Settings>("settings", (ev) => cb(ev.payload));

/** Ereignis `mail_hints`: Hinweise beim Speichern des Funkwegs (z. B. Knoten-Kontakt nicht Typ Digi). */
export const onMailHints = (cb: (hints: string[]) => void): Promise<UnlistenFn> =>
  listen<string[]>("mail_hints", (ev) => cb(ev.payload));

export const mailStatus = (call: string): Promise<MailStatus> => invoke("mail_status", { call });

/** Eintrag der Rufzeichen-Übersicht (Auswahl im Mail-Bereich, Seitenleiste). */
export interface MailOverview {
  call: string;
  /** Mail-Zugang eingetragen (TCP-Host oder Funk). */
  configured: boolean;
  /** Ungelesene persönliche Mails. */
  unread: number;
  /** Abgleich dieses Rufzeichens läuft. */
  running: boolean;
  /** Winlink eingerichtet („Winlink nutzen“ an); fehlt in älteren Tests. */
  winlink?: boolean;
  /** Ungelesene der PR-Box; fehlt in älteren Tests. */
  unread_prbox?: number;
  /** Ungelesene des Winlink-Kontos; fehlt in älteren Tests. */
  unread_winlink?: number;
  /** Winlink-Konto zeigen; fehlt in älteren Tests. */
  winlink_visible?: boolean;
}

/** Übersicht aller eigenen Rufzeichen: Standard-Rufzeichen zuerst, dann wie in den Einstellungen. */
export const mailOverview = (): Promise<MailOverview[]> => invoke("mail_overview");

/** Zahl der Mail-Einträge eines Rufzeichens (Rückfrage vor dem Löschen des Rufzeichens). */
export const mailCountCall = (call: string): Promise<number> => invoke("mail_count_call", { call });

/** Bekannte Rubriken; `refresh` holt vorher die Liste der Box. */
export const mailGroups = (call: string, refresh: boolean): Promise<MailGroup[]> => invoke("mail_groups", { call, refresh });

/** Abonnieren (Höchstalter 1–3650 Tage für den ersten Abruf) oder abbestellen. */
export const mailSubscribe = (call: string, name: string, subscribed: boolean, maxAgeDays = 30): Promise<void> =>
  invoke("mail_subscribe", { call, name, subscribed, maxAgeDays });

/** Köpfe älterer Artikel einer Rubrik holen; liefert die Anzahl neuer. */
export const mailLoadOlder = (call: string, group: string): Promise<number> => invoke("mail_load_older", { call, group });

/** POP3-Anmeldung prüfen (ändert nichts); liefert die Anzahl Mails in der Box. */
export const mailCheckLogin = (call: string): Promise<number> => invoke("mail_check_login", { call });

// --- 7plus im Mail-Bereich (Phase 4b) ---

/** Stand der ersten 7plus-Stelle einer Mail (legt nichts ab); `null` = keine 7plus-Mail. */
export const sevenplusCheck = (id: number): Promise<SevenPlusInfo | null> => invoke("sevenplus_check", { id });

/** Alle 7plus-Teile einer Mail im Download-Ordner ablegen und ggf. zusammensetzen; je Teil ein Stand. */
export const sevenplusCollect = (id: number): Promise<SevenPlusInfo[]> => invoke("sevenplus_collect", { id });

/** Vorschau „Datei als 7plus senden“; `too_big` (Teile/Zeilen 0), wenn die Datei zu groß ist. */
export interface SevenPlusPlan {
  /** 8.3-Name (GROSS). */
  name: string;
  size: number;
  /** Zeilen je Teil. */
  lines: number;
  parts: number;
  too_big: boolean;
}

/** Ohne `lines` gilt der Standard (138 Zeilen je Teil). Leere/fehlende Datei = Fehler. */
export const sevenplusPlan = (path: string, lines?: number): Promise<SevenPlusPlan> => invoke("sevenplus_plan", { path, lines });

/** Ergebnis von „Datei als 7plus senden“: je Teil eine Mail im Postausgang. */
export interface SevenPlusQueued {
  name: string;
  parts: number;
  mail_ids: number[];
}

/** Datei als 7plus in den Postausgang (je Teil eine Mail, Rohbytes) und Abgleich anstoßen. */
export const sevenplusSend = (call: string, path: string, to: string, lines?: number): Promise<SevenPlusQueued> =>
  invoke("sevenplus_send", { call, path, to, lines });

/** Ereignis `mail` der PR-Box: bei Beginn/Ende eines Abgleichs und nach Änderungen der Zähler (ohne Winlink-Stände). */
export const onMailEvent = (cb: (s: MailStatus) => void): Promise<UnlistenFn> =>
  listen<MailStatus | WinlinkStatus>("mail", (ev) => {
    if ((ev.payload as { account?: string }).account !== "winlink") cb(ev.payload as MailStatus);
  });

// --- Winlink (Telnet zum Winlink-Server oder Packet-Gateway) ---

/** Bericht eines Winlink-Abgleichs. */
export interface WinlinkReport {
  /** Vom Server angenommen. */
  sent: number;
  /** Neu im Posteingang. */
  received: number;
  /** Abgelehnt (bleibt mit Fehlertext im Postausgang). */
  rejected: number;
  /** Fehlertext, z. B. „Winlink-Anmeldung abgelehnt“. */
  error: string | null;
  tx_bytes: number;
  rx_bytes: number;
  finished_ms: number;
  duration_ms: number;
}

/** Ereignis `mail` mit `account: "winlink"` und `winlinkStatus`: Stand des Winlink-Kontos eines Rufzeichens. */
export interface WinlinkStatus {
  account: "winlink";
  call: string;
  running: boolean;
  /** „Winlink nutzen“ an. */
  enabled: boolean;
  has_password: boolean;
  /** Ende des letzten fehlerfreien Abgleichs (über Neustarts gemerkt). */
  last_ok_ms: number | null;
  last_report: WinlinkReport | null;
  counts: MailCounts;
  /** Warum zuletzt nicht abgeglichen wurde (kein Passwort, aus …). */
  note: string | null;
  /** Nächster Abgleich nach Intervall (der früheste aller Wege); `null` bei Intervall 0. */
  next_ms: number | null;
  /** Weg-Knöpfe Telnet, Packet und Funkmodem (wie `tcp`/`radio` der PR-Box). */
  routes: WinlinkRoutes;
  /** Sitzung des laufenden Abgleichs oder der Kontoprüfung über Funk (Tab wie beim PR-Box-Abruf über Funk). */
  packet_session: number | null;
  /** Gateway des Packet-Wegs (leer = nicht eingerichtet). */
  packet_gateway: string;
  /** Gateway des Funkmodem-Wegs (leer = nicht eingerichtet). */
  modem_gateway: string;
  /** Der laufende Funk-Lauf ist „Konto prüfen“ (kein Abgleich). */
  checking: boolean;
  /** Ergebnis der letzten Kontoprüfung über Funk (nur im Speicher). */
  last_check: WinlinkCheckResult | null;
}

/** Ergebnis von „Konto prüfen“ über Packet; `error` null = Anmeldung erfolgreich. */
export interface WinlinkCheckResult {
  error: string | null;
  finished_ms: number;
}

/** Weg-Knöpfe des Winlink-Kontos. */
export interface WinlinkRoutes {
  telnet: RouteStatus;
  packet: RouteStatus;
  modem: RouteStatus;
}

/** Ereignis `mail`, nur Winlink-Stände. */
export const onWinlinkEvent = (cb: (s: WinlinkStatus) => void): Promise<UnlistenFn> =>
  listen<MailStatus | WinlinkStatus>("mail", (ev) => {
    if ((ev.payload as { account?: string }).account === "winlink") cb(ev.payload as WinlinkStatus);
  });

/** Winlink-Abgleich von Hand über `route` (ohne: bevorzugter Weg, Rückfall nur, wenn der nicht eingerichtet ist); kehrt nach dem Lauf zurück (Ergebnis als Ereignis), Fehler nur, wenn nicht abgeglichen wurde. */
export const winlinkSyncNow = (call: string, route?: WinlinkRoute): Promise<void> =>
  invoke("winlink_sync_now", route ? { call, route } : { call });

/** „Konto prüfen“: Anmeldung ohne Nachrichtenaustausch über `route` (ohne: bevorzugter Weg). */
export const winlinkCheck = (call: string, route?: WinlinkRoute): Promise<void> =>
  invoke("winlink_check", route ? { call, route } : { call });

/** Bricht den Winlink-Abgleich über Funk ab (Verbindung wird getrennt, Postausgang bleibt). */
export const winlinkAbort = (call: string): Promise<void> => invoke("winlink_abort", { call });

/** Winlink-Passwort setzen; `null` oder leer entfernt es. */
export const winlinkSetPassword = (call: string, password: string | null): Promise<void> =>
  invoke("winlink_set_password", { call, password });

export const winlinkHasPassword = (call: string): Promise<boolean> => invoke("winlink_has_password", { call });

export const winlinkStatus = (call: string): Promise<WinlinkStatus> => invoke("winlink_status", { call });

/** Neue Nachricht in den Winlink-Postausgang (Empfänger geprüft); liefert die Kennung. */
export const winlinkQueue = (
  call: string,
  to: string[],
  cc: string[],
  subject: string,
  body: string,
  files: string[] = [],
): Promise<number> => invoke("winlink_queue", { call, to, cc, subject, body, files });

// ---- Rufzeichen umziehen ----
export interface CallMoveCounts {
  contacts: number;
  logins: number;
  log: number;
  mails: number;
  boards: number;
  station_key: boolean;
}
export interface CallImportPreview {
  call: string;
  created: string;
  app_version: string;
  incoming: CallMoveCounts;
  existing: CallMoveCounts | null;
}
export interface CallImportReport {
  call: string;
  replaced: boolean;
  counts: CallMoveCounts;
  safety: string;
  needs_ports: boolean;
  notes: string[];
}
export const exportCall = (call: string, path: string, password: string): Promise<CallMoveCounts> =>
  invoke("export_call", { call, path, password });
export const previewCallImport = (path: string, password: string): Promise<CallImportPreview> =>
  invoke("preview_call_import", { path, password });
export const importCall = (path: string, password: string): Promise<CallImportReport> =>
  invoke("import_call", { path, password });

// ---- APRS ----
export interface AprsPosition {
  lat: number;
  lon: number;
}
/** Tabelle `/`, `\` oder Overlay-Zeichen, dazu der Symbolcode. */
export interface AprsSymbol {
  table: string;
  code: string;
}
export type AprsStationKind = { type: "Station" } | { type: "Object"; from: string } | { type: "Item"; from: string };
export type AprsVia = { type: "Direct" } | { type: "Digi"; call: string } | { type: "ThirdParty" } | { type: "Net" };
export interface AprsTrackPoint {
  pos: AprsPosition;
  ms: number;
  /** Verzögert wiederholte Bake (vom Spurfilter ausgeblendet). */
  dup?: boolean;
}
/** Eine APRS-Station, ein Objekt oder Item (getrennt vom Stationsverzeichnis). */
export interface AprsStation {
  /** Eindeutiger Schlüssel: Rufzeichen, bei Objekten und Items `obj:<Name>`. */
  key: string;
  /** Anzeigename (Rufzeichen bzw. Name des Objekts oder Items). */
  name: string;
  kind: AprsStationKind;
  symbol: AprsSymbol | null;
  pos: AprsPosition | null;
  pos_implausible: boolean;
  track: AprsTrackPoint[];
  speed_kmh?: number | null;
  last_ms: number;
  port: number;
  via: AprsVia;
  /** Zuletzt über Funk bzw. NET gehört (ms); fehlt, wenn nie. */
  last_rf_ms?: number | null;
  last_net_ms?: number | null;
  path: string;
  comment: string;
  status: string;
  weather: string | null;
  /** Rohpakete, neueste zuerst. */
  raw: string[];
  /** Digipeater, der die eigene Bake zuletzt wiederholt hat. */
  echo_by: string | null;
}
export type AprsOutState = "queued" | "waiting" | "acked" | "rejected" | "gave_up" | "paused" | "sent";
export type AprsMsgAction = "kick" | "pause" | "resume" | "discard";
/** Eine APRS-Nachricht; `own_call` mit SSID, unter der sie lief; Bulletins: `peer` = `BLN<id>/<Absender>`. */
export interface AprsMsgRow {
  id: number;
  own_call: string;
  peer: string;
  outgoing: boolean;
  text: string;
  number: string | null;
  /** Nur bei ausgehenden. */
  state: AprsOutState | null;
  tries: number;
  created_ms: number;
  last_tx_ms: number | null;
  /** Ausgehend: bestätigt oder beendet; Bulletin: zuletzt gehört. */
  done_ms: number | null;
  port: number;
  read: boolean;
  bulletin: boolean;
}
/** `missing.what`: `call`, `position`, `tx_port`, `port_not_assigned`. */
export type AprsBeaconStatus =
  | { state: "off" }
  | { state: "missing"; what: string[] }
  | { state: "paused" }
  | { state: "running"; from: string; every_min: number; last_ms: number | null; next_ms: number; ports: number[] };

export type AprsNetState = "off" | "missing" | "connecting" | "connected" | "waiting";
/** NET-Verbindung; `missing`: `call`, `server`, `position_or_filter`. */
export interface AprsNetStatus {
  state: AprsNetState;
  addr: string | null;
  /** Anmeldung bestätigt (Senden erlaubt). */
  verified: boolean;
  /** Wartezeit bis zum nächsten Durchlauf (ms), nur bei `waiting`. */
  retry_ms: number | null;
  missing: string[];
  /** Seit wann die Verbindung besteht (Unix-ms), nur bei `connected`. */
  since_ms?: number | null;
}

/** Weg eines Gesprächs: Automatik, nur Funk oder nur NET. */
export type AprsRoute = "auto" | "rf" | "net";

export const aprsStations = (): Promise<AprsStation[]> => invoke("aprs_stations");
/** Rohframes der Spur einer Station, Reihenfolge wie `track`. */
export const aprsTrackFrames = (key: string): Promise<AprsTrackFrame[]> => invoke("aprs_track_frames", { key });
/** Nachrichten des eigenen APRS-Rufzeichens mit allen SSIDs. */
export const aprsMessages = (): Promise<AprsMsgRow[]> => invoke("aprs_messages");
export const aprsSend = (to: string, text: string): Promise<AprsMsgRow> => invoke("aprs_send", { to, text });
export type OwnBulletinKind = "general" | "announce" | "group";
export type BulletinRepeat = "once" | "min20" | "hourly";
export type BulletinWay = "rf" | "net" | "both";
export interface BulletinContent {
  kind: OwnBulletinKind;
  group: string;
  /** Kennung der ersten Zeile, weitere zählen hoch. */
  first: string;
  text: string;
  exercise: boolean;
}
export interface BulletinSpec {
  content: BulletinContent;
  repeat: BulletinRepeat;
  way: BulletinWay;
}
export interface BulletinOutLine {
  addr: string;
  text: string;
}
/** Ein eigenes Bulletin; `held`: nach Neustart angehalten, bis der Nutzer zustimmt. */
export interface OwnBulletin {
  id: number;
  own_call: string;
  spec: BulletinSpec;
  lines: BulletinOutLine[];
  state: "running" | "held" | "done";
  created_ms: number;
  until_ms: number;
  next_ms: number;
  last_ms: number | null;
  sent_rf: boolean;
  sent_net: boolean;
  waiting: boolean;
}
/** Zeilen, wie sie hinausgehen; Ablehnung: `empty`, `group`, `id` oder `too_long`. */
export const aprsBulletinPreview = (content: BulletinContent): Promise<BulletinOutLine[]> => invoke("aprs_bulletin_preview", { content });
export const aprsOwnBulletins = (): Promise<OwnBulletin[]> => invoke("aprs_bulletins");
/** `replace`: neuer Text für dieses laufende Bulletin. */
export const aprsBulletinSend = (spec: BulletinSpec, replace: number | null): Promise<void> => invoke("aprs_bulletin_send", { spec, replace });
export const aprsBulletinAction = (id: number, action: "now" | "resume" | "end"): Promise<void> => invoke("aprs_bulletin_action", { id, action });
/** Inhalt eines eigenen Objekts (`item`: ohne Uhrzeit, für Dauerhaftes). */
export interface ObjectContent {
  kind: "object" | "item";
  name: string;
  /** Tabelle bzw. Überlagerung und Zeichen, z. B. `/o`. */
  symbol: string;
  pos: AprsPosition | null;
  text: string;
  exercise: boolean;
}
export interface ObjectSpec {
  content: ObjectContent;
  repeat: "once" | "min10" | "min30" | "always";
  way: BulletinWay;
}
/** Ein eigenes Objekt; `held`: nach Neustart angehalten, `ending`: Löschmeldungen gehen noch hinaus. */
export interface OwnObject {
  id: number;
  own_call: string;
  spec: ObjectSpec;
  name: string;
  text: string;
  state: "running" | "held" | "ending" | "done";
  created_ms: number;
  /** `null`: bis der Nutzer es beendet. */
  until_ms: number | null;
  next_ms: number;
  last_ms: number | null;
  sent_rf: boolean;
  sent_net: boolean;
  waiting: boolean;
  kills: number;
}
export interface ObjectPreview {
  info: string;
  cut: boolean;
}
/** Infofeld, wie es hinausgeht; Ablehnung: `name`, `name_short`, `symbol` oder `position`. */
export const aprsObjectPreview = (content: ObjectContent): Promise<ObjectPreview> => invoke("aprs_object_preview", { content });
export const aprsOwnObjects = (): Promise<OwnObject[]> => invoke("aprs_objects");
/** `replace`: neuer Inhalt für dieses Objekt (gleicher Name). */
export const aprsObjectSend = (spec: ObjectSpec, replace: number | null): Promise<void> => invoke("aprs_object_send", { spec, replace });
/** `end` löscht es auch bei den anderen Stationen. */
export const aprsObjectAction = (id: number, action: "now" | "resume" | "end"): Promise<void> => invoke("aprs_object_action", { id, action });
export const aprsMsgAction = (id: number, action: AprsMsgAction): Promise<void> =>
  invoke("aprs_msg_action", { id, action });
/** `ownCall`: `own_call` der Zeilen des Gesprächs. */
export const aprsMarkRead = (ownCall: string, peer: string): Promise<void> =>
  invoke("aprs_mark_read", { ownCall, peer });
/** Alle Bulletins bis einschließlich der Kennung `upToId` als gelesen markieren. */
export const aprsBulletinsRead = (upToId: number): Promise<void> => invoke("aprs_bulletins_read", { upToId });
export const aprsDeletePeer = (ownCall: string, peer: string): Promise<void> =>
  invoke("aprs_delete_peer", { ownCall, peer });
export const aprsBeaconNow = (): Promise<void> => invoke("aprs_beacon_now");
export const aprsBeaconPause = (paused: boolean): Promise<void> => invoke("aprs_beacon_pause", { paused });
/** Wege aller Gespräche des eigenen APRS-Rufzeichens (Gegenstelle groß geschrieben). */
export const aprsRoutes = (): Promise<[string, AprsRoute][]> => invoke("aprs_routes");
export const aprsSetRoute = (peer: string, route: AprsRoute): Promise<void> => invoke("aprs_set_route", { peer, route });
export const aprsNetStatus = (): Promise<AprsNetStatus> => invoke("aprs_net_status");
/** Aktueller Zustand der Bake (danach laufend über das Ereignis `AprsBeacon`). */
export const aprsBeaconStatus = (): Promise<AprsBeaconStatus> => invoke("aprs_beacon_status");
/** Neu anmelden (nach geändertem Passcode). */
export const aprsNetRelogin = (): Promise<void> => invoke("aprs_net_relogin");
/** `null` = kein Passcode gespeichert. */
export const aprsPasscodeCheck = (): Promise<boolean | null> => invoke("aprs_passcode_check");

// ---- Kartenkacheln ----
/** Zustand der angezeigten Karte für die Kartenleiste. */
export interface TileStatus {
  map: string;
  /** Server, von dem zuletzt eine Kachel kam. */
  source: string | null;
  pending: number;
  /** Keine eingeschaltete Quelle oder alle gerade übersprungen. */
  offline: boolean;
}

/** Kacheln über IPC als Bytes statt über das Schema `hamtile` (Rückfall für WebKitGTK). */
export const tileViaIpc: boolean = false;

/** URL-Vorlage für Leaflet: unter Windows `http://hamtile.localhost/…`, sonst `hamtile://localhost/…`. */
export function tileUrl(map: string, userAgent: string = typeof navigator === "undefined" ? "" : navigator.userAgent): string {
  return /Windows/i.test(userAgent)
    ? `http://hamtile.localhost/${map}/{z}/{x}/{y}`
    : `hamtile://localhost/${map}/{z}/{x}/{y}`;
}

/** Geländehöhe in Metern aus den SRTM-Dateien; `null` ohne passende Datei. */
export const aprsElevation = (lat: number, lon: number): Promise<number | null> => invoke("aprs_elevation", { lat, lon });
/** Geländehöhen für mehrere Punkte `[lat, lon]` (je `null` ohne SRTM-Datei), höchstens 2000. */
export const aprsElevations = (points: [number, number][]): Promise<(number | null)[]> => invoke("aprs_elevations", { points });
/** Wetterberichte einer Station (Rufzeichen oder `obj:<Name>`) der letzten 24 Stunden. */
export const aprsWxHistory = (key: string): Promise<{ ts_ms: number; weather: string }[]> => invoke("aprs_wx_history", { key });
/** Höhe, Geschwindigkeit und Messwerte einer Station (Rufzeichen oder `obj:<Name>`) der letzten 24 Stunden. */
export const aprsTrackHistory = (key: string): Promise<TrackSample[]> => invoke("aprs_track_history", { key });
/** Funkwege einer Station: wer hat welche gemeldete Position gehört (`gate` `null` = eigene Station). */
export const aprsHeardPaths = (
  key: string,
): Promise<{ pos: AprsPosition; digis: string[]; gate: string | null; near?: string; count: number; last_ms: number }[]> => invoke("aprs_heard_paths", { key });
/** Kartenausschnitt `[Süd, West, Nord, Ost]` zusätzlich aus NET empfangen; `null` beendet das. */
export const aprsNetView = (area: [number, number, number, number] | null): Promise<void> => invoke("aprs_net_view", { area });
/** Ordner der Kachelablage und der Höhendaten (`.hgt`), Zahl der `.hgt`-Dateien. */
export const mapFolders = (): Promise<{ tiles: string; srtm: string; srtm_files: number }> => invoke("map_folders");
/** Öffnet den Ordner der Höhendaten (legt `srtm1`/`srtm3` an). */
export const srtmOpenFolder = (): Promise<void> => invoke("srtm_open_folder");

/** Kachel als Bytes (Rückfall); Fehler, wenn keine vorhanden. */
export const tileGet = (map: string, z: number, x: number, y: number): Promise<ArrayBuffer> =>
  invoke("tile_get", { map, z, x, y });
/** Ausschnitt neu laden; liefert [neu, fehlgeschlagen]. */
export const tileReload = (map: string, z: number, x0: number, x1: number, y0: number, y1: number): Promise<[number, number]> =>
  invoke("tile_reload", { map, z, x0, x1, y0, y1 });
/** Quelle prüfen; liefert die Dauer in ms. */
export const tileCheck = (url: string): Promise<number> => invoke("tile_check", { url });
/** Belegte Größe der Ablage in Bytes. */
export const tileUsage = (): Promise<number> => invoke("tile_usage");
/** Ablage einer Karte oder (`null`) ganz leeren. */
export const tileClear = (map: string | null): Promise<void> => invoke("tile_clear", { map });
export const tileOpenFolder = (): Promise<void> => invoke("tile_open_folder");
export const tileStatus = (): Promise<TileStatus> => invoke("tile_status");
