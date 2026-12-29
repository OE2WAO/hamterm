//! KISS über TCP: TCP-Client zu einem TNC wie Direwolf (Vorgabe `127.0.0.1:8001`).
//!
//! Bei Fehler oder Abbruch meldet der Port `PortEvent::Down` und verbindet
//! selbsttätig neu (erst nach [`RECONNECT_MIN`], dann mit verdoppeltem Abstand
//! bis [`RECONNECT_MAX`]; nach erfolgreichem Aufbau wieder ab dem Minimum).
//! Während der Port getrennt ist, werden gesendete Frames verworfen; der
//! AX.25-Kern wiederholt ohnehin.

use crate::axudp::{should_report, LiveParams, PortEvent, PortHandle, PortId};
use crate::kiss::{kiss_encode, kiss_param_frames, KissDecoder, KissItem, TncParams};
use std::future::Future;
use std::io;
use std::pin::Pin;
use std::sync::Arc;
use std::time::Duration;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::sync::{mpsc, watch, Mutex};
use tokio::task::JoinHandle;

/// Erster Abstand bis zum Neuverbinden.
pub const RECONNECT_MIN: Duration = Duration::from_secs(2);
/// Größter Abstand bis zum Neuverbinden.
pub const RECONNECT_MAX: Duration = Duration::from_secs(30);
/// Frist für den Verbindungsaufbau (inklusive Namensauflösung).
pub const CONNECT_TIMEOUT: Duration = Duration::from_secs(5);

#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct KissTcpConfig {
    pub id: PortId,
    pub host: String,
    pub port: u16,
    /// KISS-Kanal 0–15.
    pub channel: u8,
    /// TNC-Parameter, nach jedem Verbindungsaufbau gesendet; `None`: die von Direwolf.
    #[cfg_attr(feature = "serde", serde(default))]
    pub tnc: Option<TncParams>,
}

/// Zeiten des Neuverbindens; nur für Tests von den Vorgaben abweichend.
#[doc(hidden)]
#[derive(Clone, Copy, Debug)]
pub struct KissTcpTiming {
    pub reconnect_min: Duration,
    pub reconnect_max: Duration,
    pub connect_timeout: Duration,
}

impl Default for KissTcpTiming {
    fn default() -> Self {
        Self {
            reconnect_min: RECONNECT_MIN,
            reconnect_max: RECONNECT_MAX,
            connect_timeout: CONNECT_TIMEOUT,
        }
    }
}

/// Lesende Hälfte einer Verbindung zum TNC.
type BoxRead = Box<dyn AsyncRead + Send + Unpin>;
/// Schreibende Hälfte einer Verbindung zum TNC.
type BoxWrite = Box<dyn AsyncWrite + Send + Unpin>;
/// Ein Verbindungsversuch; in Tests austauschbar.
type ConnectFuture = Pin<Box<dyn Future<Output = io::Result<(BoxRead, BoxWrite)>> + Send>>;

/// Startet den Port-Task. Er endet, wenn alle Sender (`tx`) geschlossen sind
/// oder der Ereignis-Empfänger (`rx`) verworfen wurde.
///
/// KISS über TCP kennt keine Authentifizierung: Wer den TCP-Port erreicht,
/// kann senden und mithören.
pub async fn spawn_kiss_tcp(cfg: KissTcpConfig) -> PortHandle {
    spawn_kiss_tcp_with(cfg, KissTcpTiming::default()).await
}

/// Wie [`spawn_kiss_tcp`], mit eigenen Zeiten (für Tests).
#[doc(hidden)]
pub async fn spawn_kiss_tcp_with(cfg: KissTcpConfig, timing: KissTcpTiming) -> PortHandle {
    let (host, port) = (cfg.host.clone(), cfg.port);
    spawn_task(cfg, timing, move || tcp_connect(host.clone(), port)).0
}

/// Baut die TCP-Verbindung auf (`TCP_NODELAY`) und teilt sie in zwei Hälften.
fn tcp_connect(host: String, port: u16) -> ConnectFuture {
    Box::pin(async move {
        let stream = TcpStream::connect((host.as_str(), port)).await?;
        let _ = stream.set_nodelay(true);
        let (r, w) = stream.into_split();
        Ok((Box::new(r) as BoxRead, Box::new(w) as BoxWrite))
    })
}

