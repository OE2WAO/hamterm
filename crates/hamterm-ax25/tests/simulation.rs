//! Simulation zweier Link-Kerne über einen gestörten Kanal (Verlust,
//! Duplikate, Umordnung, Verzögerung). Geprüft wird: Daten kommen
//! vollständig und in Reihenfolge an – oder die Verbindung bricht sauber
//! mit Zeitüberschreitung ab, ohne Duplikat und ohne Lücke.
//!
//! Die Simulation spielt die Rolle der Engine: Der erste SABM beim
//! Empfänger erzeugt den Link per `Link::accept`, alle späteren Frames gehen
//! an `receive`. Jeder Frame läuft im Kanal einmal durch `encode`/`decode`.

use std::collections::BTreeMap;

use hamterm_ax25::{
    Callsign, Control, DisconnectReason, Frame, Link, LinkOutput, LinkParams, SendId,
};
use proptest::prelude::*;
use proptest::test_runner::RngSeed;

/// Störungen des simulierten Kanals (beide Richtungen gleich).
#[derive(Clone, Copy, Debug)]
struct ChannelFaults {
    /// Wahrscheinlichkeit (%), dass ein Frame verloren geht.
    loss_pct: u8,
    /// Wahrscheinlichkeit (%), dass ein Frame doppelt zugestellt wird.
    dup_pct: u8,
    /// Wahrscheinlichkeit (%), dass ein Frame zusätzlich zurückgehalten wird
    /// und von später gesendeten Frames desselben Schubs überholt wird.
    reorder_pct: u8,
    /// Laufzeit je Frame, gleichverteilt in `min..=max` (ms).
    delay_ms: (u64, u64),
}

impl ChannelFaults {
    const NONE: ChannelFaults = ChannelFaults {
        loss_pct: 0,
        dup_pct: 0,
        reorder_pct: 0,
        delay_ms: (20, 400),
    };
}

#[derive(Debug)]
struct SimResult {
    /// Aneinandergehängte `Data`-Ausgaben des Empfängers.
    received: Vec<u8>,
    /// Sender hat `Closed(Local)` gemeldet (DISC bestätigt).
    closed_cleanly: bool,
    /// Eine Seite hat `Closed(Timeout)` gemeldet.
    timed_out: bool,
    sim_time_ms: u64,
    /// Längste Zeit ohne neue Daten beim Empfänger (bis zum letzten Byte).
    max_gap_ms: u64,
}

/// Obergrenze der simulierten Zeit.
const MAX_SIM_MS: u64 = 3_600_000;
/// Obergrenze der Schleifendurchläufe; ein Überschreiten deutet auf einen
/// Livelock im Kern hin.
const MAX_STEPS: u64 = 1_000_000;

/// Kleiner deterministischer Zufallsgenerator (SplitMix64).
struct Rng(u64);

impl Rng {
    fn next_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    /// Gleichverteilt in `lo..=hi`.
    fn range(&mut self, lo: u64, hi: u64) -> u64 {
        lo + self.next_u64() % (hi - lo + 1)
    }

    /// `true` mit Wahrscheinlichkeit `pct` %.
    fn chance(&mut self, pct: u8) -> bool {
        self.next_u64() % 100 < u64::from(pct)
    }
}

/// Seite: 0 = Sender (verbindet), 1 = Empfänger (nimmt an).
type Side = usize;

/// Kanal je Richtung. Umordnung gibt es nur innerhalb eines Sendeschubs
/// (alle Frames, die eine Seite zum selben Zeitpunkt sendet): Frames aus
/// späteren Schüben überholen nie Frames aus früheren. Ein Fenster-Protokoll
/// mit Folgenummern modulo 8 ist nur über einen solchen (zwischen den
/// Schüben FIFO-) Kanal korrekt; bei beliebiger Umordnung würden veraltete
/// N(R)/N(S) oder SABMs als neue gelten, das kann kein AX.25-Kern erkennen.
struct Channel {
    faults: ChannelFaults,
    rng: Rng,
    /// Zustellungen: (Zeit, laufende Nummer) → (Zielseite, Rahmenbytes).
    queue: BTreeMap<(u64, u64), (Side, Vec<u8>)>,
    seq: u64,
    lanes: [Lane; 2],
}

/// Zustellreihenfolge einer Richtung (Index = Zielseite).
#[derive(Default)]
struct Lane {
    /// Sendezeitpunkt des laufenden Schubs.
    burst_at: Option<u64>,
    /// Frühester Zustellzeitpunkt für Frames des laufenden Schubs
    /// (spätester Zustellzeitpunkt aller früheren Schübe).
    floor: u64,
    /// Spätester Zustellzeitpunkt im laufenden Schub.
    burst_max: u64,
    /// Letzte nicht umgeordnete Zustellung im laufenden Schub.
    in_order: u64,
}

