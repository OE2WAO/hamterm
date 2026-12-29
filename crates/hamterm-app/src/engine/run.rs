//! Ereignisschleife: eine Task besitzt alle Links und wartet gleichzeitig
//! auf Kommandos, Port-Ereignisse und den frühesten Link-Timer.
//!
//! Jeder Port bekommt eine kleine Weiterleitungs-Task, die seine
//! `PortEvent`s mit (Port, Generation) markiert in einen gemeinsamen Kanal
//! legt; nach dem Ende des Ports folgt `None`. Die Generation verhindert,
//! dass Nachzügler eines neu gestarteten Ports dem neuen zugeordnet werden.
//! Ebenso kommen die Ereignisse des NET-Clients (APRS-IS) mit Generation über
//! einen eigenen Kanal (`aprs_net`).

use std::collections::HashMap;
use std::future::Future;
use std::pin::Pin;
use std::time::Duration;

use hamterm_transport::{
    spawn_axudp, spawn_ext_modem, spawn_kiss_serial, spawn_kiss_tcp, spawn_soundcard,
    ExtModemConfig, ExtModemHandle, LiveParams, PortError, PortEvent, PortHandle, PortId,
    SoundcardConfig,
};
use tokio::sync::{broadcast, mpsc, watch};

use super::aprs_net::NetMsg;
use super::state::{Engine, Port, PortTx, NO_PORT};
use super::{Command, CommandReply, EngineOptions, Event, PortStatus, Reply};
use crate::settings::{PortConfig, PortKind, PortSettings, Settings};

struct PortMsg {
    port: PortId,
    generation: u64,
    event: Option<PortEvent>,
}

/// Wie lange beim Neustart eines Ports auf das Freiwerden des alten
/// Sockets gewartet wird.
const PORT_CLOSE_WAIT: Duration = Duration::from_secs(1);
/// Serielle Ports warten vor der Ausstiegsfolge, bis ihre letzten Frames
/// (z. B. DISC) ausgesendet sind; erst dann darf der neue Port das Gerät
/// öffnen und seine Einschaltfolge senden.
const PORT_CLOSE_WAIT_SERIAL: Duration =
    Duration::from_secs(hamterm_transport::TX_DRAIN_MAX.as_secs() + 2);
/// Soundkarte: wartende Frames gehen höchstens `SOUNDCARD_DRAIN_MAX` lang
/// hinaus, dann ist die PTT aus und das Gerät frei (1 s Reserve für einen
/// letzten Schreibaufruf, PTT aus und das Schließen der Tonströme).
const PORT_CLOSE_WAIT_SOUNDCARD: Duration =
    Duration::from_millis(hamterm_transport::SOUNDCARD_DRAIN_MAX.as_millis() as u64 + 1_000);

/// Externes Modem: PTT aus, `ABORT`, ein selbst gestartetes Programm erst
/// ausreden lassen (sendet es noch: bis 2 s) und dann beenden (unter Unix
/// erst `SIGTERM`); zusammen höchstens `EXT_MODEM_CLOSE_MAX`, dazu Reserve
/// für das Schalten der PTT (Test `ext_modem_close_fits_exit_wait`).
const PORT_CLOSE_WAIT_EXT_MODEM: Duration = Duration::from_secs(5);

/// Wartezeit nach `DisconnectAll`, damit die DISC-Frames gesendet werden.
const EXIT_FLUSH: Duration = Duration::from_millis(150);

/// Beim Programmende höchstens so lange auf das Ende eines seriellen Ports
/// warten: Aussendung der DISC-Frames (bei 1200 Bd gut 1,5 s) und
/// Ausstiegsfolge (TH-D72: gut 2 s bis zum ausgeschalteten TNC). Zusammen mit
/// `EXIT_FLUSH` unter der Frist von `DisconnectAll` beim Programmende
/// (`EXIT_DISCONNECT_WAIT` in `src-tauri`, 6 s). Soundkarten senden höchstens
/// `SOUNDCARD_DRAIN_MAX` lang und schalten die PTT innerhalb dieser Frist aus
/// (Test `soundcard_exit_keyed_time_fits_exit_wait`): Endet der Prozess, läuft
/// kein `Drop` mehr, ein per CI-V getastetes Funkgerät bliebe auf Senden.
const EXIT_SERIAL_WAIT: Duration = Duration::from_millis(5_000);

/// Ereignisschleife der Engine; `ext_open` ersetzt in Tests den Treiber
/// externer Modems.
pub(super) async fn run_with(
    mut settings: Settings,
    mut cmds: mpsc::UnboundedReceiver<(Command, Reply)>,
    events: broadcast::Sender<Event>,
    opts: EngineOptions,
    ext_open: Option<ExtOpener>,
) {
    let (port_tx, mut port_rx) = mpsc::unbounded_channel::<PortMsg>();
    let (net_tx, mut net_rx) = mpsc::unbounded_channel::<NetMsg>();
    let notes = settings.sanitize();
    let mut r = Runner::new(
        Engine::new(settings.clone(), events, opts.journal, opts.directory),
        port_tx,
        Box::new(|c| Box::pin(spawn_soundcard(c))),
    );
    if let Some(open) = ext_open {
        r.ext_open = open;
    }
    crate::template::mark_start();
    r.engine.credentials = opts.credentials;
    r.engine.transfer_timeout_ms = opts.transfer_timeout_ms;
    r.engine.aprs.store = opts.aprs;
    r.engine.aprs.net.sink = Some(net_tx);
    if let Some(note) = &settings.load_note {
        r.engine.debug(NO_PORT, note.clone());
    }
    for note in notes {
        r.engine.debug(NO_PORT, note);
    }
    r.engine.aprs_start();
    r.open_missing().await;
    loop {
        let wake = r.engine.next_deadline().map(|d| r.engine.instant_at(d));
        tokio::select! {
            c = cmds.recv() => match c {
                // Handle freigegeben: Engine beenden (Ports schließen sich
                // mit dem Freigeben ihrer Sender).
                None => break,
                Some((c, reply)) => {
                    let res = r.command(c).await;
                    let _ = reply.send(res);
                }
            },
            Some(m) = port_rx.recv() => r.port_msg(m),
            Some(m) = net_rx.recv() => r.engine.aprs_net_msg(m),
            _ = sleep_until(wake), if wake.is_some() => r.engine.tick(),
        }
    }
}

async fn sleep_until(at: Option<tokio::time::Instant>) {
    match at {
        Some(at) => tokio::time::sleep_until(at).await,
        None => std::future::pending().await,
    }
}

/// Startet den Thread eines Soundkanals und liefert die Ports seiner Modems
/// in der Reihenfolge von `modems` (im Betrieb `spawn_soundcard`, in Tests
/// ein Ersatz ohne Tongerät).
type SoundOpener = Box<
    dyn Fn(SoundcardConfig) -> Pin<Box<dyn Future<Output = Vec<PortHandle>> + Send>> + Send + Sync,
>;

/// Startet den Treiber eines externen Modems (im Betrieb `spawn_ext_modem`,
/// in Tests ein Ersatz ohne TCP).
pub(super) type ExtOpener = Box<
    dyn Fn(ExtModemConfig) -> Pin<Box<dyn Future<Output = ExtModemHandle> + Send>> + Send + Sync,
>;

struct Runner {
    engine: Engine,
    port_tx: mpsc::UnboundedSender<PortMsg>,
    generation: u64,
    sound_open: SoundOpener,
    ext_open: ExtOpener,
    /// Weitere Modems, deren Kanal nicht läuft (Grundport aus, fehlt oder
    /// ist keine Soundkarte), mit dem gemeldeten Grund: „aus“ wird nur
    /// gemeldet, wenn ein Modem neu dazukommt oder der Grund sich ändert.
    orphans: HashMap<PortId, String>,
}