/// Startet `run` mit beliebigem Verbindungsaufbau; liefert auch das
/// `JoinHandle`, damit Tests einen Abbruch durch Panik erkennen.
fn spawn_task<C>(
    cfg: KissTcpConfig,
    timing: KissTcpTiming,
    connect: C,
) -> (PortHandle, JoinHandle<()>)
where
    C: FnMut() -> ConnectFuture + Send + 'static,
{
    let (tx, tx_rx) = mpsc::channel::<Vec<u8>>(64);
    let (ev_tx, rx) = mpsc::channel::<PortEvent>(64);
    let id = cfg.id;
    let (live, live_rx) = watch::channel(LiveParams {
        tnc: cfg.tnc,
        tx_level: 0,
    });
    let task = tokio::spawn(run(cfg, timing, tx_rx, ev_tx, live_rx, connect));
    let live = Some(live);
    (PortHandle { id, tx, rx, live }, task)
}

/// Wartet auf `fut` und verwirft dabei gesendete Frames (Port getrennt).
/// `None` heißt: alle Sender sind geschlossen oder der Ereignis-Empfänger
/// wurde verworfen, der Port endet.
async fn dropping_frames<F: Future>(
    out: &Mutex<mpsc::Receiver<Vec<u8>>>,
    ev: &mpsc::Sender<PortEvent>,
    fut: F,
) -> Option<F::Output> {
    let mut out = out.lock().await;
    tokio::pin!(fut);
    loop {
        tokio::select! {
            r = &mut fut => return Some(r),
            _ = ev.closed() => return None,
            f = out.recv() => {
                f.as_ref()?;
            }
        }
    }
}

/// Wie der Schreib-Task endet.
enum WriterEnd {
    /// Alle Sender geschlossen.
    Closed,
    /// Schreibfehler; die Verbindung wird neu aufgebaut.
    Io(String),
}

async fn writer(
    out: Arc<Mutex<mpsc::Receiver<Vec<u8>>>>,
    mut w: BoxWrite,
    channel: u8,
    mut live: watch::Receiver<LiveParams>,
) -> WriterEnd {
    let mut out = out.lock().await;
    loop {
        let bytes = tokio::select! {
            // Geänderte Parameter vor dem nächsten Frame.
            biased;
            Ok(()) = live.changed() => {
                let tnc = live.borrow_and_update().tnc;
                tnc.map(|p| param_bytes(channel, &p)).unwrap_or_default()
            }
            f = out.recv() => match f {
                Some(frame) => kiss_encode(channel, &frame),
                None => return WriterEnd::Closed,
            },
        };
        if let Err(e) = w.write_all(&bytes).await {
            return WriterEnd::Io(e.to_string());
        }
    }
}

/// Alle Parameter als eine Folge von KISS-Befehlen.
fn param_bytes(channel: u8, p: &TncParams) -> Vec<u8> {
    kiss_param_frames(channel, p).concat()
}

/// Ergebnis einer bestehenden Verbindung.
enum Session {
    /// Port beenden.
    End,
    /// Verbindung verloren, mit Grund.
    Lost(String),
}