impl Channel {
    fn new(faults: ChannelFaults, seed: u64) -> Channel {
        Channel {
            faults,
            rng: Rng(seed),
            queue: BTreeMap::new(),
            seq: 0,
            lanes: Default::default(),
        }
    }

    /// Nimmt einen von `from` gesendeten Frame auf.
    fn send(&mut self, from: Side, frame: &Frame, now: u64) {
        let to = 1 - from;
        let bytes = frame.encode();
        let lane = &mut self.lanes[to];
        if lane.burst_at != Some(now) {
            lane.burst_at = Some(now);
            lane.floor = lane.floor.max(lane.burst_max);
            lane.in_order = lane.floor;
        }
        let copies = if self.rng.chance(self.faults.dup_pct) {
            2
        } else {
            1
        };
        for _ in 0..copies {
            if self.rng.chance(self.faults.loss_pct) {
                continue;
            }
            let (lo, hi) = self.faults.delay_ms;
            let mut at = (now + self.rng.range(lo, hi)).max(lane.floor);
            if self.rng.chance(self.faults.reorder_pct) {
                // Zurückgehalten: spätere Frames desselben Schubs überholen.
                at += self.rng.range(lo, hi);
            } else {
                at = at.max(lane.in_order);
                lane.in_order = at;
            }
            lane.burst_max = lane.burst_max.max(at);
            self.queue.insert((at, self.seq), (to, bytes.clone()));
            self.seq += 1;
        }
    }

    /// Stellt eine Kopie von `frame` zum Zeitpunkt `at` zu, an allen
    /// Störungen und der Reihenfolge vorbei (veralteter Frame).
    fn inject(&mut self, to: Side, frame: &Frame, at: u64) {
        self.queue.insert((at, self.seq), (to, frame.encode()));
        self.seq += 1;
    }

    fn next_time(&self) -> Option<u64> {
        self.queue.keys().next().map(|&(t, _)| t)
    }

    fn pop(&mut self) -> Option<(u64, Side, Frame)> {
        let ((t, _), (to, bytes)) = self.queue.pop_first()?;
        let frame = Frame::decode(&bytes).expect("Frame im Kanal nicht dekodierbar");
        Some((t, to, frame))
    }
}

/// Frame-Größe der Simulation (`LinkParams::default().paclen`).
const PACLEN: usize = 256;

fn is_subsequence(needle: &[u8], hay: &[u8]) -> bool {
    let mut it = hay.iter();
    needle.iter().all(|b| it.any(|h| h == b))
}

/// Ein-Frame-Blöcke müssen zusammenhängend vorliegen; längere Blöcke dürfen
/// nach einem Reset durch Duplikate unterbrochen sein, müssen aber
/// vollständig in Reihenfolge enthalten sein.
fn contains_block(hay: &[u8], data: &[u8]) -> bool {
    if data.len() <= PACLEN {
        data.is_empty() || hay.windows(data.len()).any(|w| w == data)
    } else {
        is_subsequence(data, hay)
    }
}

fn cs(s: &str) -> Callsign {
    Callsign::parse(s).unwrap()
}

/// Veralteter Frame, der spät erneut in den Kanal gelangt (z. B. verspätetes
/// AXUDP-Datagramm oder Mehrwegeempfang).
#[derive(Clone, Copy, Debug)]
enum Stale {
    /// Kopie des ersten SABM des Senders, beim Empfänger zugestellt.
    Sabm { at_ms: u64 },
    /// Kopie des ersten UA des Empfängers, beim Sender zugestellt.
    Ua { at_ms: u64 },
}

struct Sim {
    channel: Channel,
    links: [Option<Link>; 2],
    received: Vec<u8>,
    /// Die einzelnen `send`-Aufrufe des Senders mit ihrer `SendId`.
    sends: Vec<(SendId, Vec<u8>)>,
    delivered: Vec<SendId>,
    /// Erstes `Delivered` für Daten, die der Empfänger nie bekommen hat.
    false_delivered: Option<String>,
    /// Erstes falsches `Delivered` einer Seite, die vorher selbst `Reset`
    /// gemeldet hatte (dokumentierte Einschränkung).
    false_delivered_after_reset: Option<String>,
    /// `Reset` je Seite gemeldet.
    reset_by: [bool; 2],
    disconnect_requested: bool,
    closed_cleanly: bool,
    timed_out: bool,
    reset: bool,
    stale: Option<Stale>,
    /// Banner, den die annehmende Seite sofort nach `accept` sendet.
    banner: Vec<u8>,
    banner_id: Option<SendId>,
    /// Beim Sender angekommene Daten (Banner).
    banner_rx: Vec<u8>,
    /// Ablauf auf stderr ausgeben (`HAMTERM_SIM_TRACE=1`).
    trace: bool,
    last_rx_ms: u64,
    max_gap_ms: u64,
}