impl Runner {
    fn new(
        engine: Engine,
        port_tx: mpsc::UnboundedSender<PortMsg>,
        sound_open: SoundOpener,
    ) -> Self {
        Runner {
            engine,
            port_tx,
            generation: 0,
            sound_open,
            ext_open: Box::new(|c| Box::pin(spawn_ext_modem(c))),
            orphans: HashMap::new(),
        }
    }

    async fn command(&mut self, c: Command) -> Result<CommandReply, String> {
        let e = &mut self.engine;
        match c {
            Command::Connect {
                port,
                profile,
                remote,
                via,
            } => e.connect(port, profile, &remote, &via),
            Command::ConnectPath {
                port,
                profile,
                route,
            } => e.connect_path(port, profile, route),
            Command::Send { session, text } => e.send_user(session, &text),
            Command::Disconnect { session } => e.disconnect(session),
            Command::FetchPeerInfo { session } => e.fetch_peer_info(session),
            Command::StartCapture(path) => e.start_capture(&path),
            Command::StopCapture => e.stop_capture(),
            Command::RetryPort(id) => self.retry_port(id).await,
            Command::TraceStart { port, a, b } => {
                Ok(CommandReply::Trace(e.trace_start(port, &a, &b)))
            }
            Command::TraceStop { id } => {
                e.trace_stop(id);
                Ok(CommandReply::None)
            }
            Command::Beacon { spec, every_min } => e.beacon(spec, every_min),
            Command::BeaconStop => {
                e.beacon_stop();
                Ok(CommandReply::None)
            }
            Command::AprsStations => Ok(CommandReply::AprsStations(e.aprs_stations())),
            Command::AprsTrackFrames { key } => {
                Ok(CommandReply::AprsTrackFrames(e.aprs_track_frames(&key)))
            }
            Command::AprsBeaconNow => e.aprs_beacon_now(),
            Command::AprsBeaconPause(on) => {
                e.aprs_beacon_pause(on);
                Ok(CommandReply::None)
            }
            Command::AprsSend { to, text } => e.aprs_send(&to, &text),
            Command::AprsMsgAction { id, action } => e.aprs_msg_action(id, action),
            Command::AprsBulletins => Ok(CommandReply::AprsBulletins(e.aprs_bulletins_own())),
            Command::AprsBulletinSend { spec, replace } => e.aprs_bulletin_send(spec, replace),
            Command::AprsBulletinAction { id, action } => e.aprs_bulletin_action(id, action),
            Command::AprsObjects => Ok(CommandReply::AprsObjects(e.aprs_objects_own())),
            Command::AprsObjectSend { spec, replace } => e.aprs_object_send(spec, replace),
            Command::AprsObjectAction { id, action } => e.aprs_object_action(id, action),
            Command::AprsDeletePeer { own_call, peer } => e.aprs_delete_peer(&own_call, &peer),
            Command::AprsRoutes => e.aprs_routes(),
            Command::AprsSetRoute { peer, route } => e.aprs_set_route(&peer, route),
            Command::AprsReload => e.aprs_reload(),
            Command::AprsNetStatus => Ok(CommandReply::AprsNet(e.aprs_net_status())),
            Command::AprsBeaconStatus => Ok(CommandReply::AprsBeacon(e.aprs_beacon_status())),
            Command::AprsNetRelogin => e.aprs_net_relogin(),
            Command::AprsNetView(area) => e.aprs_net_view(area),
            Command::SetRestoring(on) => e.set_restoring(on),
            Command::PeerTrustChanged { call } => e.hm_peer_trust_changed(&call),
            Command::EncryptionRequest { session, group } => e.hm_enc_request(session, group),
            Command::EncryptionAnswer { session, accept } => e.hm_enc_answer(session, accept),
            Command::EncryptionOff { session } => e.hm_enc_off(session),
            Command::ConfirmPlaintext { session } => e.hm_confirm_plaintext(session),
            Command::SetCompression { session, on } => e.set_compression(session, on),
            Command::SendFile {
                session,
                path,
                compression,
                protocol,
            } => e.send_file(session, &path, compression, protocol),
            Command::SendRaw { session, data } => e.send_raw(session, &data),
            Command::RawTap { session, on } => e.set_raw_tap(session, on),
            Command::TargetReached { session } => e.set_target_reached(session),
            Command::PureSession { session } => e.set_pure(session),
            Command::ConnectGateway {
                port,
                profile,
                remote,
                via,
                local,
            } => e.connect_gateway(port, profile, &remote, &via, local.as_deref()),
            Command::IsModemPort(port) => Ok(CommandReply::Flag(e.is_modem_port(port))),
            Command::AutomationDidadit { session, on } => e.set_automation_didadit(session, on),
            Command::AbortTransfer { session, direction } => {
                e.abort_transfer_dir(session, direction)
            }
            Command::DebugNote(text) => {
                e.debug(NO_PORT, text);
                Ok(CommandReply::None)
            }
            Command::ReportError(message) => {
                e.debug(NO_PORT, message.clone());
                e.emit(Event::Error { message });
                Ok(CommandReply::None)
            }
            Command::DisconnectAll => {
                e.emit(Event::ShuttingDown);
                if e.disconnect_all() > 0 {
                    // Die Sende-Tasks der Ports laufen in dieser Laufzeit:
                    // kurz abgeben, damit die DISC-Frames hinausgehen.
                    tokio::time::sleep(EXIT_FLUSH).await;
                }
                self.close_serial_ports().await;
                Ok(CommandReply::None)
            }
            Command::ApplySettings(s) => {
                self.apply(s).await;
                Ok(CommandReply::None)
            }
        }
    }

    /// Öffnet alle eingeschalteten Ports der Einstellungen, die noch nicht
    /// laufen; ausgeschaltete melden „aus“. Ein Soundkarten-Port oder
    /// weiteres Modem öffnet seinen ganzen Kanal (ein Thread für alle
    /// Modems). Ein weiteres Modem, dessen Kanal nicht laufen kann, meldet
    /// „aus“ mit Grund (nur beim ersten Mal bzw. wenn sich der Grund ändert).
    async fn open_missing(&mut self) {
        let mut reported = std::mem::take(&mut self.orphans);
        for p in self.engine.settings.ports.clone() {
            let id = p.id;
            if !p.enabled {
                self.port_status(id, PortStatus::Off);
                continue;
            }
            if self.engine.ports.contains_key(&id) {
                // Läuft schon (unverändert oder eben mit seinem Kanal geöffnet).
                continue;
            }
            if let Some(base) = p.sound_base() {
                if self.engine.settings.sound_channel(base).is_none() {
                    let why = no_channel_reason(&self.engine.settings.ports, base);
                    if reported.remove(&id).as_ref() != Some(&why) {
                        self.engine
                            .debug(id, format!("Weiteres Modem bleibt aus: {why}"));
                        self.port_status(id, PortStatus::Off);
                    }
                    self.orphans.insert(id, why);
                    continue;
                }
            }
            self.open_port(p).await;
        }
    }