async fn run<C>(
    cfg: KissTcpConfig,
    timing: KissTcpTiming,
    out: mpsc::Receiver<Vec<u8>>,
    ev: mpsc::Sender<PortEvent>,
    mut live: watch::Receiver<LiveParams>,
    mut connect: C,
) where
    C: FnMut() -> ConnectFuture + Send + 'static,
{
    let out = Arc::new(Mutex::new(out));
    let target = format!("{}:{}", cfg.host, cfg.port);
    let mut delay = timing.reconnect_min;
    loop {
        let attempt = tokio::time::timeout(timing.connect_timeout, connect());
        let Some(result) = dropping_frames(&out, &ev, attempt).await else {
            return;
        };
        let reason = match result {
            Ok(Ok((r, mut w))) => {
                let tnc = live.borrow_and_update().tnc;
                if let Some(p) = tnc {
                    let params = param_bytes(cfg.channel, &p);
                    let sent = dropping_frames(&out, &ev, w.write_all(&params)).await;
                    match sent {
                        None => return,
                        Some(Err(e)) => {
                            let reason = format!("Schreibfehler (TNC-Parameter): {e}");
                            match dropping_frames(&out, &ev, ev.send(PortEvent::Down { reason }))
                                .await
                            {
                                Some(Ok(())) => {}
                                _ => return,
                            }
                            if dropping_frames(&out, &ev, tokio::time::sleep(delay))
                                .await
                                .is_none()
                            {
                                return;
                            }
                            delay = (delay * 2).min(timing.reconnect_max);
                            continue;
                        }
                        Some(Ok(())) => {}
                    }
                }
                // Status nie verlieren, aber währenddessen nicht das Senden blockieren.
                match dropping_frames(&out, &ev, ev.send(PortEvent::Up)).await {
                    Some(Ok(())) => {}
                    _ => return,
                }
                delay = timing.reconnect_min;
                match session(&cfg, r, w, &out, &ev, live.clone()).await {
                    Session::End => return,
                    Session::Lost(r) => r,
                }
            }
            Ok(Err(e)) => format!("Verbindung zu {target} fehlgeschlagen: {e}"),
            Err(_) => format!(
                "keine Antwort von {target} innerhalb von {} s",
                timing.connect_timeout.as_secs_f32()
            ),
        };
        match dropping_frames(&out, &ev, ev.send(PortEvent::Down { reason })).await {
            Some(Ok(())) => {}
            _ => return,
        }
        // Pause vor dem Neuversuch; auch hier bleibt das Beenden möglich.
        if dropping_frames(&out, &ev, tokio::time::sleep(delay))
            .await
            .is_none()
        {
            return;
        }
        delay = (delay * 2).min(timing.reconnect_max);
    }
}