impl Sim {
    /// Wertet die Ausgaben einer Seite aus.
    fn handle(&mut self, side: Side, out: Vec<LinkOutput>, now: u64) {
        for o in out {
            if self.trace {
                match &o {
                    LinkOutput::Transmit(f) => eprintln!("{now:>8} {side} TX {:?}", f.control),
                    LinkOutput::Data(d) => eprintln!("{now:>8} {side} DATA {} Bytes", d.len()),
                    other => eprintln!("{now:>8} {side} {other:?}"),
                }
            }
            match o {
                LinkOutput::Transmit(f) => {
                    self.inject_stale(side, &f, now);
                    self.channel.send(side, &f, now);
                }
                LinkOutput::Data(d) if side == 1 => {
                    self.max_gap_ms = self.max_gap_ms.max(now - self.last_rx_ms);
                    self.last_rx_ms = now;
                    self.received.extend_from_slice(&d)
                }
                LinkOutput::Data(d) => self.banner_rx.extend_from_slice(&d),
                LinkOutput::Delivered(id) if side == 0 => self.on_delivered(id),
                LinkOutput::Delivered(id) => {
                    assert_eq!(Some(id), self.banner_id, "Delivered doppelt/unbekannt");
                    self.banner_id = None;
                    if !contains_block(&self.banner_rx, &self.banner) {
                        self.note_false_delivered(
                            1,
                            "Banner als Delivered gemeldet, fehlt aber beim Sender".to_string(),
                        );
                    }
                }
                LinkOutput::Closed(DisconnectReason::Timeout) => self.timed_out = true,
                LinkOutput::Closed(DisconnectReason::Local) if side == 0 => {
                    self.closed_cleanly = true
                }
                LinkOutput::Reset => {
                    self.reset = true;
                    self.reset_by[side] = true;
                }
                LinkOutput::Closed(_) | LinkOutput::State(_) | LinkOutput::Debug(_) => {}
            }
        }
        // Wie eine Anwendung: erst trennen, wenn alles bestätigt und der
        // Banner der Gegenstelle vollständig angekommen ist.
        if !self.disconnect_requested
            && self.delivered.len() == self.sends.len()
            && self.banner_rx.len() >= self.banner.len()
        {
            self.disconnect_requested = true;
            let out = self.links[0].as_mut().unwrap().disconnect(now);
            self.handle(0, out, now);
        }
    }

    /// `Delivered(id)` ist nur korrekt, wenn der Empfänger diesen und alle
    /// früheren Blöcke bereits erhalten hat.
    fn on_delivered(&mut self, id: SendId) {
        assert!(!self.delivered.contains(&id), "Delivered({id:?}) doppelt");
        self.delivered.push(id);
        let k = self
            .sends
            .iter()
            .position(|(i, _)| *i == id)
            .expect("Delivered für unbekannte SendId");
        let missing = self.sends[..=k]
            .iter()
            .find(|(_, data)| !contains_block(&self.received, data))
            .map(|(i, data)| {
                format!(
                    "Delivered({id:?}), aber Block {i:?} ({} Bytes) fehlt beim Empfänger",
                    data.len()
                )
            });
        if let Some(msg) = missing {
            self.note_false_delivered(0, msg);
        }
    }

    /// Merkt das erste falsche `Delivered`, getrennt danach, ob die meldende
    /// Seite vorher selbst `Reset` gemeldet hatte.
    fn note_false_delivered(&mut self, side: Side, msg: String) {
        let slot = if self.reset_by[side] {
            &mut self.false_delivered_after_reset
        } else {
            &mut self.false_delivered
        };
        slot.get_or_insert(msg);
    }

    /// Legt beim ersten passenden Frame eine veraltete Kopie in den Kanal.
    fn inject_stale(&mut self, side: Side, f: &Frame, now: u64) {
        let at = match (self.stale, side, f.control) {
            (Some(Stale::Sabm { at_ms }), 0, Control::SABM { .. }) => at_ms,
            (Some(Stale::Ua { at_ms }), 1, Control::UA { .. }) => at_ms,
            _ => return,
        };
        self.stale = None;
        self.channel.inject(1 - side, f, at.max(now + 1));
    }

    fn deadline(&self, side: Side) -> Option<u64> {
        self.links[side].as_ref().and_then(Link::next_deadline)
    }
}

fn simulate(channel: ChannelFaults, payload: &[u8]) -> SimResult {
    simulate_seeded(channel, payload, 0x5EED_0FA8_25AA)
}

