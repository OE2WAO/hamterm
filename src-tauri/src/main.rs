#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod callmove;
mod commands;
mod mail;
mod modem_confirm;
mod winlink;

use commands::{AppState, VaultCredentials};
use hamterm_app::diagnostics::{self, LogLevel, TARGET_APP};
use hamterm_app::journal::spawn_journal;
use hamterm_app::settings::Settings;
use hamterm_app::tabs::{TabStore, FLUSH_INTERVAL};
use hamterm_app::vault::{system_protector, Vault};
use hamterm_app::EngineOptions;
use std::sync::{Arc, Mutex};
use tauri::{Manager, RunEvent};

/// Höchstwartezeit beim Programmende für das Trennen aller Verbindungen und
/// die Ausstiegsfolge serieller TNCs bzw. das Ausschalten der PTT einer
/// Soundkarte (Fenster ist dann schon geschlossen;
/// ohne serielle Ports endet es nach gut 150 ms).
const EXIT_DISCONNECT_WAIT: std::time::Duration = std::time::Duration::from_secs(6);
/// Höchstwartezeit beim Programmende für den Abschluss des Journals.
const EXIT_JOURNAL_WAIT: std::time::Duration = std::time::Duration::from_secs(1);

/// Abstand, in dem die Kachelablage auf ihre Größengrenze gebracht wird.
const TILES_CLEANUP_INTERVAL: std::time::Duration = std::time::Duration::from_secs(3600);

/// Hauptfenster wiederherstellen, zeigen und in den Vordergrund holen
/// (zweiter Programmstart). Fehler sind belanglos.
fn focus_main_window(app: &tauri::AppHandle) {
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.unminimize();
        let _ = w.show();
        let _ = w.set_focus();
    }
}