/// Betreibt eine aufgebaute Verbindung: Schreiben in eigenem Task, Lesen hier.
async fn session(
    cfg: &KissTcpConfig,
    mut r: BoxRead,
    w: BoxWrite,
    out: &Arc<Mutex<mpsc::Receiver<Vec<u8>>>>,
    ev: &mpsc::Sender<PortEvent>,
    live: watch::Receiver<LiveParams>,
) -> Session {
    // Getrennte Tasks: ein ungelesener Ereignis-Puffer darf das Senden nie blockieren.
    let mut write_task = tokio::spawn(writer(Arc::clone(out), w, cfg.channel, live));
    let mut decoder = KissDecoder::new(cfg.channel);
    let mut buf = vec![0u8; 4096];
    let mut dropped: u32 = 0;
    // `writer_done`: Das JoinHandle ist schon fertig und darf nicht erneut
    // abgefragt werden (tokio bricht sonst mit einer Panik ab).
    let (end, writer_done) = loop {
        let n = tokio::select! {
            w = &mut write_task => {
                let end = match w {
                    Ok(WriterEnd::Closed) => Session::End,
                    Ok(WriterEnd::Io(e)) => Session::Lost(format!("Schreibfehler: {e}")),
                    Err(e) => Session::Lost(format!("Schreib-Task beendet: {e}")),
                };
                break (end, true);
            }
            // Ereignis-Empfänger verworfen: sofort beenden, auch ohne Verkehr.
            _ = ev.closed() => break (Session::End, false),
            res = r.read(&mut buf) => match res {
                Ok(0) => break (Session::Lost("Verbindung vom TNC beendet".into()), false),
                Ok(n) => n,
                Err(e) => break (Session::Lost(format!("Lesefehler: {e}")), false),
            },
        };
        for item in decoder.push(&buf[..n]) {
            match item {
                KissItem::Frame(frame) => {
                    dropped = 0;
                    // Nutzdaten dürfen nicht verloren gehen: hier wird gewartet
                    // (blockiert nur den Empfang, nie das Senden).
                    if ev.send(PortEvent::Frame(frame)).await.is_err() {
                        write_task.abort();
                        return Session::End;
                    }
                }
                other => {
                    // Ratenbegrenzt: z. B. Direwolf mit mehreren Kanälen sendet
                    // laufend Rahmen anderer Kanäle.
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
                    // Diagnose: bei vollem Puffer verwerfen.
                    if let Err(mpsc::error::TrySendError::Closed(_)) =
                        ev.try_send(PortEvent::Dropped {
                            reason,
                            raw: Vec::new(),
                        })
                    {
                        write_task.abort();
                        return Session::End;
                    }
                }
            }
        }
    };
    if !writer_done {
        write_task.abort();
        // Nach dem Abbruch gibt der Schreib-Task den Empfänger frei.
        let _ = write_task.await;
    }
    end
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::net::TcpListener;
    use tokio::time::timeout;

    fn fast() -> KissTcpTiming {
        KissTcpTiming {
            reconnect_min: Duration::from_millis(50),
            reconnect_max: Duration::from_millis(200),
            connect_timeout: Duration::from_millis(500),
        }
    }

    fn cfg(port: u16) -> KissTcpConfig {
        KissTcpConfig {
            id: PortId(7),
            host: "127.0.0.1".into(),
            port,
            channel: 0,
            tnc: None,
        }
    }

    async fn next(h: &mut PortHandle) -> PortEvent {
        timeout(Duration::from_secs(5), h.rx.recv())
            .await
            .expect("Timeout")
            .expect("Kanal geschlossen")
    }

    async fn accept(l: &TcpListener) -> TcpStream {
        timeout(Duration::from_secs(5), l.accept())
            .await
            .expect("kein Verbindungsaufbau")
            .unwrap()
            .0
    }

    /// Liest beim Fake-TNC bis zum nächsten Datenrahmen.
    async fn read_frame(s: &mut TcpStream, d: &mut KissDecoder) -> Vec<u8> {
        let mut buf = [0u8; 2048];
        loop {
            let n = timeout(Duration::from_secs(5), s.read(&mut buf))
                .await
                .expect("Fake-TNC empfängt nichts")
                .unwrap();
            assert!(n > 0, "Verbindung unerwartet geschlossen");
            for item in d.push(&buf[..n]) {
                if let KissItem::Frame(f) = item {
                    return f;
                }
            }
        }
    }

    /// Fake-TNC, der jede Verbindung annimmt und alle empfangenen Datenrahmen
    /// weiterreicht. Nötig, wenn vorher Verbindungsversuche ins Leere liefen:
    /// Windows wiederholt den Aufbau zu einem geschlossenen Port, und ein
    /// abgebrochener Versuch kann als tote Verbindung angenommen werden.
    fn tnc_frames(l: TcpListener) -> mpsc::UnboundedReceiver<Vec<u8>> {
        let (tx, rx) = mpsc::unbounded_channel();
        tokio::spawn(async move {
            while let Ok((mut s, _)) = l.accept().await {
                let tx = tx.clone();
                tokio::spawn(async move {
                    let mut d = KissDecoder::new(0);
                    let mut buf = [0u8; 2048];
                    while let Ok(n) = s.read(&mut buf).await {
                        if n == 0 {
                            break;
                        }
                        for item in d.push(&buf[..n]) {
                            if let KissItem::Frame(f) = item {
                                let _ = tx.send(f);
                            }
                        }
                    }
                });
            }
        });
        rx
    }

    /// Freier Port, auf dem (vorerst) niemand lauscht.
    fn free_port() -> u16 {
        std::net::TcpListener::bind("127.0.0.1:0")
            .unwrap()
            .local_addr()
            .unwrap()
            .port()
    }

    #[test]
    fn default_timing() {
        let t = KissTcpTiming::default();
        assert_eq!(t.reconnect_min, Duration::from_secs(2));
        assert_eq!(t.reconnect_max, Duration::from_secs(30));
        assert_eq!(t.connect_timeout, Duration::from_secs(5));
    }

    #[tokio::test]
    async fn frames_both_directions() {
        let l = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = l.local_addr().unwrap().port();
        let mut h = spawn_kiss_tcp_with(cfg(port), fast()).await;
        let mut tnc = accept(&l).await;
        assert_eq!(next(&mut h).await, PortEvent::Up);

        let frame = vec![0x82, 0xC0, 0xDB, 0x03, 0xF0];
        h.tx.send(frame.clone()).await.unwrap();
        let mut d = KissDecoder::new(0);
        assert_eq!(read_frame(&mut tnc, &mut d).await, frame);

        // Vom TNC: Datenrahmen kommt ohne FCS als Frame; anderer Kanal wird verworfen.
        let mut raw = kiss_encode(2, b"fremd");
        raw.extend(kiss_encode(0, b"vom tnc"));
        tnc.write_all(&raw).await.unwrap();
        match next(&mut h).await {
            PortEvent::Dropped { reason, .. } => {
                assert_eq!(reason, "KISS-Rahmen Kanal 2 verworfen")
            }
            e => panic!("unerwartet: {e:?}"),
        }
        assert_eq!(next(&mut h).await, PortEvent::Frame(b"vom tnc".to_vec()));
    }

    #[tokio::test]
    async fn tnc_params_sent_on_every_connect() {
        let l = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = l.local_addr().unwrap().port();
        let mut c = cfg(port);
        c.channel = 1;
        c.tnc = Some(TncParams::default());
        let mut h = spawn_kiss_tcp_with(c, fast()).await;
        let mut expected = Vec::new();
        for f in kiss_param_frames(1, &TncParams::default()) {
            expected.extend(f);
        }
        for _ in 0..2 {
            let mut tnc = accept(&l).await;
            assert_eq!(next(&mut h).await, PortEvent::Up);
            let mut got = vec![0u8; expected.len()];
            timeout(Duration::from_secs(5), tnc.read_exact(&mut got))
                .await
                .expect("keine TNC-Parameter")
                .unwrap();
            assert_eq!(got, expected);
            // Abbruch: nach dem Neuverbinden kommen die Parameter erneut.
            drop(tnc);
            assert!(matches!(next(&mut h).await, PortEvent::Down { .. }));
        }
    }

    #[tokio::test]
    async fn changed_tnc_params_sent_without_reconnect() {
        let l = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let mut h = spawn_kiss_tcp_with(cfg(l.local_addr().unwrap().port()), fast()).await;
        let mut tnc = accept(&l).await;
        assert_eq!(next(&mut h).await, PortEvent::Up);
        let set = |h: &PortHandle, p: TncParams| {
            h.live.as_ref().unwrap().send_replace(LiveParams {
                tnc: Some(p),
                tx_level: 0,
            });
        };
        let p = TncParams {
            persist: 192,
            slottime_ms: 20,
            ..Default::default()
        };
        set(&h, p);
        h.tx.send(b"frame".to_vec()).await.unwrap();
        // Erst die Parameter, dann der Frame, auf derselben Verbindung.
        let mut want = param_bytes(0, &p);
        want.extend(kiss_encode(0, b"frame"));
        let mut got = vec![0u8; want.len()];
        timeout(Duration::from_secs(5), tnc.read_exact(&mut got))
            .await
            .expect("keine Parameter")
            .unwrap();
        assert_eq!(got, want);
        // Neuverbinden: der geänderte Stand kommt wieder.
        drop(tnc);
        assert!(matches!(next(&mut h).await, PortEvent::Down { .. }));
        let mut tnc = accept(&l).await;
        let mut got = vec![0u8; param_bytes(0, &p).len()];
        timeout(Duration::from_secs(5), tnc.read_exact(&mut got))
            .await
            .expect("keine Parameter")
            .unwrap();
        assert_eq!(got, param_bytes(0, &p));
    }

    #[tokio::test]
    async fn reconnects_after_server_drop() {
        let l = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = l.local_addr().unwrap().port();
        let mut h = spawn_kiss_tcp_with(cfg(port), fast()).await;
        let tnc = accept(&l).await;
        assert_eq!(next(&mut h).await, PortEvent::Up);
        drop(tnc);
        assert!(matches!(next(&mut h).await, PortEvent::Down { .. }));

        let mut tnc = accept(&l).await;
        assert_eq!(next(&mut h).await, PortEvent::Up);
        h.tx.send(b"wieder da".to_vec()).await.unwrap();
        let mut d = KissDecoder::new(0);
        assert_eq!(read_frame(&mut tnc, &mut d).await, b"wieder da");
        tnc.write_all(&kiss_encode(0, b"zurueck")).await.unwrap();
        assert_eq!(next(&mut h).await, PortEvent::Frame(b"zurueck".to_vec()));
    }

    #[tokio::test]
    async fn down_when_nothing_listens_then_up() {
        let port = free_port();
        let mut h = spawn_kiss_tcp_with(cfg(port), fast()).await;
        match next(&mut h).await {
            PortEvent::Down { reason } => assert!(reason.contains(&port.to_string()), "{reason}"),
            e => panic!("unerwartet: {e:?}"),
        }
        let l = TcpListener::bind(("127.0.0.1", port)).await.unwrap();
        let _frames = tnc_frames(l);
        // Bis dahin können weitere Down-Meldungen aufgelaufen sein.
        loop {
            match next(&mut h).await {
                PortEvent::Up => break,
                PortEvent::Down { .. } => {}
                e => panic!("unerwartet: {e:?}"),
            }
        }
    }

    #[tokio::test]
    async fn frames_while_down_are_dropped_without_blocking() {
        let port = free_port();
        let mut h = spawn_kiss_tcp_with(cfg(port), fast()).await;
        assert!(matches!(next(&mut h).await, PortEvent::Down { .. }));
        for i in 0..200u8 {
            timeout(Duration::from_secs(1), h.tx.send(vec![i; 3]))
                .await
                .expect("tx blockiert")
                .unwrap();
        }
        tokio::time::sleep(Duration::from_millis(200)).await;
        let l = TcpListener::bind(("127.0.0.1", port)).await.unwrap();
        let mut frames = tnc_frames(l);
        loop {
            match next(&mut h).await {
                PortEvent::Up => break,
                PortEvent::Down { .. } => {}
                e => panic!("unerwartet: {e:?}"),
            }
        }
        h.tx.send(b"neu".to_vec()).await.unwrap();
        // Die verworfenen Frames kommen nicht nachträglich an.
        let first = timeout(Duration::from_secs(5), frames.recv())
            .await
            .expect("Fake-TNC empfängt nichts");
        assert_eq!(first, Some(b"neu".to_vec()));
    }

    /// Port mit sichtbarem Task-Handle: `task.await` ist `Err`, wenn der
    /// Port-Task mit einer Panik endete.
    fn spawn_tcp(port: u16) -> (PortHandle, JoinHandle<()>) {
        spawn_task(cfg(port), fast(), move || {
            tcp_connect("127.0.0.1".into(), port)
        })
    }

    /// Wartet auf das Ende des Port-Tasks und verlangt, dass es keine Panik war.
    async fn ends_cleanly(task: JoinHandle<()>) {
        let r = timeout(Duration::from_secs(5), task)
            .await
            .expect("Port-Task endet nicht");
        assert!(r.is_ok(), "Port-Task mit Panik beendet: {r:?}");
    }

    #[tokio::test]
    async fn port_ends_when_sender_dropped() {
        let l = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = l.local_addr().unwrap().port();
        let (PortHandle { tx, mut rx, .. }, task) = spawn_tcp(port);
        let mut tnc = accept(&l).await;
        assert_eq!(
            timeout(Duration::from_secs(5), rx.recv()).await.unwrap(),
            Some(PortEvent::Up)
        );
        drop(tx);
        // Der Port schließt die Verbindung und den Ereigniskanal.
        let mut buf = [0u8; 16];
        let n = timeout(Duration::from_secs(5), tnc.read(&mut buf))
            .await
            .expect("Verbindung bleibt offen")
            .unwrap_or(0);
        assert_eq!(n, 0);
        assert_eq!(
            timeout(Duration::from_secs(5), rx.recv()).await.unwrap(),
            None
        );
        ends_cleanly(task).await;
    }

    #[tokio::test]
    async fn port_ends_when_event_receiver_dropped_while_idle() {
        let l = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = l.local_addr().unwrap().port();
        let (PortHandle { tx, mut rx, .. }, task) = spawn_tcp(port);
        let mut tnc = accept(&l).await;
        assert_eq!(
            timeout(Duration::from_secs(5), rx.recv()).await.unwrap(),
            Some(PortEvent::Up)
        );
        // Kein Verkehr; nur der Ereignis-Empfänger wird verworfen, `tx` lebt weiter.
        drop(rx);
        ends_cleanly(task).await;
        let mut buf = [0u8; 16];
        let n = timeout(Duration::from_secs(5), tnc.read(&mut buf))
            .await
            .expect("Verbindung bleibt offen")
            .unwrap_or(0);
        assert_eq!(n, 0);
        drop(tx);
    }

    #[tokio::test]
    async fn port_ends_when_event_receiver_dropped_while_down() {
        let (PortHandle { tx, mut rx, .. }, task) = spawn_tcp(free_port());
        assert!(matches!(
            timeout(Duration::from_secs(5), rx.recv()).await.unwrap(),
            Some(PortEvent::Down { .. })
        ));
        drop(rx);
        ends_cleanly(task).await;
        drop(tx);
    }

    /// Schreibhälfte, die jeden Schreibversuch mit einem Fehler beantwortet.
    struct FailingWriter;

    impl AsyncWrite for FailingWriter {
        fn poll_write(
            self: Pin<&mut Self>,
            _: &mut std::task::Context<'_>,
            _: &[u8],
        ) -> std::task::Poll<io::Result<usize>> {
            std::task::Poll::Ready(Err(io::Error::from(io::ErrorKind::ConnectionReset)))
        }
        fn poll_flush(
            self: Pin<&mut Self>,
            _: &mut std::task::Context<'_>,
        ) -> std::task::Poll<io::Result<()>> {
            std::task::Poll::Ready(Ok(()))
        }
        fn poll_shutdown(
            self: Pin<&mut Self>,
            _: &mut std::task::Context<'_>,
        ) -> std::task::Poll<io::Result<()>> {
            std::task::Poll::Ready(Ok(()))
        }
    }

    #[tokio::test]
    async fn write_error_reconnects() {
        let l = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = l.local_addr().unwrap().port();
        // Erste Verbindung: Lesen bleibt offen (kein EOF), Schreiben scheitert –
        // so wird der Fehler sicher beim Schreiben bemerkt, nicht beim Lesen.
        let keep = Arc::new(std::sync::Mutex::new(Vec::new()));
        let mut attempt = 0u32;
        let connect = {
            let keep = Arc::clone(&keep);
            move || -> ConnectFuture {
                attempt += 1;
                if attempt == 1 {
                    let (a, b) = tokio::io::duplex(64);
                    keep.lock().unwrap().push(b);
                    Box::pin(async move {
                        Ok((Box::new(a) as BoxRead, Box::new(FailingWriter) as BoxWrite))
                    })
                } else {
                    tcp_connect("127.0.0.1".into(), port)
                }
            }
        };
        let (mut h, task) = spawn_task(cfg(port), fast(), connect);
        assert_eq!(next(&mut h).await, PortEvent::Up);
        h.tx.send(b"geht verloren".to_vec()).await.unwrap();
        match next(&mut h).await {
            PortEvent::Down { reason } => assert!(reason.starts_with("Schreibfehler"), "{reason}"),
            e => panic!("unerwartet: {e:?}"),
        }
        let mut tnc = accept(&l).await;
        assert_eq!(next(&mut h).await, PortEvent::Up);
        h.tx.send(b"wieder da".to_vec()).await.unwrap();
        let mut d = KissDecoder::new(0);
        assert_eq!(read_frame(&mut tnc, &mut d).await, b"wieder da");
        tnc.write_all(&kiss_encode(0, b"zurueck")).await.unwrap();
        assert_eq!(next(&mut h).await, PortEvent::Frame(b"zurueck".to_vec()));
        assert!(!task.is_finished(), "Port-Task ist beendet");
        drop(h);
        ends_cleanly(task).await;
    }
}