fn simulate_seeded(channel: ChannelFaults, payload: &[u8], seed: u64) -> SimResult {
    let r = run(channel, &[payload], &[], None, seed);
    r.assert_no_false_delivered("");
    r.sim
}

#[derive(Debug)]
struct RunResult {
    sim: SimResult,
    reset: bool,
    /// Falsches `Delivered` ohne vorherigen `Reset` derselben Seite.
    false_delivered: Option<String>,
    /// Falsches `Delivered` nach einem `Reset` derselben Seite.
    false_delivered_after_reset: Option<String>,
    /// Beim Sender angekommener Banner der annehmenden Seite.
    banner_rx: Vec<u8>,
}

impl RunResult {
    /// Strikt: kein falsches `Delivered`, auch nicht nach einem `Reset`.
    fn assert_no_false_delivered(&self, ctx: &str) {
        assert_eq!(self.false_delivered, None, "{ctx}");
        assert_eq!(self.false_delivered_after_reset, None, "{ctx}");
    }
}

/// Sender verbindet, übergibt `blocks` als einzelne `send`-Aufrufe und trennt
/// nach dem letzten `Delivered` (und nach vollständigem Banner); der
/// Empfänger nimmt per `Link::accept` an und sendet sofort `banner`, falls
/// nicht leer.
fn run(
    channel: ChannelFaults,
    blocks: &[&[u8]],
    banner: &[u8],
    stale: Option<Stale>,
    seed: u64,
) -> RunResult {
    let params = LinkParams::default();
    let mut sender = Link::new(cs("OE2WAO-1"), cs("OE5DXL"), vec![], params.clone());
    let mut sim = Sim {
        channel: Channel::new(channel, seed),
        links: [None, None],
        received: Vec::new(),
        sends: Vec::new(),
        delivered: Vec::new(),
        false_delivered: None,
        false_delivered_after_reset: None,
        reset_by: [false; 2],
        disconnect_requested: false,
        closed_cleanly: false,
        timed_out: false,
        reset: false,
        stale,
        banner: banner.to_vec(),
        banner_id: None,
        banner_rx: Vec::new(),
        trace: std::env::var_os("HAMTERM_SIM_TRACE").is_some(),
        last_rx_ms: 0,
        max_gap_ms: 0,
    };
    let now = 0;
    let mut out = sender.connect(now);
    for block in blocks {
        let (id, more) = sender.send(block, now);
        out.extend(more);
        sim.sends.push((id, block.to_vec()));
    }
    sim.links[0] = Some(sender);
    sim.handle(0, out, now);

    let mut now = 0;
    let mut steps = 0u64;
    loop {
        steps += 1;
        assert!(
            steps <= MAX_STEPS,
            "mehr als {MAX_STEPS} Simulationsschritte bei t={now} ms – Livelock?"
        );
        let next = [sim.channel.next_time(), sim.deadline(0), sim.deadline(1)]
            .into_iter()
            .flatten()
            .min();
        let Some(t) = next else {
            break; // Nichts mehr unterwegs, keine Timer: fertig.
        };
        assert!(t >= now, "Zeit läuft rückwärts: {t} < {now}");
        now = t;
        if now > MAX_SIM_MS {
            break;
        }
        if sim.channel.next_time() == Some(now) {
            let (_, to, frame) = sim.channel.pop().unwrap();
            if sim.trace {
                eprintln!("{now:>8} {to} RX {:?}", frame.control);
            }
            let out = match sim.links[to].as_mut() {
                Some(link) => link.receive(&frame, now),
                None => {
                    assert_eq!(to, 1, "Sender-Link fehlt");
                    if matches!(frame.control, Control::SABM { .. }) {
                        let (mut link, mut out) =
                            Link::accept(&frame, cs("OE5DXL"), params.clone(), now);
                        if !sim.banner.is_empty() {
                            let (id, more) = link.send(&sim.banner, now);
                            sim.banner_id = Some(id);
                            out.extend(more);
                        }
                        sim.links[1] = Some(link);
                        out
                    } else {
                        // Noch kein Link: die Engine würde den Frame
                        // verwerfen bzw. mit DM beantworten; hier verwerfen.
                        Vec::new()
                    }
                }
            };
            sim.handle(to, out, now);
        }
        for side in 0..2 {
            if sim.deadline(side).is_some_and(|d| d <= now) {
                let out = sim.links[side].as_mut().unwrap().tick(now);
                sim.handle(side, out, now);
            }
        }
    }
    RunResult {
        sim: SimResult {
            received: sim.received,
            closed_cleanly: sim.closed_cleanly,
            timed_out: sim.timed_out,
            sim_time_ms: now,
            max_gap_ms: sim.max_gap_ms,
        },
        reset: sim.reset,
        false_delivered: sim.false_delivered,
        false_delivered_after_reset: sim.false_delivered_after_reset,
        banner_rx: sim.banner_rx,
    }
}