    /// Öffnet einen Port; Soundkarte und weiteres Modem öffnen ihren ganzen
    /// Kanal ([`Self::open_channel`]).
    async fn open_port(&mut self, cfg: PortSettings) {
        if let Some(base) = cfg.sound_base() {
            self.open_channel(base).await;
            return;
        }
        if cfg.is_ext_modem() {
            // Rufzeichen und Annahme-Regel kommen aus den ganzen Einstellungen.
            let Some(c) = self.engine.settings.ext_modem_config(cfg.id) else {
                return;
            };
            let h = (self.ext_open)(c).await;
            self.insert_port_tx(cfg, PortTx::ExtModem(h.tx), h.rx, None);
            return;
        }
        let h = match cfg.port_config() {
            Some(PortConfig::Axudp(c)) => spawn_axudp(c).await,
            Some(PortConfig::KissTcp(c)) => spawn_kiss_tcp(c).await,
            Some(PortConfig::KissSerial(c)) => spawn_kiss_serial(c).await,
            // Soundkanäle öffnen oben als Ganzes, externe Modems ebenso oben.
            Some(PortConfig::Soundcard(_) | PortConfig::ExtModem(_)) | None => return,
        };
        self.insert_port(cfg, h);
    }

    /// Startet den Soundkanal mit dem Grundport `base` nach den aktuellen
    /// Einstellungen: ein Thread für alle eingeschalteten Modems, jedes als
    /// eigener Port. Läuft noch ein Teil des Kanals, wird er zuerst
    /// geschlossen (nie zwei Threads auf demselben Gerät).
    async fn open_channel(&mut self, base: PortId) {
        if self.channel_members(base).next().is_some() {
            self.close_channel(base).await;
        }
        let Some(ch) = self.engine.settings.sound_channel(base) else {
            let why = no_channel_reason(&self.engine.settings.ports, base);
            self.engine
                .debug(base, format!("Soundkanal nicht geöffnet: {why}"));
            return;
        };
        for h in (self.sound_open)(ch).await {
            let cfg = self
                .engine
                .settings
                .ports
                .iter()
                .find(|p| p.id == h.id)
                .cloned();
            // Der Kanal entsteht aus denselben Einstellungen; fehlt ein
            // Modem dort doch, endet sein Teil mit dem Freigeben des Senders.
            if let Some(cfg) = cfg {
                self.orphans.remove(&cfg.id);
                self.insert_port(cfg, h);
            }
        }
    }

