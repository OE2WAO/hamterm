<script lang="ts">
  import { errText } from "../../lib/engineText";
  import { tick, untrack } from "svelte";
  import HelpButton from "../HelpButton.svelte";
  import Icon from "../Icon.svelte";
  import { portPage } from "../../lib/help";
  import SwitchRow from "./SwitchRow.svelte";
  import AudioLevel from "./AudioLevel.svelte";
  import { t, fill } from "../../lib/i18n";
  import {
    changeSettings,
    clock,
    lastError,
    lastRx,
    monitorEntries,
    portAudio,
    portDevices,
    ports as portStatus,
    sessions,
    settings,
  } from "../../lib/stores";
  import {
    audioDevices,
    cm108Devices,
    deviceFingerprint,
    retryPort,
    serialPorts,
    type AudioChannel,
    type Charset,
    type KissInit,
    type LinkParams,
    type ModemMode,
    type ModemSettings,
    type ExtModemType,
    type PortKind,
    type PortKindType,
    type HidPttDevice,
    type PortSettings,
    type PttKind,
    type SerialPortInfo,
    type TncSettings,
  } from "../../lib/api";
  import { addPortToDefault, allProfiles, profileLabel, setPortAssigned } from "../../lib/ownCalls";
  import {
    agoText,
    channelPorts,
    deviceText,
    EXT_MODEM_NAMES,
    kindKey,
    MODEM_DEFAULT,
    modemOf,
    modemOffReason,
    modemText,
    openSessionsOn,
    portAddress,
    portDetail,
    portFailed,
    portLabel,
    portOn,
    portReconnecting,
    rxQuiet,
    soundBase,
  } from "../../lib/portStatus";

  // Voreinstellungen je Port (wie im Protokollkern).
  const STANDARD: LinkParams = {
    paclen: 256,
    maxframe: 4,
    n2: 10,
    t1_init_ms: 3000,
    t1_min_ms: 1000,
    t1_max_ms: 30000,
    t3_ms: 180000,
    radio_baud: 1200,
  };
  const CHARSETS: Charset[] = ["Windows1252", "Utf8", "Cp437"];
  const ARTEN: PortKindType[] = ["axudp", "kiss_tcp", "kiss_serial", "soundcard", "soundcard_modem", "external_modem"];
  /** Externe Modems der Auswahl. */
  const EM_ARTEN: ExtModemType[] = ["ardop", "vara_hf", "vara_fm"];
  // Grenzen und Vorgaben wie in `settings.rs` bzw. im Transport.
  // VARA FM hat keine Bandbreite (stellt man in VARA ein); gespeichert bleibt ein Wert von VARA HF.
  const EM_VARA_HF = { bandbreiten: [500, 2300, 2750], bandbreite: 2300, port: 8300 };
  const EM_VORGABEN: Record<ExtModemType, { bandbreiten: number[]; bandbreite: number; port: number }> = {
    ardop: { bandbreiten: [200, 500, 1000, 2000], bandbreite: 500, port: 8515 },
    vara_hf: EM_VARA_HF,
    vara_fm: EM_VARA_HF,
  };
  // Platzhalter für Programm und Argumente; VARA startet ohne Argumente.
  const EM_PROGRAMM: Record<ExtModemType, { programm: string; argumente: string }> = {
    ardop: { programm: "ardopcf", argumente: "{port} 0 0" },
    vara_hf: { programm: "VARA.exe", argumente: "" },
    vara_fm: { programm: "VARAFM.exe", argumente: "" },
  };
  const EM_VERSUCHE_MIN = 2;
  const EM_VERSUCHE_MAX = 15;
  const EM_VERSUCHE = 5;
  /** Port-Arten mit hamterm als Modem (Soundkarte und weiteres Modem auf ihrem Kanal). */
  const istTon = (k: PortKindType): boolean => k === "soundcard" || k === "soundcard_modem";
  /**
   * FX.25 beim Senden: Prüfbyte je Block und das größte Paclen, bei dem ein voller Frame mit
   * einem Digipeater noch in einen Block passt (Test `recommended_paclen_fits` im Modem).
   */
  const FX25_PACLEN: Record<number, number> = { 16: 200, 32: 180, 64: 150 };
  const MODEM_ARTEN: ModemMode[] = ["afsk", "fsk"];
  /** Baud der Auswahl; andere Werte über „andere …“. */
  const MODEM_BAUD = [300, 1200, 2400, 4800, 9600];
  /** Töne (Mitte, Shift), die beim Wechsel der Baud eingesetzt werden. */
  const TON_VORGABE: Record<number, [number, number]> = { 300: [1700, 200], 1200: [1700, 1000] };
  // Grenzen wie `validate_modem` im Backend (FSK braucht mindestens 4 Abtastwerte je Bit).
  const MODEM_BAUD_MIN = 50;
  const MODEM_BAUD_MAX = 19200;
  const FSK_BAUD_MAX = 9600;
  const TON_MIN = 100;
  const TON_MAX = 6000;
  const KANAELE: AudioChannel[] = ["mono", "left", "right"];
  const PTT_ARTEN: PttKind[] = ["none", "rts", "dtr", "civ", "cm108"];
  /** GPIO-Pins eines CM108 (CM119: 8); Vorgabe 3 wie bei fast allen Interfaces. */
  const GPIOS = [1, 2, 3, 4, 5, 6, 7, 8];
  const GPIO_STANDARD = 3;
  const CIV_STANDARD = { address: 0xa4, baud: 115200 };
  const PROFILE: KissInit[] = ["none", "kenwood_tn", "kenwood", "the_firmware", "custom"];
  /** Profile, bei denen hamterm das Datenband per „TN 2,x“ setzt. */
  const mitBand = (i: KissInit): boolean => i === "kenwood_tn" || i === "kenwood";
  const BAUDRATEN = [1200, 2400, 4800, 9600, 19200, 38400, 57600, 115200];
  const FUNK_BAUD = [1200, 9600];
  // Vorgaben der TNC-Parameter (wie `TncParams::default()` im Transport).
  const TNC_STANDARD: TncSettings = {
    use_device: true,
    txdelay_ms: 300,
    persist: 63,
    slottime_ms: 100,
    txtail_ms: 10,
    full_duplex: false,
  };
  const TNC_ZEIT_MAX = 2550;
  /** TXTAIL neuer Soundkarten-Ports: etwas Nachlauf, damit das Funkgerät das Rahmenende sicher aussendet. */
  const SC_TXTAIL_MS = 50;
  // Noch nicht umgesetzte Anbindungen.
  const SPAETER = [
    ["po_later_agw", "po_later_agw_d"],
    ["po_later_flex", "po_later_flex_d"],
  ];

  interface Form {
    kind: PortKindType;
    name: string;
    // AXUDP
    host: string;
    remote: number | null;
    local: number | null;
    keepalive: boolean;
    // KISS über TCP
    tcpHost: string;
    tcpPort: number | null;
    // KISS (TCP und seriell)
    channel: number | null;
    radioBaud: number;
    // KISS seriell
    device: string;
    baud: number;
    init: KissInit;
    initLines: string;
    exitKiss: boolean;
    dataBand: number;
    // Soundkarte
    scInput: string;
    scOutput: string;
    scChannel: AudioChannel;
    scLevel: number;
    scPtt: PttKind;
    pttDevice: string;
    civAddr: string;
    civBaud: number;
    /** GPIO-Pin der PTT bei CM108. */
    pttGpio: number;
    // Modem (Soundkarte und weiteres Modem)
    mdMode: ModemMode;
    /** Baud; bei „andere …“ aus dem Zahlfeld. */
    mdBaud: number | null;
    mdBaudOther: boolean;
    mdMid: number | null;
    mdShift: number | null;
    /** Töne vom Nutzer gesetzt: der Wechsel der Baud lässt sie stehen. */
    mdToneOwn: boolean;
    mdScrambler: boolean;
    mdFx25: number;
    // Weiteres Modem: Grundport (Soundkarten-Port)
    base: number | null;
    // Externes Modem (PTT: Felder wie bei der Soundkarte)
    emModem: ExtModemType;
    emHost: string;
    emPort: number | null;
    emBandwidth: number;
    emAttempts: number | null;
    emListen: boolean;
    emProgram: string;
    emArgs: string;
    // TNC-Parameter (KISS und Soundkarte)
    tncDevice: boolean;
    txdelay: number | null;
    persist: number | null;
    slottime: number | null;
    txtail: number | null;
    duplex: boolean;
    charset: Charset;
    paclen: number | null;
    maxframe: number | null;
    n2: number | null;
    t1: number | null;
    t1min: number | null;
    t1max: number | null;
    t3: number | null;
  }

  const hex2 = (n: number): string => n.toString(16).toUpperCase().padStart(2, "0");

  const leer = (): Form => ({
    kind: "axudp",
    name: "",
    host: "",
    remote: null,
    local: null,
    keepalive: true,
    tcpHost: "127.0.0.1",
    tcpPort: 8001,
    channel: 0,
    radioBaud: STANDARD.radio_baud,
    device: "",
    baud: 9600,
    init: "none",
    initLines: "",
    exitKiss: false,
    dataBand: 0,
    scInput: "",
    scOutput: "",
    scChannel: "mono",
    scLevel: 50,
    scPtt: "rts",
    pttDevice: "",
    civAddr: hex2(CIV_STANDARD.address),
    civBaud: CIV_STANDARD.baud,
    pttGpio: GPIO_STANDARD,
    mdMode: MODEM_DEFAULT.mode,
    mdBaud: MODEM_DEFAULT.baud,
    mdBaudOther: false,
    mdMid: MODEM_DEFAULT.afsk_mid_hz,
    mdShift: MODEM_DEFAULT.afsk_shift_hz,
    mdToneOwn: false,
    mdScrambler: MODEM_DEFAULT.scrambler,
    mdFx25: MODEM_DEFAULT.fx25,
    base: null,
    emModem: "ardop",
    emHost: "127.0.0.1",
    emPort: EM_VORGABEN.ardop.port,
    emBandwidth: EM_VORGABEN.ardop.bandbreite,
    emAttempts: EM_VERSUCHE,
    emListen: false,
    emProgram: "",
    emArgs: "",
    tncDevice: TNC_STANDARD.use_device,
    txdelay: TNC_STANDARD.txdelay_ms,
    persist: TNC_STANDARD.persist,
    slottime: TNC_STANDARD.slottime_ms,
    txtail: TNC_STANDARD.txtail_ms,
    duplex: TNC_STANDARD.full_duplex,
    charset: "Utf8",
    paclen: STANDARD.paclen,
    maxframe: STANDARD.maxframe,
    n2: STANDARD.n2,
    t1: STANDARD.t1_init_ms,
    t1min: STANDARD.t1_min_ms,
    t1max: STANDARD.t1_max_ms,
    t3: STANDARD.t3_ms,
  });

  /** `null` = neuer Port, sonst die Kennung des bearbeiteten Ports. */
  let bearbeite = $state<number | null>(null);
  /** Was das Gerät des bearbeiteten Ports beim Einschalten gemeldet hat (TH-D74/D75). */
  let geraetMeldung = $derived(bearbeite === null ? "" : deviceText($portDevices[bearbeite], $t));
  let f = $state<Form>(leer());
  // Neuer Port: Beim Wechsel auf bzw. weg von „Soundkarte“ (auch weiteres Modem) die
  // TXTAIL-Vorgabe mitwechseln, solange noch die Vorgabe der bisherigen Art drinsteht;
  // beim weiteren Modem den ersten Soundkarten-Port als Grundport vorschlagen.
  // Bestehende Ports (Bearbeiten) bleiben unverändert.
  let vorigeArt: PortKindType = leer().kind;
  $effect(() => {
    const art = f.kind;
    untrack(() => {
      const war = vorigeArt;
      vorigeArt = art;
      if (art === war || bearbeite !== null) return;
      if (istTon(art) && !istTon(war) && f.txtail === TNC_STANDARD.txtail_ms) f.txtail = SC_TXTAIL_MS;
      else if (!istTon(art) && istTon(war) && f.txtail === SC_TXTAIL_MS) f.txtail = TNC_STANDARD.txtail_ms;
      // Ein externes Modem tastet oft selbst: PTT-Vorgabe „keine“ statt RTS.
      if (art === "external_modem" && f.scPtt === "rts" && !f.pttDevice) f.scPtt = "none";
      else if (war === "external_modem" && f.scPtt === "none") f.scPtt = "rts";
      if (art === "soundcard_modem" && f.base === null) f.base = grundports[0]?.id ?? null;
    });
  });
  /**
   * Wechsel des Modemtyps: Vorgaben des alten Typs (und Bandbreiten, die es beim neuen nicht
   * gibt) durch die des neuen ersetzen; ein selbst eingetragener Port bleibt.
   */
  function modemWechsel(neu: ExtModemType): void {
    const war = EM_VORGABEN[f.emModem];
    const v = EM_VORGABEN[neu];
    if (f.emPort === war.port) f.emPort = v.port;
    if (f.emBandwidth === war.bandbreite || !v.bandbreiten.includes(f.emBandwidth)) f.emBandwidth = v.bandbreite;
    f.emModem = neu;
  }

  let fehler = $state("");
  let loeschen = $state<number | null>(null);
  let erweitert = $state(false);
  /** Bestätigung für Änderungen, die offene Verbindungen trennen (Schlüssel der Konfiguration). */
  let warnFuer = $state<string | null>(null);
  let warnAnzahl = $state(0);
  /** Die Warnung betrifft einen Soundkanal (Grundport und weitere Modems). */
  let warnKanal = $state(false);
  let formular: HTMLFormElement | undefined = $state();
  /** Gefundene serielle Schnittstellen; `null` = noch nicht eingelesen. */
  let geraete = $state<SerialPortInfo[] | null>(null);
  let liestEin = $state(false);
  /** Gefundene Tongeräte; `null` = noch nicht eingelesen. */
  let ton = $state<{ inputs: string[]; outputs: string[] } | null>(null);
  let liestTonEin = $state(false);
  /** Gefundene CM108-Geräte für die PTT; `null` = noch nicht eingelesen. */
  let hid = $state<HidPttDevice[] | null>(null);
  let liestHidEin = $state(false);

  let liste = $derived($settings?.ports ?? []);

  /** Grundport eines Soundkanals (Soundkarte: der Port selbst, weiteres Modem: `base`); sonst `null`. */
  const tonBasis = soundBase;

  /**
   * Offene Verbindungen auf allen Ports, die ein Neustart der Ports `l` trennt (bei Soundkarte
   * und weiterem Modem der ganze Kanal, siehe `channelPorts`).
   */
  const offeneBei = (...l: (PortSettings | undefined)[]): number =>
    openSessionsOn(
      [...new Set(l.flatMap((p) => (p ? channelPorts(p, liste) : [])))],
      $sessions,
    );
  /** Mindestens einer der Ports `l` gehört zu einem Soundkanal mit weiteren Modems (Warnung nennt dann den Kanal). */
  const kanalBei = (...l: (PortSettings | undefined)[]): boolean =>
    l.some((p) => p !== undefined && soundBase(p) !== null && channelPorts(p, liste).length > 1);

  /** Soundkarten-Ports, die als Grundport eines weiteren Modems in Frage kommen. */
  let grundports = $derived(liste.filter((p) => p.kind.type === "soundcard" && p.id !== bearbeite));
  /** Erstes weiteres Modem, das den Port `id` als Grundport nutzt. */
  const modemVon = (id: number | null): PortSettings | undefined =>
    id === null ? undefined : liste.find((p) => p.kind.type === "soundcard_modem" && p.kind.base === id);

  // Hostname, IPv4 oder IPv6 (ohne eckige Klammern); keine Leer- und Steuerzeichen.
  function hostOk(h: string): boolean {
    if (h.length > 253 || /[\s\u0000-\u001f\u007f]/.test(h)) return false;
    if (h.includes(":")) return /^[0-9a-f:]+(\.\d{1,3}\.\d{1,3}\.\d{1,3})?$/i.test(h) && (h.match(/:/g) ?? []).length >= 2;
    const teile = h.split(".");
    if (teile.every((x) => /^\d+$/.test(x))) return teile.length === 4 && teile.every((x) => x.length <= 3 && Number(x) <= 255);
    return teile.every((x) => /^[a-z0-9]([a-z0-9-]{0,61}[a-z0-9])?$/i.test(x));
  }

  // Host für den Doppelt-Vergleich wie in der Engine: ohne Groß-/Kleinschreibung, eigener Rechner einheitlich.
  function hostNorm(h: string): string {
    const x = h.trim().toLowerCase();
    return ["localhost", "127.0.0.1", "::1", "[::1]"].includes(x) ? "localhost" : x;
  }
  const hostLokal = (h: string): boolean => hostNorm(h) === "localhost";

  // IPv6-Adresse ohne eckige Klammern: der Transport verbindet mit (Host, Port), „[::1]“ wäre dort ein DNS-Name.
  const ohneKlammern = (h: string): string => h.trim().replace(/^\[(.*)\]$/, "$1");

  // Gerät für den Doppelt-Vergleich: Vorsatz `\\.\` weg, Windows-Namen ohne Groß-/Kleinschreibung.
  // Anders als die Engine (dort nur unter Windows) gilt das hier für jeden Namen ohne führendes `/`;
  // unter Linux/macOS sind Geräte Pfade unter /dev, daher macht das praktisch keinen Unterschied.
  function geraetNorm(d: string): string {
    const x = d.trim().replace(/^\\\\\.\\/, "");
    return x.startsWith("/") ? x : x.toLowerCase();
  }

  /** Neue Kennung: nie eine, die noch irgendwo in der Oberfläche vorkommt. */
  function freieId(): number {
    const ids = [
      ...liste.map((p) => p.id),
      ...$sessions.map((x) => x.port),
      ...Object.keys($portStatus).map(Number),
      ...$monitorEntries.map((e) => e.port),
    ].filter((n) => Number.isFinite(n));
    return Math.max(0, ...ids) + 1;
  }

  const warnText = (n: number, kanal = false): string =>
    fill($t(kanal ? (n === 1 ? "po_warn_channel_one" : "po_warn_channel_many") : n === 1 ? "po_warn_one" : "po_warn_many"), {
      n: String(n),
    });

  const portOk = (n: number | null): n is number => n !== null && Number.isInteger(n) && n >= 1 && n <= 65535;
  const ganz = (n: number | null): n is number => n !== null && Number.isInteger(n);
  const kanalOk = (n: number | null): n is number => ganz(n) && n >= 0 && n <= 15;
  const zeilen = (s: string): string[] =>
    s
      .split(/\r?\n/)
      .map((z) => z.trim())
      .filter((z) => z !== "");

  /**
   * Andere Ports für die Doppelt-Prüfung (beim Bearbeiten ohne den bearbeiteten). Wie in der
   * Engine belegen nur eingeschaltete Ports Gerät bzw. Adresse; ist der bearbeitete Port aus,
   * kollidiert er mit keinem.
   */
  function andere(): PortSettings[] {
    const selbst = liste.find((p) => p.id === bearbeite);
    if (selbst && !portOn(selbst)) return [];
    return liste.filter((p) => p.id !== bearbeite && portOn(p));
  }

  /** TNC-Werte gelten (Soundkarte: immer, sonst nur ohne „Parameter des Geräts verwenden“). */
  let tncAktiv = $derived(istTon(f.kind) || !f.tncDevice);
  /** Persistenz und Slot-Zeit (unter „Erweitert“); ein weiteres Modem nutzt die des Grundports. */
  let mitKanalzugriff = $derived(f.kind === "kiss_tcp" || f.kind === "kiss_serial" || f.kind === "soundcard");

  /** Modem aus dem Formular; Töne bzw. Scrambler des anderen Verfahrens bleiben gespeichert. */
  function modemAusFormular(): ModemSettings {
    return {
      mode: f.mdMode,
      baud: f.mdBaud as number,
      afsk_mid_hz: ganz(f.mdMid) ? f.mdMid : MODEM_DEFAULT.afsk_mid_hz,
      afsk_shift_hz: ganz(f.mdShift) ? f.mdShift : MODEM_DEFAULT.afsk_shift_hz,
      scrambler: f.mdScrambler,
      fx25: f.mdFx25,
    };
  }

  /** Modem-Felder des Formulars aus gespeicherten Kennwerten (auch der alten Form `"afsk1200"`). */
  function modemFormular(m: ModemSettings | "afsk1200" | undefined): Partial<Form> {
    const x = modemOf(m);
    return {
      mdMode: x.mode,
      mdBaud: x.baud,
      mdBaudOther: !MODEM_BAUD.includes(x.baud),
      mdMid: x.afsk_mid_hz,
      mdShift: x.afsk_shift_hz,
      mdToneOwn: !Object.values(TON_VORGABE).some(([m, s]) => m === x.afsk_mid_hz && s === x.afsk_shift_hz),
      mdScrambler: x.scrambler,
      mdFx25: x.fx25,
    };
  }

  /** Auswahl der Baud: bei 300 und 1200 die passenden Töne, solange der Nutzer sie nicht selbst gesetzt hat. */
  function baudWaehlen(v: string): void {
    if (v === "other") {
      f.mdBaudOther = true;
      return;
    }
    f.mdBaudOther = false;
    f.mdBaud = Number(v);
    const vor = TON_VORGABE[f.mdBaud];
    if (vor && !f.mdToneOwn) [f.mdMid, f.mdShift] = vor;
  }

  /** Untere und obere Tonfrequenz (Mitte ∓ Shift/2, gerundet wie im Backend); `null` bei ungültigen Feldern. */
  let toene = $derived.by((): [number, number] | null => {
    if (!ganz(f.mdMid) || !ganz(f.mdShift) || f.mdShift <= 0) return null;
    const halb = Math.floor(f.mdShift / 2);
    return [f.mdMid - halb, f.mdMid + f.mdShift - halb];
  });

  /** Fehlerschlüssel der Modem-Felder (wie `validate_modem`) oder `null`. */
  function modemFehler(): string | null {
    if (!ganz(f.mdBaud) || f.mdBaud < MODEM_BAUD_MIN || f.mdBaud > MODEM_BAUD_MAX) return "po_md_err_baud";
    if (f.mdMode === "fsk" && f.mdBaud > FSK_BAUD_MAX) return "po_md_err_fsk_baud";
    if (f.mdMode === "afsk" && (!toene || toene[0] < TON_MIN || toene[1] > TON_MAX)) return "po_md_err_tones";
    return null;
  }

  /** Gleiches Modem im Sinn des Empfangs: Verfahren, Baud und Töne bzw. Scrambler. */
  function gleichesModem(a: ModemSettings, b: ModemSettings): boolean {
    if (a.mode !== b.mode || a.baud !== b.baud) return false;
    return a.mode === "afsk"
      ? a.afsk_mid_hz === b.afsk_mid_hz && a.afsk_shift_hz === b.afsk_shift_hz
      : a.scrambler === b.scrambler;
  }

  /**
   * Anderer eingeschalteter Port auf dem Kanal mit Grundport `base`, der dasselbe Modem hat.
   * Wie in der Engine läuft ein Kanal nur bei eingeschaltetem Grundport.
   */
  function gleichesModemImKanal(base: number | null): PortSettings | undefined {
    const b = base === null ? undefined : liste.find((p) => p.id === base);
    if (!b || b.kind.type !== "soundcard" || (b.id !== bearbeite && !portOn(b))) return undefined;
    const eigen = modemAusFormular();
    return andere().find(
      (p) =>
        tonBasis(p) === base &&
        (p.kind.type === "soundcard" || p.kind.type === "soundcard_modem") &&
        gleichesModem(modemOf(p.kind.modem), eigen),
    );
  }

  /** Serielle Schnittstelle bzw. HID-Gerät der PTT eines Ports (Soundkarte, externes Modem); sonst `null`. */
  function pttGeraetVon(p: PortSettings): string | null {
    const k = p.kind;
    return (k.type === "soundcard" || k.type === "external_modem") && k.ptt !== "none" ? k.ptt_device : null;
  }

  /** Belegt `p` die Schnittstelle `d` (KISS seriell oder PTT)? */
  function belegtGeraet(p: PortSettings, d: string): boolean {
    const g = p.kind.type === "kiss_serial" ? p.kind.device : pttGeraetVon(p);
    return g !== null && geraetNorm(g) === geraetNorm(d);
  }

  /** PTT-Felder prüfen (Soundkarte und externes Modem). */
  function pttFehler(): { key: string; vars?: Record<string, string> } | null {
    if (f.scPtt === "none") return null;
    const pd = f.pttDevice.trim();
    if (!pd) return { key: "po_sc_err_ptt_device" };
    if (f.scPtt === "civ") {
      if (!/^[0-9a-f]{2}$/i.test(f.civAddr.trim())) return { key: "po_sc_err_civ_addr" };
      if (!ganz(f.civBaud) || f.civBaud < 1) return { key: "po_err_baud" };
    }
    const belegt = andere().find((p) => belegtGeraet(p, pd));
    return belegt ? { key: "po_sc_err_dup_ptt", vars: { device: pd, name: belegt.name } } : null;
  }

  const zeitOk = (n: number | null): boolean => ganz(n) && n >= 0 && n <= TNC_ZEIT_MAX;

  /** Liefert den Schlüssel (und Werte) der ersten Fehlermeldung oder `null`. */
  function pruefen(): { key: string; vars?: Record<string, string> } | null {
    if (!f.name.trim()) return { key: "po_err_name" };
    // Ein Grundport bleibt Soundkarte, solange weitere Modems an ihm hängen.
    const nutzer = f.kind === "soundcard" ? undefined : modemVon(bearbeite);
    if (nutzer) return { key: "po_md_err_base_used", vars: { name: nutzer.name } };
    if (f.kind === "axudp") {
      if (!f.host.trim()) return { key: "po_err_host" };
      // Der AXUDP-Transport bindet einen IPv4-Socket.
      if (/^\[.*\]$/.test(f.host.trim()) || f.host.includes(":")) return { key: "po_err_host_ipv4" };
      if (!hostOk(f.host.trim())) return { key: "po_err_host_invalid" };
      if (!portOk(f.remote)) return { key: "po_err_remote" };
      if (!portOk(f.local)) return { key: "po_err_local" };
      const doppelt = andere().find((p) => p.kind.type === "axudp" && p.kind.local_port === f.local);
      if (doppelt) return { key: "po_err_dup_local", vars: { port: String(f.local), name: doppelt.name } };
    } else if (f.kind === "kiss_tcp") {
      const h = ohneKlammern(f.tcpHost);
      if (!h) return { key: "po_err_host" };
      if (!hostOk(h)) return { key: "po_err_host_invalid" };
      if (!portOk(f.tcpPort)) return { key: "po_err_tcp_port" };
      if (!kanalOk(f.channel)) return { key: "po_err_channel" };
      const doppelt = andere().find(
        (p) =>
          p.kind.type === "kiss_tcp" &&
          hostNorm(p.kind.host) === hostNorm(h) &&
          p.kind.port === f.tcpPort &&
          p.kind.channel === f.channel,
      );
      if (doppelt)
        return {
          key: "po_err_dup_tcp",
          vars: { host: h, port: String(f.tcpPort), channel: String(f.channel), name: doppelt.name },
        };
    } else if (f.kind === "kiss_serial") {
      const d = f.device.trim();
      if (!d) return { key: "po_err_device" };
      if (!ganz(f.baud) || f.baud < 1) return { key: "po_err_baud" };
      if (!kanalOk(f.channel)) return { key: "po_err_channel" };
      if (f.init === "custom" && zeilen(f.initLines).length === 0) return { key: "po_err_init_lines" };
      const doppelt = andere().find((p) => belegtGeraet(p, d));
      if (doppelt) return { key: "po_err_dup_device", vars: { device: d, name: doppelt.name } };
    }
    if (f.kind === "soundcard") {
      const ein = f.scInput.trim();
      if (!ein) return { key: "po_sc_err_input" };
      if (!f.scOutput.trim()) return { key: "po_sc_err_output" };
      if (!ganz(f.scLevel) || f.scLevel < 0 || f.scLevel > 100) return { key: "po_sc_err_level" };
      const gleicherEingang = andere().find(
        (p) => p.kind.type === "soundcard" && p.kind.input_device.trim().toLowerCase() === ein.toLowerCase(),
      );
      if (gleicherEingang) return { key: "po_sc_err_dup_input", vars: { device: ein, name: gleicherEingang.name } };
      const aus = f.scOutput.trim();
      const gleicherAusgang = andere().find(
        (p) => p.kind.type === "soundcard" && p.kind.output_device.trim().toLowerCase() === aus.toLowerCase(),
      );
      if (gleicherAusgang) return { key: "po_sc_err_dup_output", vars: { device: aus, name: gleicherAusgang.name } };
      const ptt = pttFehler();
      if (ptt) return ptt;
    }
    if (f.kind === "external_modem") {
      const h = ohneKlammern(f.emHost);
      if (!h) return { key: "po_err_host" };
      if (!hostOk(h)) return { key: "po_err_host_invalid" };
      // Der Datenport ist der nächste.
      if (!ganz(f.emPort) || f.emPort < 1 || f.emPort > 65534) return { key: "po_em_err_port" };
      if (f.emModem === "ardop" && !versucheOk(f.emAttempts))
        return { key: "po_em_err_attempts" };
      const port = f.emPort;
      const doppelt = andere().find(
        (p) => p.kind.type === "external_modem" && hostNorm(p.kind.host) === hostNorm(h) && Math.abs(p.kind.port - port) <= 1,
      );
      if (doppelt) return { key: "po_em_err_dup", vars: { host: h, port: String(port), name: doppelt.name } };
      const ptt = pttFehler();
      if (ptt) return ptt;
    }
    if (f.kind === "soundcard_modem") {
      if (f.base === null || !grundports.some((p) => p.id === f.base)) return { key: "po_md_err_base" };
      if (!ganz(f.scLevel) || f.scLevel < 0 || f.scLevel > 100) return { key: "po_sc_err_level" };
    }
    if (istTon(f.kind)) {
      const mf = modemFehler();
      if (mf) return { key: mf };
      const gleich = gleichesModemImKanal(f.kind === "soundcard" ? bearbeite : f.base);
      if (gleich) return { key: "po_md_err_dup", vars: { name: gleich.name } };
    }
    if (f.kind === "soundcard_modem") {
      // Persistenz und Slottime sind ausgeblendet (gelten vom Grundport) und werden nicht gespeichert.
      if (!zeitOk(f.txdelay) || !zeitOk(f.txtail)) return { key: "po_err_tnc" };
    } else if (f.kind !== "axudp" && f.kind !== "external_modem" && tncAktiv) {
      if (!zeitOk(f.txdelay) || !zeitOk(f.slottime) || !zeitOk(f.txtail)) return { key: "po_err_tnc" };
      if (!ganz(f.persist) || f.persist < 0 || f.persist > 255) return { key: "po_err_tnc" };
    }
    if (!ganz(f.paclen) || f.paclen < 1 || f.paclen > 256) return { key: "po_err_paclen" };
    // Externes Modem: Die übrigen AX.25-Werte gelten dort nicht und sind ausgeblendet.
    if (f.kind === "external_modem") return null;
    if (!ganz(f.maxframe) || f.maxframe < 1 || f.maxframe > 7) return { key: "po_err_maxframe" };
    if (!ganz(f.n2) || f.n2 < 1) return { key: "po_err_n2" };
    if (
      !ganz(f.t1) ||
      !ganz(f.t1min) ||
      !ganz(f.t1max) ||
      f.t1min < 1000 ||
      f.t1max > 30000 ||
      f.t1 < f.t1min ||
      f.t1 > f.t1max
    )
      return { key: "po_err_t1" };
    if (!ganz(f.t3) || f.t3 < 10000) return { key: "po_err_t3" };
    return null;
  }

  function zuruecksetzen(): void {
    bearbeite = null;
    f = leer();
    fehler = "";
    erweitert = false;
    warnFuer = null;
  }

  // Setzt nur die AX.25-Parameter zurück; die Funk-Datenrate steht im Hauptteil des Formulars.
  function standardwerte(): void {
    f.paclen = STANDARD.paclen;
    f.maxframe = STANDARD.maxframe;
    f.n2 = STANDARD.n2;
    f.t1 = STANDARD.t1_init_ms;
    f.t1min = STANDARD.t1_min_ms;
    f.t1max = STANDARD.t1_max_ms;
    f.t3 = STANDARD.t3_ms;
    if (mitKanalzugriff && tncAktiv) {
      f.persist = TNC_STANDARD.persist;
      f.slottime = TNC_STANDARD.slottime_ms;
    }
  }

  /** AX.25-Parameter weichen von den Voreinstellungen ab (ohne Funk-Datenrate). */
  function abweichend(l: LinkParams): boolean {
    return (["paclen", "maxframe", "n2", "t1_init_ms", "t1_min_ms", "t1_max_ms", "t3_ms"] as const).some(
      (k) => l[k] !== STANDARD[k],
    );
  }

  /** TNC-Parameter aus dem Formular; ausgegraute Werte bleiben gespeichert. */
  function tncAusFormular(): TncSettings {
    return {
      use_device: istTon(f.kind) ? false : f.tncDevice,
      txdelay_ms: f.txdelay as number,
      persist: f.persist as number,
      slottime_ms: f.slottime as number,
      txtail_ms: f.txtail as number,
      full_duplex: f.duplex,
    };
  }

  /** CI-V-Adresse aus dem Hex-Feld; `00` ist gültig (nur Unlesbares ergibt die Vorgabe). */
  function civAdresse(text: string): number {
    const v = parseInt(text.trim(), 16);
    return Number.isNaN(v) ? CIV_STANDARD.address : v;
  }

  const versucheOk = (n: number | null): boolean => ganz(n) && n >= EM_VERSUCHE_MIN && n <= EM_VERSUCHE_MAX;

  function artAusFormular(): PortKind {
    if (f.kind === "axudp")
      return {
        type: "axudp",
        remote_host: f.host.trim(),
        remote_port: f.remote as number,
        local_port: f.local as number,
        keepalive: f.keepalive,
      };
    if (f.kind === "kiss_tcp")
      return {
        type: "kiss_tcp",
        host: ohneKlammern(f.tcpHost),
        port: f.tcpPort as number,
        channel: f.channel as number,
        tnc: tncAusFormular(),
      };
    if (f.kind === "soundcard")
      return {
        type: "soundcard",
        input_device: f.scInput.trim(),
        output_device: f.scOutput.trim(),
        channel: f.scChannel,
        modem: modemAusFormular(),
        tx_level: f.scLevel,
        ptt: f.scPtt,
        ptt_device: f.scPtt === "none" ? "" : f.pttDevice.trim(),
        civ_address: civAdresse(f.civAddr),
        civ_baud: f.civBaud,
        ptt_gpio: f.pttGpio,
        tnc: tncAusFormular(),
      };
    if (f.kind === "external_modem")
      return {
        type: "external_modem",
        modem: f.emModem,
        host: ohneKlammern(f.emHost),
        port: f.emPort as number,
        bandwidth: f.emBandwidth,
        // Nur ARDOP kennt Versuche; ein ausgeblendeter ungültiger Wert wird nicht gespeichert.
        attempts: versucheOk(f.emAttempts) ? (f.emAttempts as number) : EM_VERSUCHE,
        listen: f.emListen,
        ptt: f.scPtt,
        ptt_device: f.scPtt === "none" ? "" : f.pttDevice.trim(),
        civ_address: civAdresse(f.civAddr),
        civ_baud: f.civBaud,
        ptt_gpio: f.pttGpio,
        program: f.emProgram.trim(),
        args: f.emArgs.trim(),
      };
    if (f.kind === "soundcard_modem")
      return {
        type: "soundcard_modem",
        base: f.base as number,
        modem: modemAusFormular(),
        tx_level: f.scLevel,
        txdelay_ms: f.txdelay as number,
        txtail_ms: f.txtail as number,
      };
    const eigene = f.init === "custom";
    return {
      type: "kiss_serial",
      device: f.device.trim(),
      baud: f.baud,
      channel: f.channel as number,
      init: f.init,
      init_lines: eigene ? zeilen(f.initLines) : [],
      exit_kiss: eigene || f.init === "the_firmware" ? f.exitKiss : false,
      data_band: mitBand(f.init) ? f.dataBand : 0,
      tnc: tncAusFormular(),
    };
  }

  /** KISS-Port gibt eigene TNC-Parameter auf: Gesendete Werte nimmt nur ein Neustart zurück. */
  function zurueckAnsGeraet(alt: PortSettings, neu: PortSettings): boolean {
    const eigene = (p: PortSettings): boolean =>
      (p.kind.type === "kiss_tcp" || p.kind.type === "kiss_serial") && p.kind.tnc?.use_device === false;
    return eigene(alt) && !eigene(neu);
  }

  /** Modem in fester Reihenfolge (alte Form `"afsk1200"` gleich der Vorgabe). */
  function modemSchluessel(m: ModemSettings | "afsk1200" | undefined): unknown[] {
    const x = modemOf(m);
    return [x.mode, x.baud, x.afsk_mid_hz, x.afsk_shift_hz, x.scrambler, x.fx25];
  }

  /**
   * Was beim Ändern den Port neu startet (wie `same_port_transport()` der Engine): Gerät, PTT, Modem und
   * Adresse, bei seriell auch die Funk-Datenrate (Kenwood-Befehl `HB` bzw. SetHardware). TNC-Parameter,
   * Sendepegel und Link-Parameter übernimmt der laufende Port (siehe aber `zurueckAnsGeraet`).
   * Bei Soundkarte und weiterem Modem startet die Engine den ganzen Kanal neu (siehe `channelPorts`).
   * Feste Reihenfolge, damit der Vergleich nicht von der Schlüsselfolge des JSON abhängt.
   */
  function neustartSchluessel(p: PortSettings): string {
    const k = p.kind;
    if (k.type === "axudp") return JSON.stringify([k.type, k.remote_host, k.remote_port, k.local_port, k.keepalive !== false]);
    if (k.type === "kiss_tcp") return JSON.stringify([k.type, k.host.trim(), k.port, k.channel]);
    if (k.type === "soundcard")
      return JSON.stringify([
        k.type,
        k.input_device.trim(),
        k.output_device.trim(),
        k.channel,
        modemSchluessel(k.modem),
        k.ptt,
        k.ptt_device.trim(),
        k.civ_address,
        k.civ_baud,
        k.ptt_gpio ?? GPIO_STANDARD,
      ]);
    // Wie die Engine: die ganze Modem-Konfiguration samt Name.
    if (k.type === "external_modem")
      return JSON.stringify([
        k.type,
        p.name,
        k.modem,
        k.host.trim(),
        k.port,
        k.bandwidth,
        k.attempts,
        k.listen,
        k.ptt,
        k.ptt_device.trim(),
        k.civ_address,
        k.civ_baud,
        k.ptt_gpio,
        k.program.trim(),
        k.args,
      ]);
    if (k.type === "soundcard_modem")
      return JSON.stringify([k.type, k.base, modemSchluessel(k.modem)]);
    return JSON.stringify([
      k.type,
      k.device.trim(),
      k.baud,
      k.channel,
      k.init,
      k.init_lines,
      k.exit_kiss,
      k.data_band ?? 0,
      p.link.radio_baud,
    ]);
  }

  async function speichern(e: Event): Promise<void> {
    e.preventDefault();
    const err = pruefen();
    if (err) {
      fehler = fill($t(err.key), err.vars);
      return;
    }
    fehler = "";
    const ziel = bearbeite;
    const neueId = freieId();
    const alterEintrag = ziel === null ? undefined : liste.find((p) => p.id === ziel);
    const eintrag: PortSettings = {
      id: ziel ?? neueId,
      name: f.name.trim(),
      // Bearbeiten ändert den Schalter „aktiv“ nicht; neue Ports sind an.
      enabled: alterEintrag ? portOn(alterEintrag) : true,
      kind: artAusFormular(),
      link: {
        // Externes Modem: nur Paclen zählt, der Rest bleibt auf den Voreinstellungen.
        ...(f.kind === "external_modem"
          ? STANDARD
          : {
              maxframe: f.maxframe as number,
              n2: f.n2 as number,
              t1_init_ms: f.t1 as number,
              t1_min_ms: f.t1min as number,
              t1_max_ms: f.t1max as number,
              t3_ms: f.t3 as number,
            }),
        paclen: f.paclen as number,
        // Bei der Soundkarte ausgeblendet: die Baud des Modems (das Backend setzt sie ebenso),
        // keinen alten Wert (z. B. 9600 eines früheren KISS-Ports) behalten.
        radio_baud: istTon(f.kind) ? (f.mdBaud as number) : f.radioBaud,
      },
      tx_charset: f.charset,
    };
    // Änderungen an der Anbindung starten den Port neu und trennen offene Verbindungen;
    // alles andere gilt sofort ohne Neustart, auch für offene Verbindungen. Ein neues
    // weiteres Modem startet den Kanal seines Grundports neu.
    const alt = alterEintrag;
    const schluessel = neustartSchluessel(eintrag);
    const neustart = alt ? neustartSchluessel(alt) !== schluessel || zurueckAnsGeraet(alt, eintrag) : eintrag.kind.type === "soundcard_modem";
    const n = neustart ? offeneBei(alt, eintrag) : 0;
    if (n > 0 && warnFuer !== schluessel) {
      warnFuer = schluessel;
      warnAnzahl = n;
      warnKanal = kanalBei(alt, eintrag);
      return;
    }
    warnFuer = null;
    const ok = await changeSettings(
      (s) => {
        const n = {
          ...s,
          ports: ziel === null ? [...s.ports, eintrag] : s.ports.map((p) => (p.id === ziel ? eintrag : p)),
        };
        // Ein neuer Port gehört zunächst nur zum Standard-Rufzeichen.
        return ziel === null ? addPortToDefault(n, eintrag.id) : n;
      },
      // Meldungen der Prüfung im Backend erscheinen wie die des Formulars.
      { onError: (m) => (fehler = m) },
    );
    if (ok) zuruecksetzen();
  }

  async function bearbeiten(p: PortSettings): Promise<void> {
    loeschen = null;
    warnFuer = null;
    bearbeite = p.id;
    fehler = "";
    const g = leer();
    const k = p.kind;
    const tnc = k.type === "axudp" || k.type === "soundcard_modem" || k.type === "external_modem" ? undefined : k.tnc;
    f = {
      ...g,
      kind: k.type,
      name: p.name,
      ...(k.type === "axudp" ? { host: k.remote_host, remote: k.remote_port, local: k.local_port, keepalive: k.keepalive !== false } : {}),
      ...(k.type === "kiss_tcp" ? { tcpHost: k.host, tcpPort: k.port, channel: k.channel } : {}),
      ...(k.type === "kiss_serial"
        ? {
            device: k.device,
            baud: k.baud,
            channel: k.channel,
            init: k.init,
            initLines: k.init_lines.join("\n"),
            exitKiss: k.exit_kiss,
            dataBand: k.data_band ?? 0,
          }
        : {}),
      ...(k.type === "soundcard" || k.type === "soundcard_modem" ? modemFormular(k.modem) : {}),
      ...(k.type === "soundcard_modem"
        ? { base: k.base, scLevel: k.tx_level, txdelay: k.txdelay_ms, txtail: k.txtail_ms }
        : {}),
      ...(k.type === "soundcard"
        ? {
            scInput: k.input_device,
            scOutput: k.output_device,
            scChannel: k.channel,
            scLevel: k.tx_level,
            scPtt: k.ptt,
            pttDevice: k.ptt_device,
            civAddr: hex2(k.civ_address),
            civBaud: k.civ_baud,
            pttGpio: k.ptt_gpio ?? GPIO_STANDARD,
          }
        : {}),
      ...(k.type === "external_modem"
        ? {
            emModem: k.modem,
            emHost: k.host,
            emPort: k.port,
            emBandwidth: k.bandwidth,
            emAttempts: k.attempts,
            emListen: k.listen,
            emProgram: k.program,
            emArgs: k.args,
            scPtt: k.ptt,
            pttDevice: k.ptt_device,
            civAddr: hex2(k.civ_address),
            civBaud: k.civ_baud,
            pttGpio: k.ptt_gpio ?? GPIO_STANDARD,
          }
        : {}),
      ...(tnc
        ? {
            tncDevice: tnc.use_device,
            txdelay: tnc.txdelay_ms,
            persist: tnc.persist,
            slottime: tnc.slottime_ms,
            txtail: tnc.txtail_ms,
            duplex: tnc.full_duplex,
          }
        : {}),
      radioBaud: p.link.radio_baud ?? STANDARD.radio_baud,
      charset: p.tx_charset,
      paclen: p.link.paclen,
      maxframe: p.link.maxframe,
      n2: p.link.n2,
      t1: p.link.t1_init_ms,
      t1min: p.link.t1_min_ms,
      t1max: p.link.t1_max_ms,
      t3: p.link.t3_ms,
    };
    erweitert =
      abweichend(p.link) ||
      (mitKanalzugriff && tncAktiv && (f.persist !== TNC_STANDARD.persist || f.slottime !== TNC_STANDARD.slottime_ms));
    await tick();
    formular?.scrollIntoView?.({ block: "nearest" });
  }

  async function entfernen(id: number): Promise<void> {
    // Erster Klick fragt nach, zweiter löscht. Ein Grundport mit weiteren Modems bleibt
    // (der Hinweis nennt das Modem).
    kanalFrage = null;
    if (loeschen !== id || modemVon(id)) {
      loeschen = id;
      return;
    }
    loeschen = null;
    // Die Kennung verschwindet auch aus allen Unterkonfigurationen (kein Verweis ins Leere).
    const ok = await changeSettings((s) => ({
      ...s,
      ports: s.ports.filter((p) => p.id !== id),
      calls: (s.calls ?? []).map((c) => ({
        ...c,
        profiles: c.profiles.map((p) => ({ ...p, ports: p.ports.filter((x) => x !== id) })),
      })),
    }));
    if (ok && bearbeite === id) zuruecksetzen();
  }

  /**
   * Rückfrage in der Portliste: Schalter „aktiv“ bzw. „Erneut versuchen“ starten bei Soundkarte und
   * weiterem Modem den ganzen Kanal neu. Sind dort Verbindungen offen, wird erst nachgefragt.
   */
  let kanalFrage = $state<{ id: number; aktion: "toggle" | "retry"; an: boolean } | null>(null);

  /** Offene Verbindungen, die ein Neustart des Soundkanals von `p` trennt (0 bei anderen Port-Arten). */
  const kanalOffen = (p: PortSettings): number => (kanalBei(p) ? offeneBei(p) : 0);

  /** Schalter „aktiv“ der Portliste: speichert sofort (Engine öffnet bzw. schließt den Port). */
  function aktivSetzen(p: PortSettings, an: boolean, el: HTMLInputElement): void {
    if (kanalOffen(p) > 0) {
      // Schalter bleibt, bis die Rückfrage bestätigt ist.
      el.checked = portOn(p);
      loeschen = null;
      kanalFrage = { id: p.id, aktion: "toggle", an };
      return;
    }
    kanalFrage = null;
    aktivSpeichern(p.id, an);
  }

  function aktivSpeichern(id: number, an: boolean): void {
    void changeSettings((s) => ({ ...s, ports: s.ports.map((p) => (p.id === id ? { ...p, enabled: an } : p)) }));
  }

  /** „Erneut versuchen“: fragt auf einem Soundkanal mit offenen Verbindungen erst nach. */
  function erneutVersuchen(p: PortSettings): void {
    if (kanalOffen(p) > 0) {
      loeschen = null;
      kanalFrage = { id: p.id, aktion: "retry", an: portOn(p) };
      return;
    }
    kanalFrage = null;
    retryPort(p.id).catch((e) => lastError.set(errText(e)));
  }

  function kanalBestaetigen(): void {
    const f = kanalFrage;
    kanalFrage = null;
    if (!f) return;
    if (f.aktion === "toggle") aktivSpeichern(f.id, f.an);
    else retryPort(f.id).catch((e) => lastError.set(errText(e)));
  }

  /** Liest die seriellen Schnittstellen (neu) ein; Fehler ergeben eine leere Liste. */
  async function einlesen(): Promise<void> {
    liestEin = true;
    try {
      geraete = await serialPorts();
    } catch {
      geraete = [];
    } finally {
      liestEin = false;
    }
  }

  /** Liest die Tongeräte (neu) ein; Fehler ergeben leere Listen. */
  async function tonEinlesen(): Promise<void> {
    liestTonEin = true;
    try {
      ton = await audioDevices();
    } catch {
      ton = { inputs: [], outputs: [] };
    } finally {
      liestTonEin = false;
    }
  }

  /**
   * Liest die CM108-Geräte (neu) ein; Fehler ergeben eine leere Liste. Ist noch keins gewählt
   * und genau eins vorhanden, wird es vorgewählt.
   */
  async function hidEinlesen(): Promise<void> {
    liestHidEin = true;
    try {
      hid = await cm108Devices();
    } catch {
      hid = [];
    } finally {
      liestHidEin = false;
    }
    if ((f.kind === "soundcard" || f.kind === "external_modem") && f.scPtt === "cm108" && !f.pttDevice.trim() && hid.length === 1) f.pttDevice = hid[0].id;
  }

  /** Neue PTT-Art; beim Wechsel zwischen serieller Schnittstelle und CM108 passt das Gerät nicht mehr. */
  function pttWaehlen(k: PttKind): void {
    if ((k === "cm108") !== (f.scPtt === "cm108")) f.pttDevice = "";
    f.scPtt = k;
    if (k === "cm108") {
      if (hid === null) {
        if (!liestHidEin) void hidEinlesen();
      } else if (!f.pttDevice.trim() && hid.length === 1) f.pttDevice = hid[0].id;
    }
  }

  // Beim ersten Wechsel auf „KISS seriell“ bzw. „Soundkarte“ die Schnittstellen (und Tongeräte) einlesen.
  $effect(() => {
    if (f.kind !== "kiss_serial" && f.kind !== "soundcard" && f.kind !== "external_modem") return;
    const karte = f.kind === "soundcard";
    const mitPtt = karte || f.kind === "external_modem";
    untrack(() => {
      if (geraete === null && !liestEin) void einlesen();
      if (karte && ton === null && !liestTonEin) void tonEinlesen();
      if (mitPtt && f.scPtt === "cm108" && hid === null && !liestHidEin) void hidEinlesen();
    });
  });

  /** Takt, in dem das offene Formular auf an- und abgesteckte Geräte achtet. */
  const GERAETE_TAKT_MS = 2000;
  let kennung: string | null = null;
  let nachlesen = false;
  let prueft = false;

  /** Schon gezeigte Gerätelisten erneuern. */
  function geraeteErneuern(): void {
    if (geraete !== null && !liestEin) void einlesen();
    if (ton !== null && !liestTonEin) void tonEinlesen();
    if (hid !== null && !liestHidEin) void hidEinlesen();
  }

  async function geraetePruefen(): Promise<void> {
    if (prueft || document.hidden) return;
    prueft = true;
    try {
      const neu = await deviceFingerprint();
      const anders = kennung !== null && neu !== kennung;
      kennung = neu;
      // Nach einer Änderung einen Takt später noch einmal: Treiber und Zugriffsrechte
      // (Linux: udev) sind oft erst kurz nach dem Anstecken so weit.
      if (anders || nachlesen) geraeteErneuern();
      nachlesen = anders;
    } catch {
      // Ohne Kennung bleibt „Neu einlesen“.
    } finally {
      prueft = false;
    }
  }

  // Nur solange eine Anschlussart mit Geräteliste offen ist; beim Zurückwechseln sofort prüfen.
  let mitGeraeten = $derived(f.kind === "kiss_serial" || f.kind === "soundcard" || f.kind === "external_modem");
  $effect(() => {
    if (!mitGeraeten) return;
    untrack(() => void geraetePruefen());
    const h = setInterval(() => void geraetePruefen(), GERAETE_TAKT_MS);
    return () => clearInterval(h);
  });

  /** Einträge einer Geräteliste; der gespeicherte Wert bleibt wählbar, auch wenn das Gerät fehlt. */
  function mitAktuellem(liste: string[] | undefined, aktuell: string): { name: string; fehlt: boolean }[] {
    const l = (liste ?? []).map((name) => ({ name, fehlt: false }));
    const a = aktuell.trim();
    return a && !l.some((x) => x.name === a) ? [...l, { name: a, fehlt: true }] : l;
  }
  let eingaenge = $derived(mitAktuellem(ton?.inputs, f.scInput));
  let ausgaenge = $derived(mitAktuellem(ton?.outputs, f.scOutput));
  let pttGeraete = $derived(
    mitAktuellem(
      geraete?.map((g) => g.name),
      f.pttDevice,
    ),
  );
  /** CM108-Geräte der Auswahl; ein gespeichertes, nicht gefundenes bleibt wählbar. */
  let hidGeraete = $derived.by(() => {
    const l = (hid ?? []).map((g) => ({ id: g.id, name: g.name, fehlt: false }));
    const a = f.pttDevice.trim();
    return a && !l.some((g) => g.id === a) ? [...l, { id: a, name: "", fehlt: true }] : l;
  });

  /**
   * Pegelanzeige nur bei eingeschaltetem, bereitem Soundkarten-Port; sonst der Hinweis.
   * Das weitere Modem zeigt den Eingang seines Grundports.
   */
  let pegelPort = $derived.by(() => {
    const id = f.kind === "soundcard_modem" ? f.base : f.kind === "soundcard" ? bearbeite : null;
    const p = id === null ? undefined : liste.find((x) => x.id === id);
    return p && p.kind.type === "soundcard" && portOn(p) && $portStatus[p.id] === "Up" ? p.id : null;
  });
  let pegel = $derived(pegelPort === null ? undefined : $portAudio[pegelPort]);

  /** Eintrag der Auswahlliste, der zur Eingabe passt (sonst „auswählen“). */
  let gewaehlt = $derived(geraete?.find((g) => g.name === f.device.trim())?.name ?? "");

  /** Baudraten der Auswahl; ein gespeicherter, ungewöhnlicher Wert bleibt wählbar. */
  /** Häkchen „Rufzeichen auf diesem Port“: dieselbe Zuordnung wie auf der Stationsseite. */
  function zuordnen(profileId: number, portId: number, an: boolean): void {
    void changeSettings((s) => setPortAssigned(s, profileId, portId, an));
  }

  let baudListe = $derived(BAUDRATEN.includes(f.baud) ? BAUDRATEN : [...BAUDRATEN, f.baud].sort((a, b) => a - b));

  /** Argumente wie `expand_args` im Transport: Leerraum trennt, `"…"` hält zusammen, `{port}` = Befehlsport. */
  function argumente(args: string, port: string): string[] {
    const out: string[] = [];
    let akt: string | null = null;
    let quote = false;
    for (const c of args) {
      if (c === '"') {
        quote = !quote;
        akt ??= "";
      } else if (/\s/.test(c) && !quote) {
        if (akt !== null) out.push(akt);
        akt = null;
      } else akt = (akt ?? "") + c;
    }
    if (akt !== null) out.push(akt);
    return out.map((a) => a.replaceAll("{port}", port));
  }

  /** Die Befehlszeile, die hamterm startet (leer: kein Programm); Teile mit Leerraum in Anführungszeichen. */
  let befehlszeile = $derived.by(() => {
    // Anführungszeichen um den ganzen Programmpfad entfallen beim Start.
    const p = f.emProgram.trim();
    const programm = p.length > 1 && p.startsWith('"') && p.endsWith('"') ? p.slice(1, -1).trim() : p;
    if (!programm) return "";
    return [programm, ...argumente(f.emArgs.trim(), String(f.emPort ?? ""))]
      .map((a) => (a === "" || /\s/.test(a) ? `"${a}"` : a))
      .join(" ");
  });

  // Text unter dem Namen in der Portliste.
  function zielText(p: PortSettings): string {
    const k = p.kind;
    if (k.type === "axudp")
      return fill($t("po_target"), { host: k.remote_host, port: String(k.remote_port), local: String(k.local_port) });
    if (k.type === "kiss_tcp")
      return fill($t("po_target_tcp"), { host: k.host, port: String(k.port), channel: String(k.channel) });
    if (k.type === "soundcard")
      return fill($t("po_target_soundcard"), { input: k.input_device, output: k.output_device, modem: modemText(k.modem) });
    if (k.type === "external_modem")
      return k.modem === "vara_fm" ? portAddress(k) : `${portAddress(k)} · ${k.bandwidth} Hz`;
    if (k.type === "soundcard_modem")
      return fill($t("po_target_soundcard_modem"), {
        base: liste.find((q) => q.id === k.base)?.name ?? String(k.base),
        modem: modemText(k.modem),
      });
    return fill($t("po_target_serial"), { device: k.device, baud: String(k.baud), channel: String(k.channel) });
  }

  const farbe = (v: string): string => `color:var(${v});background:color-mix(in srgb,var(${v}) 13%,transparent)`;