/// 20 Blöcke zu je einem Frame (256 Bytes), jeder mit eindeutigem Kopf.
fn numbered_blocks() -> Vec<Vec<u8>> {
    (0..20u8)
        .map(|k| {
            let mut b = vec![0xA5, k];
            b.extend((0..254u32).map(|i| (i as u8) ^ k.wrapping_mul(37)));
            b
        })
        .collect()
}

/// Spätes Duplikat des ersten SABM bzw. UA mitten in der Übertragung:
/// nie ein falsches `Delivered`; entweder kommt alles genau einmal an, oder
/// eine Seite meldet `Reset` bzw. Zeitüberschreitung. Duplikate wirken in
/// jedem dritten Lauf. Mit `strict = false` wird ein falsches `Delivered`
/// nicht geprüft (bekannte Einschränkung, siehe
/// `docs/bekannte-einschraenkungen.md`). Liefert die Zahl der Läufe mit
/// `Reset`.
fn check_stale(make: fn(u64) -> Stale, loss_pct: u8, strict: bool) -> u32 {
    let blocks = numbered_blocks();
    let refs: Vec<&[u8]> = blocks.iter().map(Vec::as_slice).collect();
    let payload = blocks.concat();
    let mut resets = 0;
    for seed in 0..300u64 {
        let faults = ChannelFaults {
            loss_pct,
            dup_pct: (seed % 3 * 5) as u8,
            reorder_pct: 0,
            delay_ms: (20, 400),
        };
        let stale = make(300 + seed * 37 % 6000);
        let r = run(faults, &refs, &[], Some(stale), seed);
        if strict {
            r.assert_no_false_delivered(&format!("seed {seed}, {stale:?}"));
        }
        assert!(
            r.sim.received == payload || r.reset || r.sim.timed_out,
            "seed {seed}, {stale:?}: empfangen {} von {} Bytes ohne Reset/Timeout",
            r.sim.received.len(),
            payload.len()
        );
        assert!(r.sim.sim_time_ms < MAX_SIM_MS, "seed {seed}");
        if r.reset {
            resets += 1;
        }
    }
    resets
}

/// Veralteter SABM: Der Empfänger setzt zurück und meldet `Reset`, sein UA
/// lässt den Sender neu aufbauen. Ohne Verlust: Geht genau dieses UA
/// verloren, kann kein AX.25-Kern den Reset erkennen (Zwei-Wege-Handshake,
/// Folgenummern modulo 8) – siehe Bericht Task 6, R12.
#[test]
fn stale_sabm_during_transfer_is_reported() {
    let resets = check_stale(|at_ms| Stale::Sabm { at_ms }, 0, true);
    // Der Test muss den Reset-Pfad tatsächlich durchlaufen.
    assert!(resets > 50, "nur {resets} Resets");
}

/// Veralteter SABM bei Verlust: Geht das UA des Empfängers auf den
/// veralteten SABM verloren, erfährt der Sender nichts vom Reset; sein
/// `Delivered` ist dann nicht garantiert (bekannte Einschränkung,
/// `docs/bekannte-einschraenkungen.md`, Entscheidung R14). Geprüft wird nur:
/// alles kam an, oder eine Seite hat `Reset` bzw. Zeitüberschreitung
/// gemeldet – nie ein stiller Fehler.
#[test]
fn stale_sabm_with_loss_is_never_silent() {
    for loss in [5, 10] {
        let resets = check_stale(|at_ms| Stale::Sabm { at_ms }, loss, false);
        assert!(resets > 50, "Verlust {loss} %: nur {resets} Resets");
    }
}

/// Veraltetes UA beim Sender: Neuaufbau, nie ein falsches `Delivered` –
/// auch bei Verlust.
#[test]
fn stale_ua_during_transfer_is_reported() {
    for loss in [0, 10] {
        let resets = check_stale(|at_ms| Stale::Ua { at_ms }, loss, true);
        assert!(resets > 50, "Verlust {loss} %: nur {resets} Resets");
    }
}