    /// Kennungen der laufenden Ports des Soundkanals `base`.
    fn channel_members(&self, base: PortId) -> impl Iterator<Item = PortId> + '_ {
        self.engine
            .ports
            .iter()
            .filter(move |(_, p)| p.cfg.sound_base() == Some(base))
            .map(|(id, _)| *id)
    }

    /// Trägt einen geöffneten Port ein und leitet seine Ereignisse weiter.
    fn insert_port(&mut self, cfg: PortSettings, h: PortHandle) {
        self.insert_port_tx(cfg, PortTx::Frames(h.tx), h.rx, h.live);
    }

    /// Wie [`Self::insert_port`] mit beliebigem Sendeweg.
    fn insert_port_tx(
        &mut self,
        cfg: PortSettings,
        tx: PortTx,
        mut rx: mpsc::Receiver<PortEvent>,
        live: Option<watch::Sender<LiveParams>>,
    ) {
        self.generation += 1;
        let generation = self.generation;
        let id = cfg.id;
        let sink = self.port_tx.clone();
        let forwarder = tokio::spawn(async move {
            while let Some(ev) = rx.recv().await {
                let msg = PortMsg {
                    port: id,
                    generation,
                    event: Some(ev),
                };
                if sink.send(msg).is_err() {
                    return;
                }
            }
            let _ = sink.send(PortMsg {
                port: id,
                generation,
                event: None,
            });
        });
        self.engine.ports.insert(
            id,
            Port {
                cfg,
                tx,
                live,
                generation,
                forwarder,
                up: false,
                failed: false,
                last_error: None,
                reconnecting: None,
            },
        );
    }

    /// Schließt einen Port: Sitzungen darauf werden getrennt und entfernt,
    /// dann wird kurz gewartet, bis der Socket frei ist. Gehört der Port zu
    /// einem Soundkanal, schließt der ganze Kanal.
    async fn close_port(&mut self, id: PortId) {
        let base = self.engine.ports.get(&id).and_then(|p| p.cfg.sound_base());
        if let Some(base) = base {
            self.close_channel(base).await;
            return;
        }
        self.engine.drop_port_sessions(id);
        if let Some(p) = self.engine.ports.remove(&id) {
            // Der Port hält den einzigen Sender: Mit ihm endet der Port-Task
            // (seriell: nach der Ausstiegsfolge `C0 FF C0`, falls eingestellt).
            let wait = if p.cfg.is_ext_modem() {
                PORT_CLOSE_WAIT_EXT_MODEM
            } else if p.cfg.holds_device() {
                PORT_CLOSE_WAIT_SERIAL
            } else {
                PORT_CLOSE_WAIT
            };
            drop(p.tx);
            // Die Weiterleitung endet erst, wenn der Port-Task beendet ist
            // und damit Socket bzw. Gerät freigegeben sind.
            let _ = tokio::time::timeout(wait, p.forwarder).await;
        }
    }

    /// Schließt alle Ports des Soundkanals `base` gemeinsam: Alle Sender
    /// gehen im selben Augenblick zu (der Kanal-Thread beginnt erst mit dem
    /// letzten zu schließen, seine Frist `SOUNDCARD_DRAIN_MAX` also sofort),
    /// dann wird bis `PORT_CLOSE_WAIT_SOUNDCARD` auf das Ende gewartet, damit
    /// PTT aus und das Gerät frei ist.
    async fn close_channel(&mut self, base: PortId) {
        let members: Vec<PortId> = self.channel_members(base).collect();
        let mut forwarders = Vec::new();
        for id in members {
            self.engine.drop_port_sessions(id);
            if let Some(p) = self.engine.ports.remove(&id) {
                drop(p.tx);
                forwarders.push(p.forwarder);
            }
        }
        let deadline = tokio::time::Instant::now() + PORT_CLOSE_WAIT_SOUNDCARD;
        for f in forwarders {
            let _ = tokio::time::timeout_at(deadline, f).await;
        }
    }

    /// Programmende: serielle Ports und Soundkanäle schließen und kurz auf
    /// ihr Ende warten, damit ein TNC wie der TH-D72 KISS verlässt und nicht
    /// darin hängen bleibt und die PTT sicher aus ist. Die Sitzungen darauf
    /// haben ihr DISC schon bekommen. Alle Mitglieder eines Soundkanals
    /// halten ein Gerät (`holds_device`) und gehen hier gemeinsam zu.
    async fn close_serial_ports(&mut self) {
        let serial: Vec<PortId> = self
            .engine
            .ports
            .iter()
            .filter(|(_, p)| p.cfg.holds_device())
            .map(|(id, _)| *id)
            .collect();
        // Erst alle schließen (ohne Warten dazwischen), dann gemeinsam
        // warten: Die Port-Threads senden ihre Ausstiegsfolge gleichzeitig.
        let mut forwarders = Vec::new();
        for id in serial {
            self.engine.drop_port_sessions(id);
            if let Some(p) = self.engine.ports.remove(&id) {
                drop(p.tx);
                forwarders.push(p.forwarder);
            }
        }
        let deadline = tokio::time::Instant::now() + EXIT_SERIAL_WAIT;
        for f in forwarders {
            let _ = tokio::time::timeout_at(deadline, f).await;
        }
    }

    /// „Neu verbinden“: schließt den Port und öffnet ihn mit unveränderter
    /// Konfiguration neu (seriell mit Einschaltfolge, TCP ohne Wartezeit;
    /// Soundkarte und weiteres Modem: der ganze Kanal). Verbindungen auf dem
    /// Port (bzw. Kanal) werden dabei getrennt.
    async fn retry_port(&mut self, id: PortId) -> Result<CommandReply, String> {
        let Some(p) = self.engine.ports.get(&id) else {
            if let Some(why) = self.orphans.get(&id) {
                return Err(format!("Port {} bleibt aus: {why}", id.0));
            }
            let off = self
                .engine
                .settings
                .ports
                .iter()
                .any(|p| p.id == id && !p.enabled);
            return Err(if off {
                format!("Port {} ist ausgeschaltet", id.0)
            } else {
                format!("Port {} nicht vorhanden", id.0)
            });
        };
        let cfg = p.cfg.clone();
        self.engine.debug(id, "Port wird neu verbunden");
        self.close_port(id).await;
        self.open_port(cfg).await;
        Ok(CommandReply::None)
    }

    async fn apply(&mut self, mut s: Settings) {
        for note in s.sanitize() {
            self.engine.debug(NO_PORT, note);
        }
        // Alle Einstellungen gelten ab sofort (auch `incoming` und `texts`
        // für den nächsten Verbindungswunsch); die alten bleiben für den
        // Vergleich der Ports.
        let old = std::mem::replace(&mut self.engine.settings, s.clone());
        self.engine.aprs_settings_changed(&old.aprs);
        let receive_off = old.transfer.autobin_receive && !s.transfer.autobin_receive;
        let hmode_off = old.advanced.hamterm_mode && !s.advanced.hamterm_mode;
        let emergency_off = old.advanced.emergency.enabled && !s.advanced.emergency.enabled;
        if emergency_off {
            self.engine.hm_emergency_switched_off();
        }
        if hmode_off {
            self.engine.hm_mode_switched_off();
        }
        if receive_off {
            self.engine
                .tap7_reset_all("Empfang von Dateien ausgeschaltet");
        }
        // Sitzungen, deren Rufzeichen auf ihrem Port nicht mehr zugeordnet ist.
        self.engine.disconnect_unassigned();

        // Schließen, was wegfällt, ausgeschaltet ist, ausgefallen ist oder
        // einen anderen Transport braucht (Gerät, PTT, Modem, Adresse).
        // Alles andere gilt im laufenden Betrieb (`apply_live`). Ein ausgefallener Port wird
        // auch unverändert neu gestartet (erneuter Versuch durch Speichern).
        // Bei seriellen Ports gehört die Funk-Datenrate zur Port-Konfiguration
        // (`HB` der Kenwood-Folge). Bei Soundkanälen zählt der ganze Kanal
        // (`same_port_transport`): Ändert sich ein Mitglied, kommt eines dazu
        // oder fällt weg, schließt der Kanal und öffnet unten neu.
        let mut running: Vec<PortId> = self.engine.ports.keys().copied().collect();
        running.sort_by_key(|id| id.0);
        let mut close = Vec::new();
        for id in running {
            let new = s.ports.iter().find(|p| p.id == id);
            let failed = self.engine.ports[&id].failed;
            let keep = new.is_some_and(|p| p.enabled) && !failed && old.same_port_transport(&s, id);
            if !keep {
                close.push((id, new.is_some_and(|p| !p.enabled)));
            }
        }
        for (id, off) in close {
            // Ein Mitglied eines Soundkanals schließt alle; die übrigen sind
            // dann schon zu.
            self.close_port(id).await;
            if off {
                self.engine.debug(id, "Port ausgeschaltet");
            }
        }
        for p in &s.ports {
            self.apply_live(p);
        }
        // Öffnen, was fehlt (Soundkanäle als Ganzes), „aus“ melden.
        self.open_missing().await;
    }

    /// Übernimmt geänderte Einstellungen eines weiterlaufenden Ports ohne
    /// Neustart: Persistenz, Slot-Zeit, TXDelay, Sendepegel usw. ab der
    /// nächsten Aussendung, die Link-Parameter auch für bestehende
    /// Verbindungen (siehe [`hamterm_ax25::Link::set_params`]).
    fn apply_live(&mut self, new: &PortSettings) {
        let id = new.id;
        let Some(port) = self.engine.ports.get_mut(&id) else {
            return;
        };
        let old = std::mem::replace(&mut port.cfg, new.clone());
        if let (Some(tx), Some(v)) = (&port.live, new.live_params()) {
            // Nur bei einer Änderung melden: KISS sendet sonst bei jedem
            // Speichern alle Parameter erneut.
            tx.send_if_modified(|cur| std::mem::replace(cur, v) != v);
        }
        if old.link == new.link {
            return;
        }
        let now = self.engine.now_ms();
        let ids: Vec<_> = self
            .engine
            .sessions
            .iter()
            .filter(|(_, s)| s.port == id)
            .map(|(sid, _)| *sid)
            .collect();
        for sid in ids {
            let Some(s) = self.engine.sessions.get_mut(&sid) else {
                continue;
            };
            let out = s.link.set_params(new.link.clone(), now);
            self.engine.handle_outputs(sid, out);
        }
    }

    fn port_msg(&mut self, m: PortMsg) {
        let ext = self
            .engine
            .ports
            .get(&m.port)
            .is_some_and(|p| p.generation == m.generation && p.cfg.is_ext_modem());
        // Externes Modem getrennt oder Port beendet: die Sitzung endet.
        if ext && matches!(m.event, None | Some(PortEvent::Down { .. })) {
            self.engine.ext_port_lost(m.port);
        }
        let Some(port) = self.engine.ports.get_mut(&m.port) else {
            return;
        };
        if port.generation != m.generation {
            return;
        }
        let id = m.port;
        let Some(ev) = m.event else {
            if !port.failed {
                port.failed = true;
                port.up = false;
                let why = port
                    .last_error
                    .clone()
                    .unwrap_or_else(|| "unbekannter Grund".into());
                self.port_status(id, PortStatus::Error(format!("Port beendet: {why}")));
            }
            return;
        };
        match ev {
            PortEvent::Up => {
                port.failed = false;
                port.up = true;
                port.last_error = None;
                port.reconnecting = None;
                self.port_status(id, PortStatus::Up);
                if ext {
                    self.engine.ext_port_up(id);
                }
            }
            PortEvent::Frame(raw) => self.engine.on_frame(id, raw),
            PortEvent::FrameMeasured {
                raw,
                quality,
                level_dbfs,
                txdelay_ms,
            } => {
                if let Some(call) = heard_call(&raw) {
                    if let Some(ms) = txdelay_ms {
                        self.engine.emit(Event::PeerTxDelay {
                            port: id,
                            call: call.clone(),
                            ms,
                        });
                    }
                    self.engine.emit(Event::PeerSignal {
                        port: id,
                        call,
                        quality,
                        level_dbfs,
                    });
                }
                self.engine.on_frame(id, raw)
            }
            PortEvent::BadFrames(count) => self.engine.emit(Event::PortBadFrames { id, count }),
            PortEvent::Fx25 { frames, rescued } => self.engine.emit(Event::PortFx25 {
                id,
                frames,
                rescued,
            }),
            PortEvent::Sent(raw) => self.engine.on_sent(id, raw),
            PortEvent::ExtModem(e) => self.engine.on_ext_modem(id, e),
            PortEvent::Device(device) => self.engine.emit(Event::PortDevice { id, device }),
            // Soundkarte: Pegel/DCD und PTT-Anzeige, nicht ins Debug-Protokoll.
            PortEvent::Audio { level_dbfs, dcd } => {
                self.engine.on_dcd(id, dcd);
                self.engine.emit(Event::PortAudio {
                    id,
                    level_dbfs,
                    dcd,
                })
            }
            PortEvent::Transmit(on) => self.engine.emit(Event::PortTransmit { id, on }),
            PortEvent::Dropped { reason, raw } => {
                // KISS-Ports liefern fertige Texte („KISS-Rahmen Kanal 1
                // verworfen“, „TNC-Antwort während der Einschaltfolge: …“).
                let text = if port.cfg.is_axudp() {
                    format!("Datagramm verworfen: {reason}")
                } else {
                    reason
                };
                self.engine.debug_raw(id, text, raw)
            }
            // Getrennt, Neuversuch läuft. Der Port meldet das bei jedem
            // gescheiterten Versuch (TCP bis alle 30 s, seriell alle 5 s):
            // Status und Monitor-Eintrag nur, wenn sich der Grund ändert.
            PortEvent::Down { reason } => {
                port.up = false;
                let text = reconnect_text(&port.cfg.kind, &reason);
                if port.reconnecting.as_deref() == Some(text.as_str()) {
                    return;
                }
                port.reconnecting = Some(text.clone());
                // Seriell kam derselbe Text eben schon als Fehler (Monitor).
                if port.last_error.as_deref() != Some(reason.as_str()) {
                    self.engine
                        .debug(id, format!("Port getrennt, verbinde neu: {reason}"));
                }
                self.port_status(id, PortStatus::Reconnecting(text));
            }
            PortEvent::Error(e) => {
                // Belegt und nicht auflösbar sind fatal: Der Port-Task endet.
                let (text, fatal) = match e {
                    PortError::LocalPortInUse(p) => (
                        format!(
                            "UDP-Port {p} ist belegt oder gesperrt – läuft noch ein anderes \
                             Programm (z. B. FlexNet)?"
                        ),
                        Some(PortStatus::Busy(p)),
                    ),
                    PortError::Privileged(_) => {
                        let t = privileged_text();
                        (t.clone(), Some(PortStatus::Error(t)))
                    }
                    PortError::Resolve(s) => {
                        let t = format!("Gegenstelle nicht auflösbar: {s}");
                        (t.clone(), Some(PortStatus::Error(t)))
                    }
                    PortError::Io(s) => (format!("Netzwerkfehler: {s}"), None),
                    // Serielles Gerät: nicht fatal, der Port öffnet selbsttätig neu.
                    PortError::Device(s) => (s, None),
                    // Soundkarte: Modem passt nicht zum Tongerät; bleibt taub.
                    PortError::Modem(s) => (s.clone(), Some(PortStatus::Error(s))),
                };
                port.last_error = Some(text.clone());
                if fatal.is_some() {
                    port.failed = true;
                    port.up = false;
                }
                self.engine.debug(id, text);
                if let Some(st) = fatal {
                    self.port_status(id, st);
                }
            }
        }
    }

    fn port_status(&mut self, id: PortId, status: PortStatus) {
        self.engine.emit(Event::Port { id, status });
        // Die APRS-Bake nennt die bereiten Sendeports.
        self.engine.aprs_beacon_refresh();
    }
}

