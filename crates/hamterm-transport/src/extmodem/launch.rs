//! Startet auf Wunsch das Modemprogramm (ardopcf, VARA) vor dem Verbinden.

use std::io;
use std::path::Path;
use std::process::Stdio;
use std::time::Duration;

use tokio::net::TcpStream;
use tokio::process::{Child, Command};
use tokio::time::Instant;

use super::ExtModemConfig;

/// Höchstdauer eines einzelnen Verbindungsversuchs zum Befehlsport (Windows
/// braucht für „abgelehnt“ etwa 2 s).
const PROBE_TIMEOUT: Duration = Duration::from_secs(1);
/// Pause zwischen den Versuchen, während das Programm startet.
const PROBE_PAUSE: Duration = Duration::from_millis(100);

/// Teilt die Argumente wie eine Shell an Leerraum, `"…"` hält zusammen (ohne
/// Gegenstück bis zum Ende), `{port}` wird zum Befehlsport. Sonst gibt es keine
/// Sonderzeichen, damit Windows-Pfade bleiben, wie sie sind.
pub fn expand_args(args: &str, port: u16) -> Vec<String> {
    let mut out = Vec::new();
    let mut current: Option<String> = None;
    let mut quoted = false;
    for c in args.chars() {
        if c == '"' {
            quoted = !quoted;
            current.get_or_insert_with(String::new);
        } else if c.is_whitespace() && !quoted {
            out.extend(current.take());
        } else {
            current.get_or_insert_with(String::new).push(c);
        }
    }
    out.extend(current);
    let port = port.to_string();
    out.iter().map(|a| a.replace("{port}", &port)).collect()
}

/// Startet das Programm aus `cfg`, falls eines eingetragen ist und der
/// Befehlsport noch nicht antwortet, und wartet höchstens `wait` auf den Port.
///
/// `Some`: Das Kind gehört dem Aufrufer; beim Verwerfen wird es beendet.
pub(crate) async fn ensure_running(
    cfg: &ExtModemConfig,
    wait: Duration,
) -> io::Result<Option<Child>> {
    let program = unquoted(cfg.program.trim());
    if program.is_empty() || answers(&cfg.host, cfg.port, PROBE_TIMEOUT).await {
        return Ok(None);
    }
    let mut child = spawn(program, &expand_args(&cfg.args, cfg.port))?;
    // Scheitert der Start oder wird er abgebrochen, endet auch die Gruppe.
    #[cfg(unix)]
    let mut guard = GroupGuard(child.id());
    await_port(&mut child, program, &cfg.host, cfg.port, wait).await?;
    #[cfg(unix)]
    {
        guard.0 = None;
    }
    Ok(Some(child))
}

/// Schickt `signal` an die Prozessgruppe `pgid`. `false`: nicht zugestellt,
/// etwa weil die Gruppe leer ist.
#[cfg(unix)]
pub(crate) fn signal_group(pgid: u32, signal: &str) -> bool {
    std::process::Command::new("kill")
        .args([&format!("-{signal}"), "--", &format!("-{pgid}")])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|s| s.success())
}

/// Beendet beim Verwerfen die Prozessgruppe: `kill_on_drop` trifft nur das
/// Kind selbst, etwa `wine`, nicht aber VARA darunter.
#[cfg(unix)]
struct GroupGuard(Option<u32>);

#[cfg(unix)]
impl Drop for GroupGuard {
    fn drop(&mut self) {
        // Nie an eine leere Gruppe: Die Nummer kann neu vergeben sein.
        if let Some(pgid) = self.0.filter(|&pgid| signal_group(pgid, "0")) {
            signal_group(pgid, "KILL");
        }
    }
}

async fn answers(host: &str, port: u16, limit: Duration) -> bool {
    matches!(
        tokio::time::timeout(limit, TcpStream::connect((host, port))).await,
        Ok(Ok(_))
    )
}

/// Windows liefert „Als Pfad kopieren“ mit Anführungszeichen.
fn unquoted(program: &str) -> &str {
    program
        .strip_prefix('"')
        .and_then(|p| p.strip_suffix('"'))
        .map_or(program, str::trim)
}