/// Review R12: Die annehmende Seite sendet sofort einen Banner; ein Duplikat
/// des ersten SABM kommt kurz danach an (AXUDP-Duplikat/Mehrweg). Ihr Reset
/// ist gleichwertig mit einer frischen Sitzung, und das zweite UA erreicht
/// den Sender vor dessen erster Bestätigung: kein `Reset`, kein Duplikat,
/// kein falsches `Delivered`.
#[test]
fn duplicate_sabm_with_banner_is_no_reset() {
    let banner: Vec<u8> = (0..600u32).map(|i| (i * 13 % 256) as u8).collect();
    let faults = ChannelFaults {
        delay_ms: (100, 100),
        ..ChannelFaults::NONE
    };
    // Annahme bei t=100, Banner und UA1 beim Sender bei t=200, dessen RR
    // (T2) bei t=400. Duplikat beim Empfänger bei 101..=199 → UA2 vor 400.
    for at_ms in (101..200).step_by(7) {
        for payload in [&b""[..], &[1, 2, 3][..]] {
            let blocks: Vec<&[u8]> = if payload.is_empty() {
                vec![]
            } else {
                vec![payload]
            };
            let r = run(faults, &blocks, &banner, Some(Stale::Sabm { at_ms }), 0);
            assert!(!r.reset, "at {at_ms}: unnötiger Reset");
            r.assert_no_false_delivered(&format!("at {at_ms}"));
            assert_eq!(
                r.banner_rx, banner,
                "at {at_ms}: Banner doppelt/unvollständig"
            );
            assert_eq!(r.sim.received, payload, "at {at_ms}");
            assert!(r.sim.closed_cleanly, "at {at_ms}");
        }
    }
}

#[test]
fn perfect_channel() {
    let r = simulate(ChannelFaults::NONE, &[7u8; 5000]);
    assert_eq!(r.received, vec![7u8; 5000]);
    assert!(r.closed_cleanly);
    assert!(!r.timed_out);
}

#[test]
fn perfect_channel_preserves_byte_order() {
    let payload: Vec<u8> = (0..5000u32).map(|i| (i % 251) as u8).collect();
    let r = simulate(ChannelFaults::NONE, &payload);
    assert_eq!(r.received, payload);
    assert!(r.closed_cleanly);
}

/// Sehr schlechter Kanal (70 % Verlust): Meist bricht der Link mit
/// Zeitüberschreitung ab – auch mitten in der Übertragung. Dann darf das
/// Empfangene nur ein Anfangsstück sein; ein Timeout erst beim Abbau (DISC)
/// nach vollständiger Zustellung ist ebenfalls zulässig.
#[test]
fn bad_channel_times_out_without_gap() {
    let payload: Vec<u8> = (0..2000u32).map(|i| (i % 251) as u8).collect();
    let faults = ChannelFaults {
        loss_pct: 70,
        ..ChannelFaults::NONE
    };
    let mut mid_transfer_timeouts = 0;
    for seed in 0..50 {
        let r = simulate_seeded(faults, &payload, seed);
        assert!(
            r.received == payload || (r.timed_out && payload.starts_with(&r.received)),
            "seed {seed}: empfangen {} von {} Bytes, timed_out={}",
            r.received.len(),
            payload.len(),
            r.timed_out
        );
        assert!(r.sim_time_ms < MAX_SIM_MS, "seed {seed}");
        if r.timed_out && !r.received.is_empty() && r.received.len() < payload.len() {
            mid_transfer_timeouts += 1;
        }
    }
    // Der Test soll den Abbruch während der Übertragung wirklich abdecken.
    assert!(mid_transfer_timeouts > 0);
}

/// Härter als der proptest-Bereich, feste Seeds.
#[test]
fn harsh_channel_fixed_seeds() {
    let payload: Vec<u8> = (0..2500u32).map(|i| (i * 7 % 256) as u8).collect();
    let faults = ChannelFaults {
        loss_pct: 40,
        dup_pct: 30,
        reorder_pct: 30,
        delay_ms: (20, 400),
    };
    for seed in 0..300 {
        let r = simulate_seeded(faults, &payload, seed);
        assert!(
            r.received == payload || (r.timed_out && payload.starts_with(&r.received)),
            "seed {seed}: empfangen {} von {} Bytes, timed_out={}",
            r.received.len(),
            payload.len(),
            r.timed_out
        );
        assert!(r.sim_time_ms < MAX_SIM_MS, "seed {seed}");
    }
}