/// Warum der Soundkanal mit dem Grundport `base` nicht läuft (für die
/// Debug-Zeile eines weiteren Modems): Grundport fehlt, ist keine
/// Soundkarte oder ist ausgeschaltet.
fn no_channel_reason(ports: &[PortSettings], base: PortId) -> String {
    let Some(b) = ports.iter().find(|p| p.id == base) else {
        return format!("Grundport {} fehlt", base.0);
    };
    let name = if b.name.trim().is_empty() {
        base.0.to_string()
    } else {
        format!("„{}“", b.name)
    };
    if !matches!(b.kind, PortKind::Soundcard { .. }) {
        format!("Grundport {name} ist keine Soundkarte")
    } else if !b.enabled {
        format!("Grundport {name} ist ausgeschaltet")
    } else {
        format!("Grundport {name} läuft nicht")
    }
}

/// Text für `PortStatus::Reconnecting`. Bei KISS über TCP kommt „Direwolf
/// läuft nicht“ je nach System als Abweisung oder als Zeitüberschreitung an;
/// der Hinweis ist deshalb allgemein gehalten.
fn reconnect_text(kind: &PortKind, reason: &str) -> String {
    match kind {
        PortKind::KissTcp { .. } => format!(
            "{reason} – läuft das Programm bzw. der TNC (z. B. Direwolf), und stimmen Host und TCP-Port?"
        ),
        _ => reason.to_string(),
    }
}

/// Station, deren Sendung direkt gehört wurde: der letzte Digipeater, der den
/// Rahmen wiederholt hat, sonst die Quelle.
fn heard_call(raw: &[u8]) -> Option<String> {
    let (addr, _) = hamterm_ax25::Address::decode(raw).ok()?;
    let call = addr
        .digis
        .iter()
        .rev()
        .find(|d| d.repeated)
        .map_or(&addr.src, |d| &d.call);
    Some(call.to_string())
}