</script>

<div class="panel-h">
  <h2 class="page-h">{$t("set_ports")}</h2>
  <p>{$t("po_desc")}</p>
</div>

{#each liste as p (p.id)}
  {@const st = portOn(p) ? $portStatus[p.id] : "Off"}
  {@const grundAus = modemOffReason(p, liste, $t)}
  <div class="portcard" class:is-off={!portOn(p)} data-kind={p.kind.type}>
    <span class="pi"><Icon name={p.kind.type === "kiss_serial" || istTon(p.kind.type) ? "plug" : "net"} /></span>
    <b
      >{p.name}
      <span class="chip" data-kind-tag>{$t("po_tag_" + kindKey(p.kind.type))}</span>
      {#if st === "Up" && rxQuiet(p.kind, st, $lastRx[p.id], $clock)}<span
          class="chip"
          data-status
          data-quiet
          style={farbe("--ok")}
          title={$t("port_no_rx_long")}>{$t("port_up_quiet")}</span
        >{:else if st === "Up"}<span
          class="chip"
          data-status
          style={farbe("--ok")}
          title={$lastRx[p.id] !== undefined ? fill($t("port_last_rx"), { ago: agoText($clock - $lastRx[p.id]) }) : undefined}
          >{$t("port_up")}</span
        >{:else if st === "Off" || grundAus}<span class="chip" data-status style={farbe("--muted")}
          >{grundAus ? `${$t("port_off")} – ${grundAus}` : $t("port_off")}</span
        >{:else if st}<span
          class="chip"
          data-status
          style={farbe(portReconnecting(st) ? "--warn" : "--err")}
          title={portDetail(st, $t)}>{portLabel(st, $t)}</span
        >{/if}</b
    >
    <span class="pact">
      <label class="act-switch" title={$t("po_active_title")}
        ><span>{$t("po_active")}</span><span class="switch"
          ><input
            type="checkbox"
            data-active={p.id}
            checked={portOn(p)}
            aria-label={`${p.name}: ${$t("po_active")}`}
            onchange={(e) => aktivSetzen(p, e.currentTarget.checked, e.currentTarget)}
          /><span></span></span
        ></label
      >
      <!-- Getrennte KISS-Ports verbinden sich selbst neu; „Erneut versuchen“ nur bei Ausfall. -->
      {#if portFailed(st) && st}<button
          type="button"
          class="btn sm"
          data-retry={p.id}
          title={portDetail(st, $t)}
          onclick={() => erneutVersuchen(p)}>{$t("port_retry")}</button
        >{/if}
      <button type="button" class="btn sm" data-edit={p.id} onclick={() => bearbeiten(p)}>{$t("po_edit")}</button>
      <button
        type="button"
        class="btn sm danger"
        data-delete={p.id}
        onclick={() => entfernen(p.id)}
        onblur={() => (loeschen = null)}>{loeschen === p.id && !modemVon(p.id) ? $t("po_delete_confirm") : $t("po_delete")}</button
      >
    </span>
    {#if loeschen === p.id && modemVon(p.id)}<p class="form-error" role="alert" data-base-of={p.id} style="grid-column:1/-1">
        {fill($t("po_md_err_base_used"), { name: modemVon(p.id)?.name ?? "" })}
      </p>
    {:else if loeschen === p.id && offeneBei(p) > 0}<p class="form-error" role="alert" style="grid-column:1/-1">{warnText(offeneBei(p), kanalBei(p))}</p>
    {:else if kanalFrage?.id === p.id && kanalOffen(p) > 0}<p class="form-error" role="alert" data-channel-warn={p.id} style="grid-column:1/-1">
        {warnText(kanalOffen(p), true)}
        <button type="button" class="btn sm danger" data-channel-confirm={p.id} onclick={kanalBestaetigen}>{$t("po_warn_confirm")}</button>
        <button type="button" class="btn sm" data-channel-cancel={p.id} onclick={() => (kanalFrage = null)}>{$t("cancel")}</button>
      </p>{/if}
    <small>{zielText(p)}</small>
    <fieldset class="port-calls" data-port-calls={p.id} style="grid-column:1/-1;border:0;padding:0;margin:4px 0 0">
      <legend class="note">{$t("po_calls")}</legend>
      <div style="display:flex;flex-wrap:wrap;gap:4px 16px">
        {#each allProfiles($settings) as x (x.profile.id)}
          <label style="display:inline-flex;gap:6px;align-items:center"
            ><input
              type="checkbox"
              data-assign={x.profile.id}
              checked={x.profile.ports.includes(p.id)}
              onchange={(e) => zuordnen(x.profile.id, p.id, e.currentTarget.checked)}
            /><span class="mono">{profileLabel(x.entry, x.profile)}</span></label
          >
        {/each}
      </div>
      {#if !allProfiles($settings).some((x) => x.profile.ports.includes(p.id))}<small class="note" data-no-call>{$t("port_no_call")}</small>{/if}
    </fieldset>
  </div>
{:else}
  <p class="note" style="max-width:820px">{$t("po_none")}</p>
{/each}

{#snippet modemFelder()}
  <label class="field"
    ><span>{$t("po_md_mode")}</span><select id="p-md-mode" bind:value={f.mdMode}
      >{#each MODEM_ARTEN as m (m)}<option value={m}>{$t("po_md_mode_" + m)}</option>{/each}</select
    ></label
  >
  <label class="field"
    ><span>{$t("po_md_baud")}</span><select
      id="p-md-baud"
      class="mono"
      value={f.mdBaudOther ? "other" : String(f.mdBaud)}
      onchange={(e) => baudWaehlen(e.currentTarget.value)}
      >{#each MODEM_BAUD as b (b)}<option value={String(b)}>{b}</option>{/each}<option value="other"
        >{$t("po_md_baud_other")}</option
      ></select
    ></label
  >
  {#if f.mdBaudOther}
    <label class="field"
      ><span>{$t("po_md_baud_value")}</span><input
        type="number"
        id="p-md-baud-other"
        class="mono"
        min={MODEM_BAUD_MIN}
        max={f.mdMode === "fsk" ? FSK_BAUD_MAX : MODEM_BAUD_MAX}
        bind:value={f.mdBaud}
      /></label
    >
  {/if}
  {#if f.mdMode === "afsk"}
    <label class="field"
      ><span>{$t("po_md_mid")}</span><input
        type="number"
        id="p-md-mid"
        class="mono"
        step="10"
        bind:value={f.mdMid}
        oninput={() => (f.mdToneOwn = true)}
      /></label
    >
    <label class="field"
      ><span>{$t("po_md_shift")}</span><input
        type="number"
        id="p-md-shift"
        class="mono"
        step="10"
        bind:value={f.mdShift}
        oninput={() => (f.mdToneOwn = true)}
      /></label
    >
    {#if toene}<small class="note full" id="p-md-tones"
        >{fill($t("po_md_tones"), { low: String(toene[0]), high: String(toene[1]) })}</small
      >{/if}
    {#if f.mdBaud !== 300 && f.mdBaud !== 1200}<p class="note full" id="p-md-hint-tones" role="note">
        {$t("po_md_hint_tones")}
      </p>{/if}
  {:else}
    <label class="chk full"
      ><input type="checkbox" id="p-md-scrambler" bind:checked={f.mdScrambler} /><span
        ><b>{$t("po_md_scrambler")}</b><small>{$t("po_md_scrambler_d")}</small></span
      ></label
    >
  {/if}
  <label class="field"
    ><span>{$t("po_md_fx25")}</span><select id="p-md-fx25" bind:value={f.mdFx25}
      ><option value={0}>{$t("po_md_fx25_off")}</option>{#each Object.keys(FX25_PACLEN) as n (n)}<option value={Number(n)}
          >{fill($t("po_md_fx25_on"), { n, max: String(Number(n) / 2) })}</option
        >{/each}</select
    ><small>{$t("po_md_fx25_d")}</small></label
  >
  {#if f.mdFx25 && ganz(f.paclen) && f.paclen > FX25_PACLEN[f.mdFx25]}<p class="note full" id="p-md-fx25-paclen" role="note">
      {fill($t("po_md_fx25_paclen"), { paclen: String(f.paclen), max: String(FX25_PACLEN[f.mdFx25]) })}
    </p>{/if}
{/snippet}

{#snippet sendepegel()}
  <label class="field"
    ><span>{$t("po_sc_tx_level")}: <b class="mono">{f.scLevel} %</b></span><input
      type="range"
      id="p-sc-level"
      min="0"
      max="100"
      step="1"
      bind:value={f.scLevel}
    /><small>{$t("po_sc_tx_level_hint")}</small></label
  >
{/snippet}

{#snippet pegelAnzeige()}
  <div class="field full" id="p-sc-meter">
    <span>{$t("po_sc_level")}</span>
    {#if pegelPort !== null}
      <AudioLevel level={pegel?.level ?? -100} dcd={pegel?.dcd ?? false} tx={pegel?.tx ?? false} at={pegel?.at ?? 0} />
      <small>{$t("po_sc_level_help")}</small>
    {:else}
      <small class="note" id="p-sc-level-hint">{$t("po_sc_level_hint")}</small>
    {/if}
  </div>
{/snippet}

{#snippet pttFelder()}
  <label class="field"
    ><span>{$t("po_sc_ptt")}</span><select
      id="p-sc-ptt"
      value={f.scPtt}
      onchange={(e) => pttWaehlen(e.currentTarget.value as PttKind)}
      >{#each PTT_ARTEN as k (k)}<option value={k}>{$t("po_sc_ptt_" + k)}</option>{/each}</select
    ></label
  >
  {#if f.scPtt === "cm108"}
    <div class="field">
      <span>{$t("po_sc_ptt_hid")}</span>
      <div style="display:flex;gap:6px">
        <select id="p-sc-ptt-hid" style="flex:1;min-width:0" bind:value={f.pttDevice}
          ><option value="">{hid && hid.length === 0 ? $t("po_sc_cm108_none") : $t("po_device_choose")}</option
          >{#each hidGeraete as g (g.id)}<option value={g.id}>{g.fehlt ? $t("po_sc_cm108_missing") : g.name}</option
            >{/each}</select
        ><button
          type="button"
          class="btn sm"
          id="p-rescan-hid"
          disabled={liestHidEin || liestTonEin}
          onclick={() => {
            void hidEinlesen();
            if (f.kind === "soundcard") void tonEinlesen();
          }}>{$t("po_rescan")}</button
        >
      </div>
    </div>
    <label class="field"
      ><span>{$t("po_sc_gpio")}</span><select id="p-sc-gpio" class="mono" bind:value={f.pttGpio}
        >{#each GPIOS as g (g)}<option value={g}>{g}</option>{/each}</select
      ></label
    >
    <p class="note full" id="p-hint-cm108" role="note">{$t("po_sc_cm108_hint")}</p>
  {:else if f.scPtt !== "none"}
    <div class="field">
      <span>{$t("po_sc_ptt_device")}</span>
      <div style="display:flex;gap:6px">
        <select id="p-sc-ptt-device" class="mono" style="flex:1;min-width:0" bind:value={f.pttDevice}
          ><option value="">{geraete && geraete.length === 0 ? $t("po_device_none") : $t("po_device_choose")}</option
          >{#each pttGeraete as g (g.name)}<option value={g.name}>{g.fehlt ? fill($t("po_sc_missing"), { name: g.name }) : g.name}</option
            >{/each}</select
        ><button
          type="button"
          class="btn sm"
          id="p-rescan"
          disabled={liestEin || liestTonEin}
          onclick={() => {
            void einlesen();
            if (f.kind === "soundcard") void tonEinlesen();
          }}>{$t("po_rescan")}</button
        >
      </div>
    </div>
  {/if}
  {#if f.scPtt === "civ"}
    <label class="field"
      ><span>{$t("po_sc_civ_addr")}</span><input
        type="text"
        id="p-sc-civ-addr"
        class="mono"
        maxlength="2"
        autocomplete="off"
        spellcheck="false"
        bind:value={f.civAddr}
      /></label
    >
    <label class="field"
      ><span>{$t("po_sc_civ_baud")}</span><select id="p-sc-civ-baud" class="mono" bind:value={f.civBaud}
        >{#each BAUDRATEN.includes(f.civBaud) ? BAUDRATEN : [...BAUDRATEN, f.civBaud].sort((a, b) => a - b) as b (b)}<option value={b}>{b}</option
          >{/each}</select
      ></label
    >
  {/if}
{/snippet}

<form class="card port-form" bind:this={formular} onsubmit={speichern} novalidate>
  <h3><Icon name={bearbeite === null ? "plus" : "net"} small />{bearbeite === null ? $t("po_add_title") : $t("po_edit_title")}<span class="head-help"><HelpButton page={portPage(f.kind, f.init)} /></span></h3>
  <div class="form-grid">
    <label class="field"
      ><span>{$t("po_kind")}</span><select id="p-kind" bind:value={f.kind}
        >{#each ARTEN as a (a)}<option value={a}>{$t("po_kind_" + kindKey(a))}</option>{/each}</select
      ></label
    >
    <label class="field"
      ><span>{$t("po_name")}</span><input type="text" id="p-name" placeholder={$t("po_name_ph")} bind:value={f.name} /></label
    >
    {#if f.kind === "axudp"}
      <label class="field full"
        ><span>{$t("po_host")}</span><input
          type="text"
          id="p-host"
          class="mono"
          placeholder={$t("po_host_ph")}
          autocomplete="off"
          spellcheck="false"
          bind:value={f.host}
        /></label
      >
      <label class="field"
        ><span>{$t("po_remote_port")}</span><input type="number" id="p-port" class="mono" placeholder={$t("po_udp_ph")} bind:value={f.remote} /></label
      >
      <label class="field"
        ><span>{$t("po_local_port")}</span><input type="number" id="p-lport" class="mono" placeholder={$t("po_udp_ph")} bind:value={f.local} /></label
      >
      <label class="chk full"
        ><input type="checkbox" id="p-keepalive" bind:checked={f.keepalive} /><span
          ><b>{$t("po_keepalive")}</b><small>{$t("po_keepalive_d")}</small></span
        ></label
      >
    {:else if f.kind === "kiss_tcp"}
      <label class="field full"
        ><span>{$t("po_tcp_host")}</span><input
          type="text"
          id="p-tcp-host"
          class="mono"
          placeholder="127.0.0.1"
          autocomplete="off"
          spellcheck="false"
          bind:value={f.tcpHost}
        /></label
      >
      <label class="field"
        ><span>{$t("po_tcp_port")}</span><input type="number" id="p-tcp-port" class="mono" bind:value={f.tcpPort} /></label
      >
      <label class="field"
        ><span>{$t("po_channel")}</span><input type="number" id="p-channel" class="mono" min="0" max="15" bind:value={f.channel} /></label
      >
      {#if f.tcpHost.trim() && !hostLokal(f.tcpHost)}<p class="note full" id="p-hint-remote" role="note">
          {$t("po_hint_remote")}
        </p>{/if}
    {:else if f.kind === "kiss_serial"}
      <label class="field"
        ><span>{$t("po_device_list")}</span><select
          id="p-device-list"
          value={gewaehlt}
          onchange={(e) => {
            if (e.currentTarget.value) f.device = e.currentTarget.value;
          }}
          ><option value="">{geraete && geraete.length === 0 ? $t("po_device_none") : $t("po_device_choose")}</option
          >{#each geraete ?? [] as g (g.name)}<option value={g.name}>{g.description ? `${g.name} – ${g.description}` : g.name}</option
            >{/each}</select
        ></label
      >
      <div class="field">
        <span>{$t("po_device")}</span>
        <div style="display:flex;gap:6px">
          <input
            type="text"
            id="p-device"
            class="mono"
            style="flex:1;min-width:0"
            placeholder={$t("po_device_ph")}
            aria-label={$t("po_device")}
            autocomplete="off"
            spellcheck="false"
            bind:value={f.device}
          /><button type="button" class="btn sm" id="p-rescan" disabled={liestEin} onclick={() => void einlesen()}
            >{$t("po_rescan")}</button
          >
        </div>
      </div>
      <label class="field"
        ><span>{$t("po_baud")}</span><select id="p-baud" class="mono" bind:value={f.baud}
          >{#each baudListe as b (b)}<option value={b}>{b}</option>{/each}</select
        ></label
      >
      <label class="field"
        ><span>{$t("po_channel")}</span><input type="number" id="p-channel" class="mono" min="0" max="15" bind:value={f.channel} /></label
      >
      <label class="field full"
        ><span>{$t("po_init")}</span><select id="p-init" bind:value={f.init}
          >{#each PROFILE as i (i)}<option value={i}>{$t("po_init_" + i)}</option>{/each}</select
        ></label
      >
      {#if mitBand(f.init)}
        <label class="field"
          ><span>{$t("po_data_band")}</span><select id="p-data-band" bind:value={f.dataBand}
            ><option value={0}>{$t("po_data_band_a")}</option><option value={1}>{$t("po_data_band_b")}</option></select
          ><small>{$t("po_data_band_hint")}</small></label
        >
      {/if}
      {#if f.init === "custom"}
        <label class="field full"
          ><span>{$t("po_init_lines")}</span><textarea
            id="p-init-lines"
            class="mono"
            rows="4"
            spellcheck="false"
            bind:value={f.initLines}
          ></textarea><small>{$t("po_init_lines_hint")}</small></label
        >
      {:else if f.init === "the_firmware"}
        <p class="note full" id="p-init-tf" role="note">{$t("po_init_tf_hint")}</p>
      {/if}
      {#if f.init === "custom" || f.init === "the_firmware"}
        <div class="full">
          <SwitchRow
            id="p-exit-kiss"
            title={$t("po_exit_kiss")}
            sub={$t("po_exit_kiss_d")}
            checked={f.exitKiss}
            onchange={(v) => (f.exitKiss = v)}
          />
        </div>
      {/if}
      <p class="note full" id="p-hint-serial" role="note">
        {$t("po_hint_d75")}<br />{$t("po_hint_d72")}<br />{$t("po_hint_linux")}
      </p>
    {:else if f.kind === "soundcard_modem"}
      <label class="field full"
        ><span>{$t("po_md_base")}</span><select
          id="p-md-base"
          value={f.base === null ? "" : String(f.base)}
          onchange={(e) => (f.base = e.currentTarget.value ? Number(e.currentTarget.value) : null)}
          ><option value="">{grundports.length === 0 ? $t("po_md_base_none") : $t("po_sc_choose")}</option
          >{#each grundports as g (g.id)}<option value={String(g.id)}>{g.name}</option>{/each}</select
        ></label
      >
      {@render modemFelder()}
      {@render sendepegel()}
      {@render pegelAnzeige()}
      <p class="note full" id="p-hint-soundcard-modem" role="note">{$t("po_md_hint")}</p>
    {:else if f.kind === "external_modem"}
      <label class="field"
        ><span>{$t("po_em_type")}</span><select
          id="p-em-modem"
          value={f.emModem}
          onchange={(e) => modemWechsel(e.currentTarget.value as ExtModemType)}
          >{#each EM_ARTEN as m (m)}<option value={m}>{EXT_MODEM_NAMES[m]}</option>{/each}</select
        ></label
      >
      <label class="field"
        ><span>{$t("po_em_host")}</span><input
          type="text"
          id="p-em-host"
          class="mono"
          placeholder="127.0.0.1"
          autocomplete="off"
          spellcheck="false"
          bind:value={f.emHost}
        /></label
      >
      <label class="field"
        ><span>{$t("po_em_port")}</span><input type="number" id="p-em-port" class="mono" min="1" max="65534" bind:value={f.emPort} />{#if ganz(f.emPort)}<small
            id="p-em-data-port">{fill($t("po_em_data_port"), { port: String(f.emPort + 1) })}</small
          >{/if}</label
      >
      {#if f.emModem !== "vara_fm"}
        <label class="field"
          ><span>{$t("po_em_bandwidth")}</span><select id="p-em-bw" class="mono" bind:value={f.emBandwidth}
            >{#each EM_VORGABEN[f.emModem].bandbreiten as b (b)}<option value={b}>{b} Hz</option>{/each}</select
          ></label
        >
      {/if}
      {#if f.emModem === "ardop"}
        <label class="field"
          ><span>{$t("po_em_attempts")}</span><input
            type="number"
            id="p-em-attempts"
            class="mono"
            min={EM_VERSUCHE_MIN}
            max={EM_VERSUCHE_MAX}
            bind:value={f.emAttempts}
          /></label
        >
      {/if}
      <label class="chk full"
        ><input type="checkbox" id="p-em-listen" bind:checked={f.emListen} /><span
          ><b>{$t("po_em_listen")}</b><small>{$t("po_em_listen_d")}</small></span
        ></label
      >
      {@render pttFelder()}
      <p class="note full" id="p-hint-ext-modem" role="note">{$t(f.emModem === "ardop" ? "po_em_hint" : "po_hint_ext_modem_vara")}</p>
      <label class="field full"
        ><span>{$t("po_em_program")}</span><input
          type="text"
          id="p-em-program"
          class="mono"
          placeholder={EM_PROGRAMM[f.emModem].programm}
          autocomplete="off"
          spellcheck="false"
          bind:value={f.emProgram}
        /><small>{$t(f.emModem === "ardop" ? "po_em_program_d" : "po_em_program_d_vara")}</small></label
      >
      <label class="field full"
        ><span>{$t("po_em_args")}</span><input
          type="text"
          id="p-em-args"
          class="mono"
          placeholder={EM_PROGRAMM[f.emModem].argumente}
          autocomplete="off"
          spellcheck="false"
          bind:value={f.emArgs}
        /><small>{$t(f.emModem === "ardop" ? "po_em_args_d" : "po_em_args_d_vara")}</small></label
      >
      {#if befehlszeile}
        <label class="field full"
          ><span>{$t("po_em_cmdline")}</span><textarea id="p-em-cmdline" class="mono" rows="2" readonly value={befehlszeile}></textarea></label
        >
      {/if}
    {:else}
      <div class="field">
        <span><label for="p-sc-input">{$t("po_sc_input")}</label></span>
        <div style="display:flex;gap:6px">
          <select id="p-sc-input" style="flex:1;min-width:0" bind:value={f.scInput}
            ><option value="">{ton && ton.inputs.length === 0 ? $t("po_sc_none_found") : $t("po_sc_choose")}</option
            >{#each eingaenge as g (g.name)}<option value={g.name}>{g.fehlt ? fill($t("po_sc_missing"), { name: g.name }) : g.name}</option
              >{/each}</select
          ><button type="button" class="btn sm" id="p-rescan-audio" disabled={liestTonEin} onclick={() => void tonEinlesen()}>{$t("po_rescan")}</button>
        </div>
      </div>
      <label class="field"
        ><span>{$t("po_sc_output")}</span><select id="p-sc-output" bind:value={f.scOutput}
          ><option value="">{ton && ton.outputs.length === 0 ? $t("po_sc_none_found") : $t("po_sc_choose")}</option
          >{#each ausgaenge as g (g.name)}<option value={g.name}>{g.fehlt ? fill($t("po_sc_missing"), { name: g.name }) : g.name}</option
            >{/each}</select
        ></label
      >
      <label class="field"
        ><span>{$t("po_sc_channel")}</span><select id="p-sc-channel" bind:value={f.scChannel}
          >{#each KANAELE as k (k)}<option value={k}>{$t("po_sc_ch_" + k)}</option>{/each}</select
        ></label
      >
      {@render modemFelder()}
      {@render sendepegel()}
      {@render pttFelder()}
      {@render pegelAnzeige()}
      <p class="note full" id="p-hint-soundcard" role="note">{$t("po_sc_hint")}</p>
    {/if}
    {#if f.kind === "kiss_tcp" || f.kind === "kiss_serial"}
      <label class="field"
        ><span>{$t("po_radio_baud")}</span><select id="p-radio-baud" class="mono" bind:value={f.radioBaud}
          >{#each FUNK_BAUD as b (b)}<option value={b}>{b} Baud</option>{/each}</select
        ><small>{$t("po_radio_baud_hint")}</small></label
      >
    {/if}
    {#if f.kind !== "axudp" && f.kind !== "external_modem"}
      <fieldset class="full tnc-box" id="p-tnc">
        <legend>{$t("po_tnc")}</legend>
        {#if geraetMeldung}<small class="note" data-device-report>{$t("port_dev_title")}: {geraetMeldung}</small>{/if}
        {#if !istTon(f.kind)}<label class="chk"
            ><input type="checkbox" id="p-tnc-device" bind:checked={f.tncDevice} /><span
              ><b>{$t("po_tnc_device")}</b><small>{$t("po_tnc_device_d")}</small></span
            ></label
          >{/if}
        <div class="form-grid" class:dim={!tncAktiv}>
          <label class="field"
            ><span>{$t("po_tnc_txdelay")}</span><input
              type="number"
              id="p-txdelay"
              class="mono"
              min="0"
              max={TNC_ZEIT_MAX}
              step="10"
              disabled={!tncAktiv}
              bind:value={f.txdelay}
            /></label
          >
          <label class="field"
            ><span>{$t("po_tnc_txtail")}</span><input
              type="number"
              id="p-txtail"
              class="mono"
              min="0"
              max={TNC_ZEIT_MAX}
              step="10"
              disabled={!tncAktiv}
              bind:value={f.txtail}
            /></label
          >
          {#if f.kind !== "soundcard_modem"}<label class="chk full"
              ><input type="checkbox" id="p-duplex" disabled={!tncAktiv} bind:checked={f.duplex} /><span
                ><b>{$t("po_tnc_duplex")}</b></span
              ></label
            >{/if}
        </div>
        <small class="note"
          >{$t(f.kind === "soundcard_modem" ? "po_md_tnc_hint" : f.kind === "soundcard" ? "po_sc_tnc_hint" : "po_tnc_hint")}</small
        >
      </fieldset>
    {/if}
    <label class="field" class:full={f.kind === "axudp"}
      ><span>{$t("po_charset")}</span><select id="p-charset" bind:value={f.charset}
        >{#each CHARSETS as c (c)}<option value={c}>{$t("cs_" + c)}</option>{/each}</select
      ><small>{$t("po_charset_hint")}</small></label
    >
  </div>
  <details class="adv" bind:open={erweitert}>
    <summary>{$t("po_advanced")}</summary>
    <div class="form-grid">
      <label class="field"
        ><span>{$t("po_paclen")}</span><input type="number" id="p-paclen" class="mono" bind:value={f.paclen} /></label
      >
      {#if f.kind !== "external_modem"}
        <label class="field"
          ><span>{$t("po_maxframe")}</span><input type="number" id="p-maxframe" class="mono" bind:value={f.maxframe} /></label
        >
        <label class="field"
          ><span>{$t("po_n2")}</span><input type="number" id="p-n2" class="mono" bind:value={f.n2} /></label
        >
        <label class="field"
          ><span>{$t("po_t1")}</span><input type="number" id="p-t1" class="mono" bind:value={f.t1} /></label
        >
        <label class="field"
          ><span>{$t("po_t1min")}</span><input type="number" id="p-t1min" class="mono" bind:value={f.t1min} /></label
        >
        <label class="field"
          ><span>{$t("po_t1max")}</span><input type="number" id="p-t1max" class="mono" bind:value={f.t1max} /></label
        >
        <label class="field"
          ><span>{$t("po_t3")}</span><input type="number" id="p-t3" class="mono" bind:value={f.t3} /></label
        >
      {/if}
      {#if mitKanalzugriff}
        <label class="field"
          ><span>{$t("po_tnc_persist")}</span><input
            type="number"
            id="p-persist"
            class="mono"
            min="0"
            max="255"
            disabled={!tncAktiv}
            bind:value={f.persist}
          /></label
        >
        <label class="field"
          ><span>{$t("po_tnc_slottime")}</span><input
            type="number"
            id="p-slottime"
            class="mono"
            min="0"
            max={TNC_ZEIT_MAX}
            step="10"
            disabled={!tncAktiv}
            bind:value={f.slottime}
          /></label
        >
        <small class="note full" id="p-access-hint">{$t(tncAktiv ? "po_access_hint" : "po_access_device")}</small>
      {:else if f.kind === "soundcard_modem"}
        <small class="note full" id="p-access-hint">{$t("po_access_base")}</small>
      {/if}
      <small class="note full" id="p-live-hint">{$t("po_live_hint")}</small>
    </div>
    <div class="actions" style="margin-top:12px">
      <button type="button" class="btn sm" onclick={standardwerte}>{$t("po_defaults")}</button>
    </div>
  </details>
  {#if fehler}<p class="form-error" role="alert">{fehler}</p>{/if}
  {#if warnFuer}<p class="form-error" role="alert" id="p-warn">{warnText(warnAnzahl, warnKanal)}</p>{/if}
  <div class="actions">
    <button type="submit" class="btn primary sm" id="p-save"
      ><Icon name="check" small />{warnFuer ? $t("po_warn_confirm") : bearbeite === null ? $t("po_add") : $t("po_save")}</button
    >
    {#if bearbeite !== null}<button type="button" class="btn sm" onclick={zuruecksetzen}>{$t("cancel")}</button>{/if}
  </div>
</form>

{#each SPAETER as [n, d] (n)}
  <div class="portcard later">
    <span class="pi"><Icon name="plug" /></span>
    <b>{$t(n)}<span class="chip">{$t("po_later")}</span></b>
    <small>{$t(d)}</small>
  </div>
{/each}