proptest! {
    // Fester RNG-Seed und keine Fehlerablage: CI-Läufe sind reproduzierbar
    // und nicht flackernd (R20). Für zufällige Erkundung lokal z. B.
    // `PROPTEST_CASES`/Seed im Code ändern.
    #![proptest_config(ProptestConfig {
        cases: 200,
        rng_seed: RngSeed::Fixed(0x4841_4D54_4552_4D31),
        failure_persistence: None,
        ..ProptestConfig::default()
    })]
    #[test]
    fn lossy_channel_delivers_in_order_or_times_out(
        loss in 0u8..30,
        dup in 0u8..10,
        reorder in 0u8..10,
        payload in proptest::collection::vec(any::<u8>(), 1..3000),
        seed in any::<u64>(),
    ) {
        let r = simulate_seeded(
            ChannelFaults { loss_pct: loss, dup_pct: dup, reorder_pct: reorder, delay_ms: (20, 400) },
            &payload,
            seed,
        );
        prop_assert!(
            r.received == payload || (r.timed_out && payload.starts_with(&r.received)),
            "empfangen {} von {} Bytes, timed_out={}, closed_cleanly={}, t={} ms",
            r.received.len(), payload.len(), r.timed_out, r.closed_cleanly, r.sim_time_ms
        );
        prop_assert!(r.sim_time_ms < 3_600_000);
    }

    /// Wie oben, zusätzlich sendet die annehmende Seite sofort einen Banner.
    /// Nie ein falsches `Delivered`. Für beide Richtungen: vollständig, oder
    /// Zeitüberschreitung mit Anfangsstück, oder ein gemeldeter `Reset`.
    /// `Reset` ist hier zulässig: Ein UA aus einem doppelten SABM, das erst
    /// nach unserer eigenen Bestätigung eintrifft, ist von einem echten
    /// Zurücksetzen der Gegenstelle nicht zu unterscheiden; der Kern baut
    /// dann lieber (gemeldet) neu auf, als still Daten zu verlieren.
    #[test]
    fn lossy_channel_with_banner_delivers_both_ways(
        loss in 0u8..30,
        dup in 0u8..10,
        reorder in 0u8..10,
        payload in proptest::collection::vec(any::<u8>(), 1..3000),
        banner in proptest::collection::vec(any::<u8>(), 1..800),
        seed in any::<u64>(),
    ) {
        let r = run(
            ChannelFaults { loss_pct: loss, dup_pct: dup, reorder_pct: reorder, delay_ms: (20, 400) },
            &[&payload],
            &banner,
            None,
            seed,
        );
        let t = r.sim.timed_out;
        // R20: Ein falsches `Delivered` ist nur zulässig, wenn dieselbe Seite
        // vorher `Reset` gemeldet hat (docs/bekannte-einschraenkungen.md).
        prop_assert_eq!(r.false_delivered, None);
        prop_assert!(
            r.sim.received == payload || r.reset || (t && payload.starts_with(&r.sim.received)),
            "Daten: {} von {} Bytes, timed_out={}, reset={}",
            r.sim.received.len(), payload.len(), t, r.reset
        );
        prop_assert!(
            r.banner_rx == banner || r.reset || (t && banner.starts_with(&r.banner_rx)),
            "Banner: {} von {} Bytes, timed_out={}, reset={}",
            r.banner_rx.len(), banner.len(), t, r.reset
        );
        prop_assert!(r.sim.sim_time_ms < 3_600_000);
    }
}

/// Kein Hänger: 8 KB in 32 Sendungen plus Banner bei 10 % Verlust. Bricht
/// eine Verbindung ab, dann nur beim Aufbau (SABM nur N2/4-mal). Vorher
/// bestätigte der Framesammler nach einer Wiederholung mit kleinerem Fenster
/// Frames, die der Sender für ungesendet hielt; der ignorierte die
/// Bestätigung bis zur Zeitüberschreitung (CI 2026-12-01).
#[test]
fn no_stall_after_retransmit_with_smaller_window() {
    let blocks: Vec<Vec<u8>> = (0..32u32)
        .map(|k| {
            (0..256u32)
                .map(|i| ((i * 7 + k * 13) % 251) as u8)
                .collect()
        })
        .collect();
    let refs: Vec<&[u8]> = blocks.iter().map(|b| b.as_slice()).collect();
    let all: Vec<u8> = blocks.concat();
    let banner: Vec<u8> = (0..300u32).map(|i| (i % 200) as u8).collect();
    for seed in 0..200u64 {
        let r = run(
            ChannelFaults {
                loss_pct: 10,
                dup_pct: 0,
                reorder_pct: 0,
                delay_ms: (20, 400),
            },
            &refs,
            &banner,
            None,
            seed,
        );
        r.assert_no_false_delivered(&format!("seed {seed}"));
        if r.sim.timed_out {
            assert!(
                r.sim.received.is_empty() && r.banner_rx.is_empty(),
                "seed {seed}: Zeitüberschreitung mitten in der Übertragung ({} Bytes, t={} ms)",
                r.sim.received.len(),
                r.sim.sim_time_ms
            );
        } else {
            assert_eq!(r.sim.received, all, "seed {seed}");
            assert!(
                r.sim.max_gap_ms < 150_000,
                "seed {seed}: Pause {} ms",
                r.sim.max_gap_ms
            );
        }
    }
}