fn main() {
    // WebKitGTK: Der DMABUF-Renderer führt auf manchen Treibern (u. a. Pi,
    // NVIDIA) zu leerem Fenster. Als Erstes setzen, bevor ein Thread läuft
    // (Edition 2021: `set_var` ist dort noch safe; bei Wechsel auf 2024 in
    // `unsafe` mit SAFETY-Kommentar fassen).
    #[cfg(target_os = "linux")]
    if std::env::var_os("WEBKIT_DISABLE_DMABUF_RENDERER").is_none() {
        std::env::set_var("WEBKIT_DISABLE_DMABUF_RENDERER", "1");
    }
    tauri::Builder::default()
        // Als erstes Plugin (Vorgabe des Plugins): Ein zweiter Start endet
        // sofort und holt stattdessen das laufende Fenster nach vorn. Sonst
        // schlösse er beim Start die offenen Protokolleinträge des ersten.
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            focus_main_window(app);
        }))
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_notification::init())
        .plugin(tauri_plugin_dialog::init())
        // Kartenkacheln: `hamtile://localhost/<map>/<z>/<x>/<y>` (Windows:
        // `http://hamtile.localhost/…`). Ablage oder Abruf blockieren, daher
        // außerhalb des Haupt-Threads.
        .register_asynchronous_uri_scheme_protocol("hamtile", |ctx, request, responder| {
            let app = ctx.app_handle().clone();
            let uri = request.uri().to_string();
            tauri::async_runtime::spawn_blocking(move || {
                let state = app.try_state::<AppState>();
                responder.respond(commands::tile_response(state.as_deref(), &uri));
            });
        })
        .setup(|app| {
            // Der Start blockiert nicht: `start` legt nur den Engine-Thread an.
            let dirs = directories::ProjectDirs::from("at", "oe2wao", "hamterm");
            let dir = dirs
                .as_ref()
                .map(|d| d.config_dir().to_path_buf())
                .unwrap_or_else(|| std::path::PathBuf::from("."));
            // Datenordner (Protokoll, Sicherungen vor dem Einspielen).
            let data_dir = dirs
                .as_ref()
                .map(|d| d.data_local_dir().to_path_buf())
                .unwrap_or_else(|| std::path::PathBuf::from("."));
            // Protokoll vor dem Laden der Einstellungen (Stufe Info), danach
            // auf die eingestellte Stufe. Ohne Datei läuft hamterm weiter.
            let logs_dir = data_dir.join("logs");
            let log = match diagnostics::init_logging(&logs_dir, LogLevel::Info) {
                Ok(l) => Some(l),
                Err(e) => {
                    eprintln!("{e}");
                    None
                }
            };
            tracing::info!(
                target: TARGET_APP,
                "hamterm {} gestartet ({} {}), Einstellungen {}, Daten {}",
                env!("CARGO_PKG_VERSION"),
                std::env::consts::OS,
                std::env::consts::ARCH,
                dir.display(),
                data_dir.display()
            );
            // Zwischenordner der Bildaufbereitung: alte Dateien wegräumen.
            commands::sweep_image_temp();
            let (mut settings, migrated) = Settings::load_migrating(&dir);
            if let Some(note) = &settings.load_note {
                tracing::warn!(target: TARGET_APP, "{note}");
            }
            // Alte Einstellungen übernommen: einmal im neuen Format speichern,
            // sonst erscheint der Übernahme-Hinweis bei jedem Start.
            if migrated {
                if let Err(e) = settings.save(&dir) {
                    tracing::warn!(
                        target: TARGET_APP,
                        "Übernommene Einstellungen nicht gespeichert: {e}"
                    );
                }
            }
            if let Some(l) = &log {
                l.set_level(settings.diagnostics.log_level);
            }
            diagnostics::install_panic_hook(logs_dir.clone(), env!("CARGO_PKG_VERSION"));
            // Absturzberichte seit dem letzten Start: Hinweis (einmal).
            let crash_notes: Vec<String> = diagnostics::crashes_since_last_start(&logs_dir)
                .iter()
                .filter_map(|p| p.file_name().map(|n| n.to_string_lossy().into_owned()))
                .collect();
            if !crash_notes.is_empty() {
                tracing::warn!(
                    target: TARGET_APP,
                    "Absturzberichte seit dem letzten Start: {}",
                    crash_notes.join(", ")
                );
            }
            diagnostics::mark_start(&logs_dir);
            // Unterbrochenes Einspielen melden und dessen Reste wegräumen
            // (Klartext-Kopien der Datenbank). Beim Start läuft kein
            // Einspielen; nur ältere Reste, falls ein zweites hamterm läuft.
            let restore_interrupted = hamterm_app::backup::take_restore_interrupted(&data_dir);
            if restore_interrupted {
                tracing::warn!(target: TARGET_APP, "Ein Einspielen wurde unterbrochen");
            }
            let safety_dir = commands::safety_dir(&data_dir);
            for p in hamterm_app::backup::sweep_leftovers(
                &[dir.as_path(), safety_dir.as_path()],
                hamterm_app::backup::LEFTOVER_AGE,
                std::time::SystemTime::now(),
            ) {
                tracing::info!(target: TARGET_APP, "Rest entfernt: {}", p.display());
            }
            let startup_notes =
                commands::startup_note_keys(restore_interrupted, !crash_notes.is_empty());
            // Der Tresor wird erst beim ersten Zugriff gelesen; den Schlüssel
            // lädt ein Hintergrund-Thread vorab, damit eine Entsperr-Abfrage
            // des Schlüsselbunds beim Start erscheint und nicht mitten in einer
            // Anmeldung.
            let vault = Arc::new(Mutex::new(Vault::new(dir.clone(), system_protector())));
            commands::spawn_background_preload(&vault);
            // Eigener Stationsschlüssel (hamterm-Modus Version 3): beim ersten
            // Start erzeugen; scheitert es, läuft der Modus höchstens mit Version 2.
            commands::spawn_station_key_ensure(
                &vault,
                settings.calls.iter().map(|c| c.call.clone()).collect(),
            );
            // Anmeldedaten aus der Zeit vor mehreren Rufzeichen gehören dem
            // Standard-Rufzeichen der ersten Übernahme (in der Datenbank
            // gemerkt; wiederholbar; Tresor im Hintergrund wegen einer
            // möglichen Entsperr-Abfrage). Das Standard-Rufzeichen, weil es
            // damals das einzige war.
            let login_owner = settings.default_call().unwrap_or("").to_string();
            // Ohne nutzbare Datenbank laufen Terminal und Monitor weiter
            // (ohne Journal); die Befehle melden dann den Fehlertext.
            let (engine, db, journal) = match commands::open_databases(&dir) {
                Ok((journal_db, commands_db, engine_db)) => {
                    if let Some(owner) =
                        commands::migrate_db_logins(Some(&commands_db), &login_owner)
                    {
                        commands::spawn_vault_login_migration(&vault, owner);
                    }
                    // Mail-Spiegel aus der Zeit vor Mail je Rufzeichen dem
                    // Rufzeichen zuordnen, bevor der Läufer abgleicht.
                    mail::assign_mail_rows(&commands_db, &settings);
                    // Erst wenn die Zeilen ein Ziel haben, darf das gespeicherte
                    // Umstellungs-Ziel weg (sonst überlebt es bis zum nächsten Start).
                    if mail::settle_pending_mail_owner(&commands_db, &mut settings) {
                        if let Err(e) = settings.save(&dir) {
                            tracing::warn!(
                                target: TARGET_APP,
                                "Einstellungen nach Mail-Zuordnung nicht gespeichert: {e}"
                            );
                        }
                    }
                    let journal = spawn_journal(journal_db);
                    // Eigene Verbindung für APRS (Frames, Nachrichten); scheitert
                    // sie, läuft APRS nur im Speicher.
                    let aprs_db = hamterm_app::store::Store::open(&dir.join(commands::DB_FILE))
                        .map_err(|e| {
                            tracing::warn!(
                                target: TARGET_APP,
                                "APRS-Ablage nicht verfügbar: {e}"
                            )
                        })
                        .ok();
                    let engine = hamterm_app::start_with(
                        settings.clone(),
                        EngineOptions {
                            journal: Some(journal.sender()),
                            directory: Some(commands::engine_directory(Some(engine_db))),
                            credentials: Some(Box::new(VaultCredentials(vault.clone()))),
                            transfer_timeout_ms: None,
                            aprs: aprs_db.map(|d| Box::new(d) as _),
                        },
                    );
                    (engine, Ok(commands_db), Some(journal))
                }
                Err(e) => {
                    eprintln!("Datenbank nicht verfügbar: {e}");
                    tracing::error!(target: TARGET_APP, "Datenbank nicht verfügbar: {e}");
                    // Auch ohne Datenbank ein Verzeichnis übergeben (`Unavailable`).
                    let engine = hamterm_app::start_with(
                        settings.clone(),
                        EngineOptions {
                            journal: None,
                            directory: Some(commands::engine_directory(None)),
                            credentials: Some(Box::new(VaultCredentials(vault.clone()))),
                            transfer_timeout_ms: None,
                            aprs: None,
                        },
                    );
                    (engine, Err(e), None)
                }
            };
            let engine = Arc::new(engine);
            // Schreibfehler des Protokolls einmal im Monitor (Debug) melden.
            // Ohne Warten auf die Engine; die Meldung, die die Engine dann
            // selbst protokolliert, löst keine weitere aus.
            if let Some(l) = &log {
                let weak = Arc::downgrade(&engine);
                l.set_error_notifier(Box::new(move |msg| {
                    if let Some(e) = weak.upgrade() {
                        let _ = e.post(hamterm_app::Command::DebugNote(msg));
                    }
                }));
            }
            // Schreibfehler des Verbindungsprotokolls (z. B. Platte voll,
            // Datenbank gesperrt) einmal je Fehlerserie in der Oberfläche
            // melden. Frühe Meldungen spielt das erste `subscribe` nach.
            if let Some(j) = &journal {
                let weak = Arc::downgrade(&engine);
                j.set_error_notifier(Box::new(move |msg| {
                    if let Some(e) = weak.upgrade() {
                        let _ = e.post(hamterm_app::Command::ReportError(msg));
                    }
                }));
            }
            // Offene Tabs: Schnappschüsse der Oberfläche alle 30 s schreiben
            // (und beim Programmende, siehe unten).
            let tabs = Arc::new(TabStore::new(&data_dir, settings.terminal.restore_tabs));
            {
                let tabs = Arc::downgrade(&tabs);
                std::thread::Builder::new()
                    .name("tabs".into())
                    .spawn(move || loop {
                        std::thread::sleep(FLUSH_INTERVAL);
                        let Some(t) = tabs.upgrade() else { break };
                        if let Err(e) = t.flush() {
                            tracing::warn!(target: TARGET_APP, "{e}");
                        }
                    })
                    .ok();
            }
            app.manage(AppState::new(
                engine,
                settings,
                dir,
                data_dir,
                vault,
                db,
                journal,
                log,
                startup_notes,
                tabs,
            ));
            // Kachelablage: Größengrenze beim Start und danach stündlich
            // einhalten (im Hintergrund, der Start wartet nicht).
            {
                let tiles = Arc::downgrade(&app.state::<AppState>().tiles);
                std::thread::Builder::new()
                    .name("tiles-cleanup".into())
                    .spawn(move || loop {
                        let Some(t) = tiles.upgrade() else { break };
                        t.cleanup();
                        drop(t);
                        std::thread::sleep(TILES_CLEANUP_INTERVAL);
                    })
                    .ok();
            }
            // Mail-Abgleich im Hintergrund (Intervall oder „Jetzt abgleichen“).
            mail::spawn_runner(app.handle().clone());
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            commands::get_settings,
            commands::save_settings,
            commands::preview_ssid,
            commands::render_text_preview,
            commands::connect,
            commands::send,
            commands::disconnect,
            commands::fetch_peer_info,
            commands::retry_port,
            commands::beacon_send,
            commands::beacon_stop,
            commands::trace_start,
            commands::trace_stop,
            commands::serial_ports,
            commands::audio_devices,
            commands::device_fingerprint,
            commands::update_status,
            commands::update_check,
            commands::update_ack,
            commands::update_skip,
            commands::cm108_devices,
            commands::start_capture,
            commands::stop_capture,
            commands::open_url,
            commands::start_events,
            commands::request_attention,
            commands::set_unread_title,
            commands::show_notification,
            commands::store_status,
            commands::list_stations,
            commands::get_station,
            commands::station_logins,
            commands::save_station_login,
            commands::save_station,
            commands::ensure_path_contacts,
            commands::delete_station,
            commands::vault_status,
            commands::set_station_secret,
            commands::reveal_station_secret,
            commands::reset_vault,
            commands::station_key_info,
            commands::export_station_key,
            commands::import_station_key,
            commands::station_key_file_protected,
            commands::rotate_station_key,
            commands::group_keys,
            commands::create_group_key,
            commands::import_group_key_text,
            commands::import_group_key_file,
            commands::group_key_text,
            commands::group_key_qr,
            commands::export_group_key,
            commands::delete_group_key,
            commands::peer_keys,
            commands::set_peer_key_status,
            commands::encryption_request,
            commands::encryption_answer,
            commands::encryption_off,
            commands::confirm_plaintext,
            commands::remove_peer_key,
            commands::station_info,
            commands::query_log,
            commands::create_backup,
            commands::create_diagnostics,
            commands::inspect_backup,
            commands::restore_backup,
            callmove::export_call,
            callmove::preview_call_import,
            callmove::import_call,
            commands::list_safety_backups,
            commands::open_data_folder,
            commands::send_file,
            commands::abort_transfer,
            commands::file_info,
            commands::prepare_image,
            commands::save_pasted_image,
            commands::paste_clipboard_image,
            commands::default_download_dir,
            commands::reveal_file,
            commands::discard_partial,
            commands::partial_image,
            commands::vault_available,
            commands::startup_notes,
            commands::load_tabs,
            commands::put_tabs,
            mail::mail_list,
            mail::mail_get,
            mail::mail_attachment_save,
            mail::mail_attachment_preview,
            mail::mail_mark_read,
            mail::mail_mark_all_read,
            mail::mail_headers,
            mail::mail_last_dist,
            mail::mail_delete,
            mail::mail_queue,
            mail::mail_draft_save,
            mail::mail_draft_get,
            mail::mail_draft_delete,
            mail::mail_draft_move,
            mail::mail_files_info,
            mail::mail_queue_encrypted,
            mail::mail_encrypt_target,
            mail::mail_decrypt,
            mail::mail_update_outbox,
            mail::mail_sync_now,
            mail::mail_route_set_enabled,
            mail::mail_radio_abort,
            mail::mail_request_fetch,
            mail::mail_cancel_fetch,
            mail::mail_request_gap,
            mail::mail_board_full,
            mail::mail_board_full_start,
            mail::mail_gaps,
            mail::mail_status,
            mail::mail_overview,
            mail::mail_count_call,
            mail::mail_groups,
            mail::mail_subscribe,
            mail::mail_load_older,
            mail::mail_check_login,
            winlink::winlink_sync_now,
            winlink::winlink_check,
            winlink::winlink_abort,
            winlink::winlink_set_password,
            winlink::winlink_has_password,
            winlink::winlink_status,
            winlink::winlink_queue,
            mail::sevenplus_check,
            mail::sevenplus_collect,
            mail::sevenplus_plan,
            mail::sevenplus_send,
            commands::aprs_stations,
            commands::aprs_track_frames,
            commands::aprs_messages,
            commands::aprs_send,
            commands::aprs_bulletin_preview,
            commands::aprs_bulletins,
            commands::aprs_bulletin_send,
            commands::aprs_bulletin_action,
            commands::aprs_object_preview,
            commands::aprs_objects,
            commands::aprs_object_send,
            commands::aprs_object_action,
            commands::aprs_msg_action,
            commands::aprs_mark_read,
            commands::aprs_bulletins_read,
            commands::aprs_delete_peer,
            commands::aprs_routes,
            commands::aprs_set_route,
            commands::aprs_beacon_now,
            commands::aprs_beacon_pause,
            commands::aprs_passcode_check,
            commands::aprs_net_status,
            commands::aprs_beacon_status,
            commands::aprs_net_relogin,
            commands::tile_get,
            commands::aprs_elevation,
            commands::aprs_elevations,
            commands::aprs_wx_history,
            commands::aprs_track_history,
            commands::aprs_heard_paths,
            commands::aprs_net_view,
            commands::map_folders,
            commands::srtm_open_folder,
            commands::tile_reload,
            commands::tile_check,
            commands::tile_usage,
            commands::tile_clear,
            commands::tile_open_folder,
            commands::tile_status,
        ])
        .build(tauri::generate_context!())
        .expect("Fehler beim Starten von hamterm")
        .run(|app, event| {
            // Programmende (letztes Fenster geschlossen): laufende
            // Verbindungen mit DISC beenden, damit die Gegenstelle keine
            // verwaiste Verbindung behält, serielle TNCs ausschalten. Ohne
            // Rückfrage, höchstens 6 s.
            // Danach das Journal abschließen (offene Einträge: Programmende).
            if let RunEvent::Exit = event {
                if let Some(state) = app.try_state::<AppState>() {
                    // Mail-Läufer beenden (ein laufender Abgleich endet mit dem Prozess).
                    state.mail.stop();
                    let _ = state
                        .engine
                        .command_timeout(hamterm_app::Command::DisconnectAll, EXIT_DISCONNECT_WAIT);
                    if let Err(e) = state.tabs.flush() {
                        tracing::warn!(target: TARGET_APP, "{e}");
                    }
                    let journal = state.journal.lock().ok().and_then(|mut j| j.take());
                    if let Some(j) = journal {
                        j.finish(EXIT_JOURNAL_WAIT);
                    }
                }
            }
        });
}