/// Startet ohne Konsolenfenster und ohne Ein- und Ausgabe.
fn spawn(program: &str, args: &[String]) -> io::Result<Child> {
    let mut cmd = Command::new(program);
    cmd.args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .kill_on_drop(true);
    if let Some(dir) = working_dir(program) {
        cmd.current_dir(dir);
    }
    // Eigene Gruppe, damit beim Beenden auch die Enkel erreicht werden.
    #[cfg(unix)]
    cmd.process_group(0);
    #[cfg(windows)]
    {
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    cmd.spawn().map_err(|e| {
        let text = match e.kind() {
            io::ErrorKind::NotFound => format!("Modemprogramm „{program}“ nicht gefunden"),
            _ => format!("Modemprogramm „{program}“ lässt sich nicht starten: {e}"),
        };
        io::Error::new(e.kind(), text)
    })
}

/// Ordner des Programms: Dort erwarten VARA und ardopcf ihre Dateien. Nur bei
/// vollem Pfad, weil ein relativer sonst nicht mehr gefunden würde.
fn working_dir(program: &str) -> Option<&Path> {
    let path = Path::new(program);
    path.is_absolute().then(|| path.parent()).flatten()
}

/// Wartet, bis der Port antwortet; sonst wird das Kind beendet und abgeholt.
/// Endet das Kind mit einem Fehler, wird nicht weiter gewartet. Ein Ende ohne
/// Fehler zählt nicht: Startskripte enden, bevor das Modem lauscht.
async fn await_port(
    child: &mut Child,
    program: &str,
    host: &str,
    port: u16,
    wait: Duration,
) -> io::Result<()> {
    let deadline = Instant::now() + wait;
    loop {
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() {
            break;
        }
        if answers(host, port, left.min(PROBE_TIMEOUT)).await {
            return Ok(());
        }
        if let Ok(Some(status)) = child.try_wait() {
            if !status.success() {
                // Ohne Code: durch ein Signal beendet (Unix).
                let code = status.code().unwrap_or(-1);
                return Err(io::Error::other(format!(
                    "Modemprogramm „{program}“ beendet sich sofort (Code {code})"
                )));
            }
        }
        tokio::time::sleep_until(deadline.min(Instant::now() + PROBE_PAUSE)).await;
    }
    // Scheitert nur, wenn das Kind schon beendet ist.
    let _ = child.kill().await;
    Err(io::Error::new(
        io::ErrorKind::TimedOut,
        format!("Modemprogramm gestartet, antwortet aber nicht auf Port {port}"),
    ))
}

/// Läuft der Prozess noch? Ein Zombie zählt als beendet: In Containern holt
/// Prozess 1 verwaiste Enkel oft nicht ab, `kill -0` träfe sie dann noch.
#[cfg(all(test, unix))]
pub(crate) fn process_alive(pid: &str) -> bool {
    if let Ok(stat) = std::fs::read_to_string(format!("/proc/{pid}/stat")) {
        // Zustand steht hinter dem Programmnamen in Klammern.
        return !matches!(
            stat.rsplit_once(") ")
                .and_then(|(_, rest)| rest.chars().next()),
            Some('Z' | 'X')
        );
    }
    std::process::Command::new("kill")
        .args(["-0", pid])
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|s| s.success())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::axudp::PortId;
    use crate::extmodem::ExtModemType;
    use crate::soundcard::{PttConfig, PttKind};
    use tokio::net::{TcpListener, TcpSocket};
    use tokio::time::timeout;

    fn cfg(port: u16, program: &str, args: &str) -> ExtModemConfig {
        ExtModemConfig {
            id: PortId(1),
            name: "ARDOP".into(),
            modem: ExtModemType::Ardop,
            host: "127.0.0.1".into(),
            port,
            calls: vec!["N0CALL".into()],
            bandwidth: 500,
            attempts: 5,
            listen: false,
            ptt: PttConfig {
                kind: PttKind::None,
                ..PttConfig::default()
            },
            program: program.into(),
            args: args.into(),
        }
    }

    /// Port, an dem niemand lauscht. Solange der Socket lebt, bekommt ihn auch
    /// kein paralleler Test.
    fn free_port() -> (TcpSocket, u16) {
        let socket = TcpSocket::new_v4().unwrap();
        socket.bind(([127, 0, 0, 1], 0).into()).unwrap();
        let port = socket.local_addr().unwrap().port();
        (socket, port)
    }

    /// Hilfsprogramm, das läuft, aber nie lauscht.
    fn idle_program() -> (&'static str, &'static str) {
        if cfg!(windows) {
            ("cmd", "/c ping -n 6 127.0.0.1")
        } else {
            ("sleep", "5")
        }
    }

    #[test]
    fn args_are_split_and_port_replaced() {
        assert_eq!(
            expand_args("{port} \"USB Audio\" plughw:1,0", 8515),
            ["8515", "USB Audio", "plughw:1,0"]
        );
    }

    #[test]
    fn args_edge_cases() {
        assert!(expand_args("  ", 1).is_empty());
        assert_eq!(expand_args("a \"\"  b", 1), ["a", "", "b"]);
        assert_eq!(
            expand_args("--p=\"tcp {port}\"x C:\\a\\b.exe", 7),
            ["--p=tcp 7x", "C:\\a\\b.exe"]
        );
        // Ohne schließendes Anführungszeichen: der Rest ist ein Argument.
        assert_eq!(expand_args("a \"b c  d", 1), ["a", "b c  d"]);
    }

    #[tokio::test]
    async fn no_program_starts_nothing() {
        let (_held, port) = free_port();
        let c = cfg(port, "  ", "");
        assert!(ensure_running(&c, Duration::from_millis(300))
            .await
            .unwrap()
            .is_none());
    }

    #[tokio::test]
    async fn answering_port_starts_nothing() {
        let l = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let c = cfg(l.local_addr().unwrap().port(), "gibt-es-nicht-hamterm", "");
        assert!(ensure_running(&c, Duration::from_millis(300))
            .await
            .unwrap()
            .is_none());
    }

    #[tokio::test]
    async fn unknown_program_is_not_found() {
        let (_held, port) = free_port();
        let c = cfg(port, "gibt-es-nicht-hamterm", "");
        let e = ensure_running(&c, Duration::from_millis(300))
            .await
            .unwrap_err();
        assert_eq!(e.kind(), io::ErrorKind::NotFound);
        assert_eq!(
            e.to_string(),
            "Modemprogramm „gibt-es-nicht-hamterm“ nicht gefunden"
        );
    }

    #[tokio::test]
    async fn failing_program_is_reported_early() {
        let (p, a) = if cfg!(windows) {
            ("cmd", "/c exit 1")
        } else {
            ("sh", "-c \"exit 1\"")
        };
        let (_held, port) = free_port();
        let c = cfg(port, p, a);
        let e = timeout(
            Duration::from_secs(5),
            ensure_running(&c, Duration::from_secs(30)),
        )
        .await
        .expect("nicht früh gemeldet")
        .unwrap_err();
        assert_eq!(
            e.to_string(),
            format!("Modemprogramm „{p}“ beendet sich sofort (Code 1)")
        );
    }

    #[tokio::test]
    async fn quotes_around_the_program_are_removed() {
        let (_held, port) = free_port();
        let c = cfg(port, " \"gibt-es-nicht-hamterm\" ", "");
        let e = ensure_running(&c, Duration::from_millis(300))
            .await
            .unwrap_err();
        assert_eq!(
            e.to_string(),
            "Modemprogramm „gibt-es-nicht-hamterm“ nicht gefunden"
        );
    }

    #[test]
    fn program_runs_in_its_own_folder() {
        let dir = std::env::temp_dir().join("a b");
        let program = dir.join("ardopcf");
        assert_eq!(working_dir(program.to_str().unwrap()), Some(dir.as_path()));
        // Ohne Ordner (Suchpfad) und relativ bleibt das Verzeichnis, wie es ist.
        assert_eq!(working_dir("ardopcf"), None);
        assert_eq!(working_dir("bin/ardopcf"), None);
    }

    #[tokio::test]
    async fn silent_program_is_an_error() {
        let (_held, port) = free_port();
        let (p, a) = idle_program();
        let e = ensure_running(&cfg(port, p, a), Duration::from_millis(300))
            .await
            .unwrap_err();
        assert_eq!(
            e.to_string(),
            format!("Modemprogramm gestartet, antwortet aber nicht auf Port {port}")
        );
    }

    #[tokio::test]
    async fn silent_program_is_killed_and_reaped() {
        let (_held, port) = free_port();
        let (p, a) = idle_program();
        let mut child = spawn(p, &expand_args(a, port)).unwrap();
        assert!(child.id().is_some());
        await_port(&mut child, p, "127.0.0.1", port, Duration::from_millis(300))
            .await
            .unwrap_err();
        // Nach `wait` hat tokio keine Prozessnummer mehr: beendet und abgeholt.
        assert!(child.id().is_none());
    }

    /// Antwortet das Programm nicht, endet auch, was es selbst gestartet hat.
    #[cfg(unix)]
    #[tokio::test]
    async fn start_timeout_reaches_grandchildren() {
        let (_held, port) = free_port();
        let marker =
            std::env::temp_dir().join(format!("hamterm-group-{}-{port}", std::process::id()));
        let args = format!("-c \"sleep 300 & echo $! > '{}'; wait\"", marker.display());
        ensure_running(&cfg(port, "sh", &args), Duration::from_millis(500))
            .await
            .unwrap_err();
        // Auf langsamen Rechnern steht die Nummer erst später in der Datei.
        let pid = timeout(Duration::from_secs(3), async {
            loop {
                match std::fs::read_to_string(&marker) {
                    Ok(s) if s.ends_with('\n') => break s.trim().to_string(),
                    _ => tokio::time::sleep(Duration::from_millis(20)).await,
                }
            }
        })
        .await;
        let _ = std::fs::remove_file(&marker);
        let pid = pid.expect("Enkel hat seine Nummer nicht geschrieben");
        timeout(Duration::from_secs(3), async {
            while process_alive(&pid) {
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
        })
        .await
        .expect("Enkel läuft noch");
    }
}