/// Messung (nicht Teil der Prüfung): längste Empfangspause über viele Seeds,
/// `cargo test -p hamterm-ax25 --test simulation stall_stats -- --ignored --nocapture`.
#[test]
#[ignore]
fn stall_stats() {
    let blocks: Vec<Vec<u8>> = (0..32u32)
        .map(|k| {
            (0..256u32)
                .map(|i| ((i * 7 + k * 13) % 251) as u8)
                .collect()
        })
        .collect();
    let refs: Vec<&[u8]> = blocks.iter().map(|b| b.as_slice()).collect();
    let banner: Vec<u8> = (0..300u32).map(|i| (i % 200) as u8).collect();
    for (loss, dup, reorder) in [(10u8, 0u8, 0u8), (10, 5, 5), (20, 0, 0)] {
        let mut gaps = Vec::new();
        let (mut timeouts, mut total) = (0, 0u64);
        for seed in 0..1000u64 {
            let rr = run(
                ChannelFaults {
                    loss_pct: loss,
                    dup_pct: dup,
                    reorder_pct: reorder,
                    delay_ms: (20, 400),
                },
                &refs,
                &banner,
                None,
                seed,
            );
            if rr.sim.timed_out {
                if timeouts < 5 {
                    eprintln!(
                        "  Timeout bei seed {seed}, empfangen {} Bytes, t={} ms",
                        rr.sim.received.len(),
                        rr.sim.sim_time_ms
                    );
                }
                timeouts += 1;
            }
            total += rr.sim.sim_time_ms;
            gaps.push((rr.sim.max_gap_ms, seed));
        }
        gaps.sort();
        let over = |ms: u64| gaps.iter().filter(|(g, _)| *g > ms).count();
        eprintln!(
            "Verlust {loss} % dup {dup} reorder {reorder}: Pause max {:?}, p99 {} ms, >30 s {}, >60 s {}, >120 s {}, Timeouts {timeouts}, mittlere Dauer {} ms",
            gaps.last().unwrap(),
            gaps[gaps.len() * 99 / 100].0,
            over(30_000),
            over(60_000),
            over(120_000),
            total / 1000
        );
    }
}

/// Einzelner Lauf wie `stall_stats` (Seed aus `SIM_SEED`), mit
/// `HAMTERM_SIM_TRACE=1` als Ablauf.
#[test]
#[ignore]
fn stall_seed() {
    let seed: u64 = std::env::var("SIM_SEED")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(0);
    let blocks: Vec<Vec<u8>> = (0..32u32)
        .map(|k| {
            (0..256u32)
                .map(|i| ((i * 7 + k * 13) % 251) as u8)
                .collect()
        })
        .collect();
    let refs: Vec<&[u8]> = blocks.iter().map(|b| b.as_slice()).collect();
    let banner: Vec<u8> = (0..300u32).map(|i| (i % 200) as u8).collect();
    let rr = run(
        ChannelFaults {
            loss_pct: 10,
            dup_pct: 0,
            reorder_pct: 0,
            delay_ms: (20, 400),
        },
        &refs,
        &banner,
        None,
        seed,
    );
    eprintln!(
        "timed_out={} empfangen={} t={}",
        rr.sim.timed_out,
        rr.sim.received.len(),
        rr.sim.sim_time_ms
    );
}

/// Viele 1-Byte-Sendungen mit stark schwankender Laufzeit (T1 läuft oft ab,
/// Abfrage mit dem I-Frame selbst): Daten kommen genau so an, wie gesendet.
#[test]
fn tiny_frames_with_slow_jittery_channel_arrive_intact() {
    let payload: Vec<u8> = (0..240u32)
        .map(|i| b"ab \r"[(i % 4) as usize] ^ ((i / 4) as u8 & 1))
        .collect();
    let blocks: Vec<&[u8]> = payload.chunks(1).collect();
    for (seed, delay) in (0..120u64).map(|s| (s, if s % 2 == 0 { (20, 2500) } else { (500, 4000) }))
    {
        for loss in [0u8, 5] {
            let r = run(
                ChannelFaults {
                    loss_pct: loss,
                    dup_pct: 0,
                    reorder_pct: 0,
                    delay_ms: delay,
                },
                &blocks,
                b"",
                None,
                seed,
            );
            r.assert_no_false_delivered(&format!("seed {seed}"));
            assert!(
                r.sim.received == payload
                    || (r.sim.timed_out && payload.starts_with(&r.sim.received)),
                "seed {seed} Verlust {loss}: {} von {} Bytes, timed_out={}, gleich Anfang={}",
                r.sim.received.len(),
                payload.len(),
                r.sim.timed_out,
                payload.starts_with(&r.sim.received)
            );
        }
    }
}