/// Meldung für Ports unter 1024 ohne Administratorrechte (Unix).
fn privileged_text() -> String {
    "Ports unter 1024 sind unter Linux nur mit Administratorrechten nutzbar – \
     bitte einen Port ab 1024 wählen"
        .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::monitor::Dir;

    #[test]
    fn heard_call_is_source_or_last_repeating_digi() {
        use hamterm_ax25::{Address, Callsign, Digi};
        let c = |s: &str| Callsign::parse(s).unwrap();
        let raw = |digis: Vec<Digi>| {
            let mut out = Vec::new();
            Address {
                dest: c("OE2WAO"),
                src: c("OE2XZR-8"),
                digis,
                command: true,
            }
            .encode(&mut out);
            out
        };
        let d = |s: &str, repeated| Digi {
            call: c(s),
            repeated,
        };
        assert_eq!(heard_call(&raw(vec![])).as_deref(), Some("OE2XZR-8"));
        assert_eq!(
            heard_call(&raw(vec![d("OE2XGR", false)])).as_deref(),
            Some("OE2XZR-8")
        );
        assert_eq!(
            heard_call(&raw(vec![
                d("OE5XBL", true),
                d("OE2XGR", true),
                d("OE2XYZ", false)
            ]))
            .as_deref(),
            Some("OE2XGR")
        );
        assert_eq!(heard_call(&[1, 2, 3]), None);
    }

    #[test]
    fn privileged_text_mentions_limit() {
        assert!(privileged_text().contains("unter 1024"));
    }

    /// Modemports schließen beim Programmende mit den seriellen Ports
    /// (`holds_device`): Auch sie müssen in `EXIT_SERIAL_WAIT` fertig sein.
    #[test]
    fn ext_modem_close_fits_exit_wait() {
        use hamterm_transport::{EXT_MODEM_CLOSE_MAX, PTT_SERIAL_TIMEOUT};
        let needed = EXT_MODEM_CLOSE_MAX + PTT_SERIAL_TIMEOUT;
        assert!(needed <= PORT_CLOSE_WAIT_EXT_MODEM, "{needed:?}");
        assert!(PORT_CLOSE_WAIT_EXT_MODEM <= EXIT_SERIAL_WAIT);
        assert!(EXIT_SERIAL_WAIT + EXIT_FLUSH < Duration::from_secs(6));
    }

    /// Programmende: Die PTT einer Soundkarte ist sicher aus, bevor die
    /// Engine aufhört zu warten (danach endet der Prozess ohne `Drop`, ein
    /// per CI-V getastetes Funkgerät bliebe auf Senden).
    #[test]
    fn soundcard_exit_keyed_time_fits_exit_wait() {
        use hamterm_transport::{
            PTT_SERIAL_TIMEOUT, PTT_TAIL, READ_STEP, SOUNDCARD_DRAIN_MAX, WRITE_BLOCK_MAX,
        };
        // Nach der Frist: höchstens ein blockierender Schreibaufruf bzw. der
        // PTT-Nachlauf, ein Leseschritt, dann der Schreibbefehl „PTT aus“.
        let keyed =
            SOUNDCARD_DRAIN_MAX + WRITE_BLOCK_MAX.max(PTT_TAIL) + READ_STEP + PTT_SERIAL_TIMEOUT;
        let margin = Duration::from_millis(500);
        assert!(
            keyed + margin <= EXIT_SERIAL_WAIT,
            "PTT bis {keyed:?} an, Engine wartet nur {EXIT_SERIAL_WAIT:?}"
        );
        // Neustart eines Ports wartet auch lange genug.
        assert!(keyed <= PORT_CLOSE_WAIT_SOUNDCARD);
    }

    // ---- Soundkanäle: Öffnen und Schließen als Ganzes ----

    use std::sync::{Arc, Mutex};

    type LiveEnd = (PortId, watch::Receiver<LiveParams>);

    /// Ersatz für `spawn_soundcard`: merkt sich die geöffneten Kanäle und,
    /// wann die Sender (Engine → Modem) jedes Modems zugegangen sind. Wie der
    /// echte Kanal-Thread endet er (Ereignis-Sender zu) erst, wenn alle
    /// Sender des Kanals zu sind.
    #[derive(Clone, Default)]
    struct FakeSound {
        opened: Arc<Mutex<Vec<SoundcardConfig>>>,
        /// Gegenstücke zu `PortHandle::live`, in der Reihenfolge des Öffnens.
        live: Arc<Mutex<Vec<LiveEnd>>>,
        /// (Kanal-Nr., Port, Zeitpunkt), zu dem der Sender zuging.
        closed: Arc<Mutex<Vec<(usize, PortId, tokio::time::Instant)>>>,
    }

    impl FakeSound {
        fn opener(&self) -> SoundOpener {
            let me = self.clone();
            Box::new(move |cfg| {
                let me = me.clone();
                Box::pin(async move {
                    let n = {
                        let mut o = me.opened.lock().unwrap();
                        o.push(cfg.clone());
                        o.len()
                    };
                    let mut handles = Vec::new();
                    let mut waits = Vec::new();
                    let mut evs = Vec::new();
                    for m in &cfg.modems {
                        let (tx, mut wire) = mpsc::channel::<Vec<u8>>(16);
                        let (etx, rx) = mpsc::channel(16);
                        let (live, seen) = watch::channel(LiveParams::default());
                        me.live.lock().unwrap().push((m.id, seen));
                        handles.push(PortHandle {
                            id: m.id,
                            tx,
                            rx,
                            live: Some(live),
                        });
                        evs.push(etx);
                        let closed = me.closed.clone();
                        let id = m.id;
                        waits.push(tokio::spawn(async move {
                            while wire.recv().await.is_some() {}
                            closed
                                .lock()
                                .unwrap()
                                .push((n, id, tokio::time::Instant::now()));
                        }));
                    }
                    tokio::spawn(async move {
                        for w in waits {
                            let _ = w.await;
                        }
                        drop(evs);
                    });
                    handles
                })
            })
        }

        fn opened_ids(&self) -> Vec<Vec<PortId>> {
            self.opened
                .lock()
                .unwrap()
                .iter()
                .map(|c| c.modems.iter().map(|m| m.id).collect())
                .collect()
        }

        /// Ports des Kanals `n` (1 = zuerst geöffnet), deren Sender zu sind.
        fn closed_of(&self, n: usize) -> Vec<(PortId, tokio::time::Instant)> {
            let mut v: Vec<_> = self
                .closed
                .lock()
                .unwrap()
                .iter()
                .filter(|c| c.0 == n)
                .map(|c| (c.1, c.2))
                .collect();
            v.sort_by_key(|c| c.0 .0);
            v
        }
    }

    fn sc_port(id: u32) -> PortSettings {
        serde_json::from_value(serde_json::json!({
            "id": id, "name": format!("SK{id}"),
            "kind": {"type": "soundcard", "input_device": "In", "output_device": "Out"}
        }))
        .unwrap()
    }

    fn modem_port(id: u32, base: u32) -> PortSettings {
        serde_json::from_value(serde_json::json!({
            "id": id, "name": format!("M{id}"),
            "kind": {"type": "soundcard_modem", "base": base,
                     "modem": {"mode": "fsk", "baud": 9600}}
        }))
        .unwrap()
    }

    fn sound_settings(ports: Vec<PortSettings>) -> Settings {
        let mut s = Settings {
            ports,
            ..Settings::default()
        };
        s.sanitize();
        s
    }

    struct R {
        r: Runner,
        fake: FakeSound,
        events: broadcast::Receiver<Event>,
        _port_rx: mpsc::UnboundedReceiver<PortMsg>,
    }

    impl R {
        async fn start(s: Settings) -> R {
            let fake = FakeSound::default();
            let (etx, events) = broadcast::channel(1024);
            let (port_tx, port_rx) = mpsc::unbounded_channel();
            let mut r = Runner::new(Engine::new(s, etx, None, None), port_tx, fake.opener());
            r.open_missing().await;
            R {
                r,
                fake,
                events,
                _port_rx: port_rx,
            }
        }

        fn events(&mut self) -> Vec<Event> {
            let mut v = Vec::new();
            while let Ok(e) = self.events.try_recv() {
                v.push(e);
            }
            v
        }

        fn base_of(&self, id: u32) -> Option<PortId> {
            self.r.engine.ports.get(&PortId(id))?.cfg.sound_base()
        }

        fn generation(&self, id: u32) -> u64 {
            self.r.engine.ports[&PortId(id)].generation
        }
    }

    fn off_count(ev: &[Event], id: u32) -> usize {
        ev.iter()
            .filter(
                |e| matches!(e, Event::Port { id: p, status: PortStatus::Off } if *p == PortId(id)),
            )
            .count()
    }

    fn debug_texts(ev: &[Event], id: u32) -> Vec<String> {
        ev.iter()
            .filter_map(|e| match e {
                Event::Monitor(m) if m.dir == Dir::Debug && m.port == PortId(id) => {
                    Some(m.text.clone())
                }
                _ => None,
            })
            .collect()
    }

    #[tokio::test(start_paused = true)]
    async fn channel_members_open_together() {
        let t = R::start(sound_settings(vec![sc_port(11), modem_port(12, 11)])).await;
        // Ein Thread für beide Modems, Grundport zuerst.
        assert_eq!(t.fake.opened_ids(), vec![vec![PortId(11), PortId(12)]]);
        assert_eq!(t.r.engine.ports.len(), 2);
        assert_eq!(t.base_of(11), Some(PortId(11)));
        assert_eq!(t.base_of(12), Some(PortId(11)));
    }

    #[tokio::test(start_paused = true)]
    async fn changing_member_restarts_channel() {
        let a = sound_settings(vec![sc_port(11), modem_port(12, 11)]);
        let mut t = R::start(a.clone()).await;
        let (g11, g12) = (t.generation(11), t.generation(12));

        // Nur Link-Parameter: kein Neustart.
        let mut b = a.clone();
        b.ports[1].link.paclen = 100;
        t.r.apply(b.clone()).await;
        assert_eq!(t.fake.opened_ids().len(), 1);
        assert_eq!(t.r.engine.ports[&PortId(12)].cfg.link.paclen, 100);

        // Sendepegel des weiteren Modems: der laufende Kanal übernimmt ihn.
        let mut c = b.clone();
        if let PortKind::SoundcardModem { tx_level, .. } = &mut c.ports[1].kind {
            *tx_level = 90;
        }
        t.r.apply(c.clone()).await;
        assert_eq!(t.fake.opened_ids().len(), 1);
        assert_eq!(t.fake.live.lock().unwrap()[1].1.borrow().tx_level, 90);

        // Anderes Modem: der ganze Kanal startet genau einmal neu, beide
        // alten Sender gehen gleichzeitig zu.
        if let PortKind::SoundcardModem { modem, .. } = &mut c.ports[1].kind {
            modem.fx25 = 32;
        }
        t.r.apply(c.clone()).await;
        assert_eq!(t.fake.opened_ids().len(), 2);
        assert_eq!(t.fake.opened_ids()[1], vec![PortId(11), PortId(12)]);
        let closed = t.fake.closed_of(1);
        assert_eq!(closed.len(), 2, "{closed:?}");
        assert_eq!(closed[0].1, closed[1].1);
        assert!(t.generation(11) > g11 && t.generation(12) > g12);

        // Modem dazu: Neustart mit drei Modems.
        let mut d = c.clone();
        d.ports.push(modem_port(13, 11));
        t.r.apply(d.clone()).await;
        assert_eq!(
            t.fake.opened_ids().last().unwrap(),
            &vec![PortId(11), PortId(12), PortId(13)]
        );
        assert_eq!(t.fake.closed_of(2).len(), 2);

        // Modem gelöscht: Neustart ohne das Modem.
        t.r.apply(c.clone()).await;
        assert_eq!(
            t.fake.opened_ids().last().unwrap(),
            &vec![PortId(11), PortId(12)]
        );
        assert_eq!(t.fake.opened_ids().len(), 4);
        assert!(!t.r.engine.ports.contains_key(&PortId(13)));

        // Modem ausgeschaltet: Neustart, das Modem meldet „aus“.
        let mut e = c.clone();
        e.ports[1].enabled = false;
        t.events();
        t.r.apply(e).await;
        assert_eq!(t.fake.opened_ids().len(), 5);
        assert_eq!(t.fake.opened_ids()[4], vec![PortId(11)]);
        let ev = t.events();
        assert_eq!(off_count(&ev, 12), 1);
        assert!(!t.r.engine.ports.contains_key(&PortId(12)));
    }

    #[tokio::test(start_paused = true)]
    async fn modem_without_enabled_base_is_off() {
        let mut base_off = sc_port(11);
        base_off.enabled = false;
        let s = sound_settings(vec![base_off, modem_port(12, 11)]);
        let mut t = R::start(s.clone()).await;
        assert!(t.fake.opened_ids().is_empty(), "kein Thread ohne Grundport");
        assert!(t.r.engine.ports.is_empty());
        let ev = t.events();
        assert_eq!(off_count(&ev, 12), 1);
        let d = debug_texts(&ev, 12);
        assert!(
            d.iter()
                .any(|t| t.contains("Grundport") && t.contains("ausgeschaltet")),
            "{d:?}"
        );
        // Erneut gespeichert, unverändert: nicht noch einmal gemeldet.
        t.r.apply(s.clone()).await;
        let ev = t.events();
        assert_eq!(off_count(&ev, 12), 0);
        assert!(debug_texts(&ev, 12).is_empty());

        // Grundport gelöscht: anderer Grund, wird gemeldet.
        t.r.apply(sound_settings(vec![modem_port(12, 11)])).await;
        let ev = t.events();
        assert_eq!(off_count(&ev, 12), 1);
        assert!(
            debug_texts(&ev, 12).iter().any(|t| t.contains("fehlt")),
            "{ev:?}"
        );

        // Grundport wieder da und an: Kanal mit beiden Modems.
        let on = sound_settings(vec![sc_port(11), modem_port(12, 11)]);
        t.r.apply(on.clone()).await;
        assert_eq!(t.fake.opened_ids(), vec![vec![PortId(11), PortId(12)]]);

        // Laufender Kanal, Grundport ausgeschaltet: alles zu, kein Thread
        // mehr, das Modem meldet „aus“ mit Grund.
        t.events();
        let mut off = on.clone();
        off.ports[0].enabled = false;
        t.r.apply(off).await;
        assert!(t.r.engine.ports.is_empty());
        assert_eq!(t.fake.closed_of(1).len(), 2);
        assert_eq!(t.fake.opened_ids().len(), 1);
        let ev = t.events();
        assert_eq!(off_count(&ev, 11), 1);
        assert_eq!(off_count(&ev, 12), 1);
        assert!(debug_texts(&ev, 12)
            .iter()
            .any(|t| t.contains("Grundport") && t.contains("ausgeschaltet")));

        // Grundport auf eine andere Art umgestellt.
        let mut other = on.clone();
        other.ports[0].kind = PortKind::Axudp {
            remote_host: "127.0.0.1".into(),
            remote_port: 1,
            local_port: 1,
            keepalive: true,
        };
        // Ausgeschaltet, damit der Test keinen UDP-Port öffnet; der Grund
        // „keine Soundkarte“ geht vor „ausgeschaltet“.
        other.ports[0].enabled = false;
        t.r.apply(sound_settings(vec![sc_port(11), modem_port(12, 11)]))
            .await;
        assert_eq!(t.fake.opened_ids().len(), 2);
        t.events();
        t.r.apply(other).await;
        assert!(!t.r.engine.ports.contains_key(&PortId(12)));
        assert_eq!(t.fake.closed_of(2).len(), 2);
        let ev = t.events();
        assert_eq!(off_count(&ev, 12), 1);
        assert!(debug_texts(&ev, 12)
            .iter()
            .any(|t| t.contains("keine Soundkarte")));
    }

    #[tokio::test(start_paused = true)]
    async fn retry_member_restarts_channel() {
        let mut t = R::start(sound_settings(vec![sc_port(11), modem_port(12, 11)])).await;
        let (g11, g12) = (t.generation(11), t.generation(12));
        t.r.retry_port(PortId(12)).await.unwrap();
        assert_eq!(t.fake.opened_ids().len(), 2);
        assert_eq!(t.fake.closed_of(1).len(), 2);
        assert!(t.generation(11) > g11 && t.generation(12) > g12);
    }

    /// Schließen eines Mitglieds schließt den ganzen Kanal: alle Sender im
    /// selben Augenblick, damit die Frist des Kanal-Threads (ab dem letzten
    /// Sender) sofort beginnt.
    #[tokio::test(start_paused = true)]
    async fn closing_member_drops_whole_channel_at_once() {
        let mut t = R::start(sound_settings(vec![sc_port(11), modem_port(12, 11)])).await;
        let t0 = tokio::time::Instant::now();
        t.r.close_port(PortId(12)).await;
        assert!(t.r.engine.ports.is_empty());
        let closed = t.fake.closed_of(1);
        assert_eq!(closed.len(), 2);
        assert!(closed.iter().all(|c| c.1 == t0), "{closed:?}");
        // Die Weiterleitungen endeten ohne Wartefrist.
        assert_eq!(tokio::time::Instant::now(), t0);
    }

    /// Programmende: auch hier gehen alle Sender eines Kanals gemeinsam zu.
    #[tokio::test(start_paused = true)]
    async fn exit_closes_channels_whole() {
        let mut t = R::start(sound_settings(vec![
            sc_port(11),
            modem_port(12, 11),
            sc_port(21),
            modem_port(22, 21),
        ]))
        .await;
        assert_eq!(t.fake.opened_ids().len(), 2);
        let t0 = tokio::time::Instant::now();
        t.r.close_serial_ports().await;
        assert!(t.r.engine.ports.is_empty());
        for n in [1, 2] {
            let closed = t.fake.closed_of(n);
            assert_eq!(closed.len(), 2, "{closed:?}");
            assert!(closed.iter().all(|c| c.1 == t0), "{closed:?}");
        }
        assert_eq!(tokio::time::Instant::now(), t0);
    }

    // ---- Externe Modems ----

    use hamterm_transport::{ExtModemCmd, ExtModemEvent};

    /// Ersatz für `spawn_ext_modem`: merkt sich die Konfigurationen; der Test
    /// bekommt Auftragsempfänger und Ereignissender jedes geöffneten Ports.
    #[derive(Clone, Default)]
    struct FakeExt {
        opened: Arc<Mutex<Vec<ExtModemConfig>>>,
        #[allow(clippy::type_complexity)]
        ends: Arc<
            Mutex<
                Vec<(
                    mpsc::UnboundedReceiver<ExtModemCmd>,
                    mpsc::Sender<PortEvent>,
                )>,
            >,
        >,
    }

    impl FakeExt {
        fn opener(&self) -> ExtOpener {
            let me = self.clone();
            Box::new(move |cfg| {
                let me = me.clone();
                Box::pin(async move {
                    let (tx, crx) = mpsc::unbounded_channel();
                    let (etx, rx) = mpsc::channel(64);
                    let id = cfg.id;
                    me.opened.lock().unwrap().push(cfg);
                    me.ends.lock().unwrap().push((crx, etx));
                    ExtModemHandle { id, tx, rx }
                })
            })
        }
    }

    fn ext_port(id: u32) -> PortSettings {
        serde_json::from_value(serde_json::json!({
            "id": id, "name": format!("KW{id}"),
            "kind": {"type": "external_modem", "modem": "ardop", "ptt": "none"}
        }))
        .unwrap()
    }

    fn ext_settings(accept: crate::settings::AcceptMode) -> Settings {
        let mut s = Settings {
            ports: vec![ext_port(5)],
            ..Settings::default()
        };
        s.set_single_call_on("OE2WAO", 0, PortId(5));
        s.incoming.accept = accept;
        s.sanitize();
        s
    }

    async fn ext_start(s: Settings) -> (R, FakeExt) {
        let fake = FakeExt::default();
        let (etx, events) = broadcast::channel(1024);
        let (port_tx, port_rx) = mpsc::unbounded_channel();
        let mut r = Runner::new(
            Engine::new(s, etx, None, None),
            port_tx,
            FakeSound::default().opener(),
        );
        r.ext_open = fake.opener();
        r.open_missing().await;
        let t = R {
            r,
            fake: FakeSound::default(),
            events,
            _port_rx: port_rx,
        };
        (t, fake)
    }

    fn msg(t: &R, id: u32, event: PortEvent) -> PortMsg {
        PortMsg {
            port: PortId(id),
            generation: t.generation(id),
            event: Some(event),
        }
    }

    #[tokio::test]
    async fn ext_modem_opens_with_listen_and_routes_events() {
        use crate::settings::AcceptMode;
        let (mut t, fake) = ext_start(ext_settings(AcceptMode::All)).await;
        {
            let opened = fake.opened.lock().unwrap();
            assert_eq!(opened.len(), 1);
            assert_eq!(opened[0].calls[0], "OE2WAO");
        }
        assert!(matches!(
            t.r.engine.ports[&PortId(5)].tx,
            PortTx::ExtModem(_)
        ));
        t.r.port_msg(msg(&t, 5, PortEvent::Up));
        let ev = t.events();
        assert!(ev.iter().any(|e| matches!(
            e,
            Event::PortExtModem { id, state } if *id == PortId(5) && state.remote.is_none()
        )));
        // Ausgehend verbinden: der Auftrag geht an den Treiber.
        let reply = t.r.engine.connect(PortId(5), 1, "N1BOX", &[]).unwrap();
        let CommandReply::Session(sid) = reply else {
            panic!("{reply:?}");
        };
        let cmd = fake.ends.lock().unwrap()[0].0.try_recv().unwrap();
        assert_eq!(
            cmd,
            ExtModemCmd::Connect {
                local: "OE2WAO".into(),
                remote: "N1BOX".into()
            }
        );
        let connected = ExtModemEvent::Connected {
            remote: "N1BOX".into(),
            bandwidth: Some(500),
            session: 1,
        };
        t.r.port_msg(msg(&t, 5, PortEvent::ExtModem(connected)));
        let ev = t.events();
        assert!(ev.iter().any(|e| matches!(
            e,
            Event::SessionState { id, state: hamterm_ax25::LinkState::Connected, .. } if *id == sid
        )));
        // Modem nicht erreichbar, Reihenfolge wie vom Treiber (PTT aus,
        // dann `Down`, kein `Disconnected`): die Sitzung endet.
        t.r.port_msg(msg(&t, 5, PortEvent::Transmit(false)));
        t.r.port_msg(msg(
            &t,
            5,
            PortEvent::Down {
                reason: "weg".into(),
            },
        ));
        let ev = t.events();
        assert!(ev.iter().any(|e| matches!(
            e,
            Event::SessionState {
                id,
                reason: Some(hamterm_ax25::DisconnectReason::Timeout),
                ..
            } if *id == sid
        )));
        assert!(debug_texts(&ev, 5).contains(&"Verbindung zum Modem verloren".to_string()));
    }

    /// Die globale Annahme-Regel gehört zur Init-Folge (`LISTEN`): ändert
    /// sie sich, startet der Port neu; Link-Parameter allein nicht.
    #[tokio::test(start_paused = true)]
    async fn ext_modem_restarts_when_accept_rule_changes() {
        use crate::settings::AcceptMode;
        let mut on = ext_settings(AcceptMode::All);
        if let PortKind::ExternalModem { listen, .. } = &mut on.ports[0].kind {
            *listen = true;
        }
        let (mut t, fake) = ext_start(on.clone()).await;
        assert!(fake.opened.lock().unwrap()[0].listen);
        let mut paclen = on.clone();
        paclen.ports[0].link.paclen = 100;
        t.r.apply(paclen).await;
        assert_eq!(fake.opened.lock().unwrap().len(), 1);
        let mut none = on.clone();
        none.incoming.accept = AcceptMode::None;
        t.r.apply(none).await;
        let opened = fake.opened.lock().unwrap();
        assert_eq!(opened.len(), 2);
        assert!(!opened[1].listen);
    }

    #[test]
    fn reconnect_text_is_general_for_kiss_tcp() {
        let tcp = PortKind::KissTcp {
            host: "127.0.0.1".into(),
            port: 8001,
            channel: 0,
            tnc: Default::default(),
        };
        let t = reconnect_text(&tcp, "keine Antwort von 127.0.0.1:8001 innerhalb von 5 s");
        assert!(t.starts_with("keine Antwort"), "{t}");
        assert!(t.contains("Direwolf") && t.contains("TCP-Port"), "{t}");
        let serial = PortKind::KissSerial {
            device: "COM5".into(),
            baud: 9600,
            channel: 0,
            init: Default::default(),
            init_lines: vec![],
            exit_kiss: false,
            data_band: 0,
            tnc: Default::default(),
        };
        assert_eq!(
            reconnect_text(&serial, "Gerät COM5 nicht gefunden"),
            "Gerät COM5 nicht gefunden"
        );
    }
}
