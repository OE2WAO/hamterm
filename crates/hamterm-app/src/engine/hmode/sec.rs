//! hamterm-Modus ab Version 3 in der Engine (Protokoll Abschnitt 9):
//! Handshake (HELLO_B im Paket der Annahmezeile, HELLO_A, CONFIRM),
//! Prüfzeichen an jedem eigenen Block, Prüfung jedes empfangenen Blocks vor
//! der Auswertung, Vertrauensspeicher, sichtbare Hinweise (Zählerlücke,
//! Rufzeichen, „Gegenstelle ohne Signatur“).
//!
//! Die Kryptographie selbst liegt in `crate::hmode::sec` (rein); hier steht
//! nur der Ablauf. Geheimes Material (Stationsschlüssel, flüchtige
//! Schlüssel, Sitzungsschlüssel) bleibt in den `zeroize`-Typen dort und
//! erscheint nie in Meldungen.

use serde::{Deserialize, Serialize};

use super::enc::{Enc, EncryptionInfo, ENC_ROOM};
use super::{answer_ms, offer_ms, HState, Rx};
use crate::engine::state::Engine;
use crate::engine::{CommandReply, Event, SessionId, TransferState};
use crate::hmode::frame::{Block, CH_CHAT, CH_CONTROL, CH_FILE};
use crate::hmode::sec::{
    check_code, fingerprint_text, normalize_call, Check, Handshake, Hello, KeyChange, Session,
    StationKey, AUTH_FAILED, CH_SEC, CTRL_BYE, CTRL_CONFIRM, CTRL_ENC_OFF, CTRL_ENC_REQ,
    CTRL_HELLO, MAX_TAGGED_D, NOT_READY, TAG_LEN,
};
use crate::monitor::wall_ms;
use crate::own_calls::base_call;
use crate::store::TrustStatus;
use crate::vault::SecretKind;

/// Ab dieser Modus-Version: Handshake und Prüfzeichen (Abschnitt 9).
pub(super) const VERSION_SEC: u8 = 3;
/// H des BYE (Kanal 0, Art 0) für sein Prüfzeichen.
pub(super) const H_BYE: u8 = CTRL_BYE;
/// Grund des Modusendes, wenn HELLO bzw. CONFIRM nicht innerhalb der
/// Absprache-Zeitgrenze kommt (9.3 Punkt 4).
pub const WHY_AUTH_TIMEOUT: &str = "Authentisierung: keine Antwort";
/// Grund des Modusendes nach einem BYE ohne gültiges Prüfzeichen (9.5).
pub const WHY_BYE_UNVERIFIED: &str = "Modus beendet (nicht bestätigt)";
/// Lokaler Grund, wenn ein Dateiempfang wegen einer Zählerlücke endet.
pub const WHY_DATA_MISSING: &str = "Daten fehlen";

/// Vertrauen in den Schlüssel der Gegenstelle (Anzeige; 9.9).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TrustLevel {
    Unconfirmed,
    Confirmed,
    /// Warnung (rot), keine Verschlüsselung bis zur Nutzerentscheidung.
    Disputed,
}

/// Sicherheitsstand einer authentisierten Gegenstelle für die Oberfläche
/// (nur bei Version 3 nach abgeschlossenem Handshake).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SecurityInfo {
    /// Signiertes gemeldetes Rufzeichen der Gegenstelle (ohne SSID).
    pub peer_call: String,
    /// Fingerabdruck ihres Stationsschlüssels (`a1b2 c3d4 e5f6 0718`).
    pub peer_fingerprint: String,
    /// Voller öffentlicher Schlüssel der Gegenstelle (hex, 64 Zeichen): die
    /// Oberfläche wählt danach den Schlüssel, nie nach dem Fingerabdruck.
    pub peer_pubkey: String,
    pub trust: TrustLevel,
    /// Prüfcode des Paars (8 × 4 Ziffern, beide Seiten gleich).
    pub check_code: String,
    /// Blöcke mit falschem oder fehlendem Prüfzeichen (9.5).
    pub tag_failures: u64,
    /// Eigener Sendezustand: verschlüsselt mit diesem Schlüssel (9.6);
    /// `None` = Klartext.
    pub encryption: Option<EncryptionInfo>,
    /// Eigene Anfrage zur Verschlüsselung offen.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub enc_pending: Option<EncryptionInfo>,
    /// Anfrage der Gegenstelle wartet auf die Entscheidung des Nutzers
    /// („OE2WAO möchte verschlüsseln“).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub enc_request: Option<EncryptionInfo>,
    /// Ein gültiger Schlüsselwechsel wurde jetzt übernommen.
    pub keychange: bool,
    /// Schlüssel bisher nicht gespeichert.
    pub new_key: bool,
    /// Zum Rufzeichen sind (auch) andere Schlüssel gespeichert.
    pub other_keys: bool,
    /// Gemeldetes und verbundenes Grundrufzeichen unterscheiden sich: nichts
    /// gespeichert, strittig ohne Entscheidung (kein Warnungsdialog).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub call_mismatch: bool,
}

/// Sichtbare Systemzeile im Terminal (Oberfläche formuliert sie, DE/EN).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind")]
pub enum HamtermNote {
    /// „<count> Blöcke fehlen“ (Zählerlücke, 9.5).
    BlocksMissing { count: u64 },
    /// „Modus beendet (nicht bestätigt)“: BYE ohne gültiges Prüfzeichen.
    EndedUnverified,
    /// „nicht lesbarer Block“: gepackter Chat mit falschem Prüfzeichen, der
    /// sich auch probeweise nicht entpacken lässt.
    UnreadableBlock,
    /// „verschlüsselter Block nicht lesbar“ (9.7).
    SecUnreadable,
    /// „Gegenstelle meldet sich als <declared>, verbunden über <seen>“ (9.3).
    CallMismatch { declared: String, seen: String },
    /// „Gegenstelle sieht dich als <seen>“ (9.3).
    SeenAs { seen: String },
    /// „Gegenstelle ohne Signatur“ (Herabstufung, 9.9).
    NoSignature,
    /// „Verschlüsselung ein (von <by>)“; `by` = anfragende Station.
    EncOn {
        by: String,
        encryption: EncryptionInfo,
    },
    /// „Verschlüsselung aus (von <by>)“.
    EncOff { by: String },
    /// „Verschlüsselung beendet (Modus aus)“: Modus endete bei laufender
    /// Verschlüsselung.
    EncEnded,
    /// „Verschlüsselung abgelehnt: <Grund>“ (Grundcode 1..5 nach 9.2).
    EncRefused { reason: u8 },
    /// „verschlüsselter Block verworfen“ (ENC_ACK-Wettlauf, 9.6 Punkt 7).
    SecDiscarded,
    /// „Datei unverschlüsselt empfangen“ (Dateiblock im Klartext, während
    /// die Verschlüsselung gilt).
    UnencryptedFile,
    /// „Dateiübertragung angehalten – Verschlüsselung beendet“: die eigene
    /// Übertragung sendet erst nach „Klartext senden“ weiter.
    FileTxPaused,
}

/// Eigener Stationsschlüssel für einen Handshake.
pub(in crate::engine) struct OwnKey {
    /// Eigenes gemeldetes Rufzeichen (ohne SSID, 9.1).
    pub call: String,
    pub key: StationKey,
    /// Schlüsselwechsel-Nachweis (30 Tage nach dem Wechsel).
    pub kc: Option<KeyChange>,
}

/// Stand des Handshakes.
pub(super) enum Phase {
    /// A: Annahme empfangen, wartet auf HELLO_B.
    WaitHelloB(Box<OwnKey>),
    /// B: HELLO_B gesendet, wartet auf HELLO_A.
    WaitHelloA(Box<Handshake>),
    /// A: HELLO_A gesendet, wartet auf CONFIRM.
    WaitConfirm(Box<Session>),
    /// Abgeschlossen: Blöcke tragen Prüfzeichen.
    Ready(Box<Session>),
    /// Nur kurz während der Verarbeitung eines Handshake-Blocks.
    Busy,
}

/// Gleiches Grundrufzeichen (ohne SSID, Groß/klein egal)?
fn same_base(a: &str, b: &str) -> bool {
    base_call(a) == base_call(b)
}

/// Sicherheit eines laufenden Modus mit Version ≥ 3.
pub(super) struct Sec {
    phase: Phase,
    v_off: u8,
    v_agr: u8,
    own_pk: [u8; 32],
    own_call: String,
    /// Gesehenes Rufzeichen der Gegenstelle (9.1).
    seen: String,
    /// Frist für HELLO bzw. CONFIRM (ms), bis zum Abschluss.
    pub(super) deadline: Option<u64>,
    /// Eingaben während des Handshakes: (Text, gemeldete Sende-Id).
    queued: Vec<(String, u64)>,
    pub(super) info: Option<Box<SecurityInfo>>,
    /// `info` geändert (Prüfzeichen-Fehler): mit der nächsten Zählermeldung hinaus.
    pub(super) dirty: bool,
    /// Verschlüsselung (9.6), erst nach dem Abschluss benutzt.
    pub(super) enc: Enc,
}

impl Sec {
    /// Worauf der Handshake noch wartet (Protokoll).
    pub(super) fn waiting_for(&self) -> &'static str {
        match self.phase {
            Phase::WaitHelloB(_) => "der Schlüssel der angerufenen Station (HELLO)",
            Phase::WaitHelloA(_) => "der Schlüssel der rufenden Station (HELLO)",
            Phase::WaitConfirm(_) => "die Bestätigung der angerufenen Station (CONFIRM)",
            Phase::Busy | Phase::Ready(_) => "nichts",
        }
    }

    fn new(phase: Phase, own: (&OwnKey, &str), v_off: u8, v_agr: u8, deadline: u64) -> Sec {
        Sec {
            phase,
            v_off,
            v_agr,
            own_pk: own.0.key.public(),
            own_call: own.0.call.clone(),
            seen: own.1.to_string(),
            deadline: Some(deadline),
            queued: Vec::new(),
            info: None,
            dirty: false,
            enc: Enc::default(),
        }
    }

    pub(super) fn ready(&self) -> bool {
        matches!(self.phase, Phase::Ready(_))
    }

    fn session_mut(&mut self) -> Option<&mut Session> {
        match &mut self.phase {
            Phase::Ready(s) => Some(s),
            _ => None,
        }
    }

    /// Verschlüsselungszustand und Sitzung (nur abgeschlossen).
    pub(super) fn parts(&mut self) -> Option<(&mut Enc, &mut Session)> {
        match &mut self.phase {
            Phase::Ready(s) => Some((&mut self.enc, s)),
            _ => None,
        }
    }

    /// Beim Modusende: Sitzung (nur abgeschlossen), wartende Eingaben und
    /// der Verschlüsselungszustand (für den Nachlauf).
    pub(super) fn finish(self) -> (Option<Box<Session>>, Vec<(String, u64)>, Enc) {
        let s = match self.phase {
            Phase::Ready(s) => Some(s),
            _ => None,
        };
        (s, self.queued, self.enc)
    }
}

/// Prüfzeichen eines empfangenen Blocks mit der Sitzung prüfen: `D` und
/// das Ergebnis (`None` = SEC-Block, nicht geprüft, zählt als Fehlschlag).
pub(super) fn check_block(s: &mut Session, b: &Block) -> (Option<Check>, Vec<u8>) {
    if b.channel == CH_SEC {
        // Verschlüsselung ist (noch) nicht vereinbart: kein angenommener
        // Schlüssel, der Block ist nicht lesbar (9.6 Punkt 7, 9.7).
        s.note_miss();
        return (None, Vec::new());
    }
    let h = (b.channel << 4) | b.kind;
    let cut = b.payload.len().saturating_sub(TAG_LEN);
    let (d, t) = b.payload.split_at(cut);
    (Some(s.check_in(h, d, t)), d.to_vec())
}

impl Engine {
    pub(super) fn hm_sec_mut(&mut self, id: SessionId) -> Option<&mut Sec> {
        match self.sessions.get_mut(&id).map(|s| &mut s.hmode) {
            Some(HState::Active(a)) => a.sec.as_deref_mut(),
            _ => None,
        }
    }

    pub(in crate::engine) fn hm_has_sec(&self, id: SessionId) -> bool {
        matches!(self.sessions.get(&id).map(|s| &s.hmode),
            Some(HState::Active(a)) if a.sec.is_some())
    }

    /// Platz für das Prüfzeichen in eigenen Blöcken (Version ≥ 3: 8 Byte;
    /// unter Verschlüsselung 17 Byte für Art und AEAD-Kennzeichen, 9.5/9.7).
    /// Maßgeblich ist der Sendezustand jetzt (je Block).
    pub(super) fn hm_tag_room(&self, id: SessionId) -> usize {
        match self.sessions.get(&id).map(|s| &s.hmode) {
            Some(HState::Active(a)) => match a.sec.as_deref() {
                Some(sec) if sec.ready() && sec.enc.tx.is_some() => ENC_ROOM,
                Some(_) => TAG_LEN,
                None => 0,
            },
            _ => 0,
        }
    }

    /// Eigener Stationsschlüssel des Rufzeichens der Sitzung aus dem Tresor,
    /// ohne Entsperr-Abfrage (`Credentials`). `None`: kein Tresor, gesperrt,
    /// Rufzeichen nicht mehr eingetragen oder kein Schlüssel.
    pub(super) fn hm_own_key(&self, id: SessionId) -> Option<OwnKey> {
        let call = normalize_call(&self.session_entry(id)?.call).ok()?;
        let creds = self.credentials.as_deref()?;
        let secret = creds.secret(&call, SecretKind::StationKey).ok()??;
        let (key, kc) = crate::keys::station_key_from_secret(&secret, wall_ms() as i64).ok()?;
        Some(OwnKey { call, key, kc })
    }

    /// Höchste eigene Version jetzt: Version 3 nur mit Stationsschlüssel
    /// und gültigem gesehenem Rufzeichen der Gegenstelle, sonst höchstens 2.
    pub(super) fn hm_max_version(&self, id: SessionId) -> (u8, Option<OwnKey>) {
        if self.mode_version >= VERSION_SEC && self.hm_seen_call(id).is_some() {
            if let Some(k) = self.hm_own_key(id) {
                return (self.mode_version, Some(k));
            }
            if let Some(port) = self.sessions.get(&id).map(|s| s.port) {
                self.debug(
                    port,
                    "hamterm-Modus: kein Stationsschlüssel verfügbar (Tresor gesperrt?) – höchstens Version 2",
                );
            }
        }
        (self.mode_version.min(VERSION_SEC - 1), None)
    }

    /// Gesehenes Rufzeichen der Gegenstelle (Ziel ohne SSID, 9.1).
    pub(super) fn hm_seen_call(&self, id: SessionId) -> Option<String> {
        normalize_call(&self.target(id)?).ok()
    }

    /// A: Sicherheit für den Modus nach einer Annahme mit Version ≥ 3.
    pub(super) fn hm_sec_initiator(
        &self,
        id: SessionId,
        key: Box<OwnKey>,
        v_off: u8,
        v_agr: u8,
    ) -> Option<Box<Sec>> {
        let seen = self.hm_seen_call(id)?;
        let deadline = self.now_ms() + answer_ms(&self.sessions.get(&id)?.link);
        let sec = Sec::new(Phase::Busy, (&key, &seen), v_off, v_agr, deadline);
        let mut sec = Box::new(sec);
        sec.phase = Phase::WaitHelloB(key);
        Some(sec)
    }

    /// B: Annahmezeile und HELLO_B in einem Paket senden. Liefert die
    /// Sicherheit für den Modus; `Err` = nichts gesendet.
    pub(super) fn hm_sec_accept(
        &mut self,
        id: SessionId,
        line: &str,
        key: &OwnKey,
        v_off: u8,
        v_agr: u8,
    ) -> Result<Box<Sec>, String> {
        let seen = self
            .hm_seen_call(id)
            .ok_or_else(|| "Rufzeichen der Gegenstelle ungültig für Version 3".to_string())?;
        let (hs, hello) =
            Handshake::responder(&key.key, &key.call, &seen, v_off, v_agr, key.kc.clone())?;
        let block = Block {
            channel: CH_CONTROL,
            kind: CTRL_HELLO,
            payload: hello.encode()?,
        };
        let cs = self
            .sessions
            .get(&id)
            .and_then(|s| self.ports.get(&s.port))
            .map(|p| p.cfg.tx_charset)
            .unwrap_or_default();
        let mut data = crate::text::encode_tx(&format!("{line}\n"), cs);
        data.extend_from_slice(&crate::hmode::frame::encode(&block)?);
        let sid = self.link_send(id, &data)?;
        let wait = self
            .sessions
            .get_mut(&id)
            .map(|s| {
                s.hidden_sends.insert(sid);
                answer_ms(&s.link)
            })
            .ok_or_else(|| format!("Sitzung {} nicht vorhanden", id.0))?;
        let deadline = self.now_ms() + wait;
        let mut sec = Box::new(Sec::new(Phase::Busy, (key, &seen), v_off, v_agr, deadline));
        sec.phase = Phase::WaitHelloA(Box::new(hs));
        Ok(sec)
    }

    /// Eigener Block: ab dem Abschluss mit Prüfzeichen (`Some`, Nutzdaten
    /// `D ‖ T`); vor dem Abschluss nur Steuerblöcke ohne Prüfzeichen
    /// (`None` = unverändert senden), CHAT/FILE werden abgewiesen.
    pub(super) fn hm_sec_seal(
        &mut self,
        id: SessionId,
        b: &Block,
    ) -> Result<Option<Block>, String> {
        let Some(sec) = self.hm_sec_mut(id) else {
            return Ok(None);
        };
        // Verschlüsselt werden CHAT und FILE (9.6 Punkt 6), CTRL nie.
        let enc_key = match (&sec.phase, b.channel) {
            (Phase::Ready(_), CH_CHAT | CH_FILE) => sec.enc.tx.as_ref().map(|s| s.key),
            _ => None,
        };
        match (sec.session_mut(), enc_key) {
            (Some(s), Some(key)) => {
                let h = (CH_SEC << 4) | b.channel;
                let payload = s.seal_out(h, b.kind, &b.payload, key)?;
                Ok(Some(Block {
                    channel: CH_SEC,
                    kind: b.channel,
                    payload,
                }))
            }
            (Some(s), None) => {
                if b.payload.len() > MAX_TAGGED_D {
                    return Err(format!(
                        "Nutzdaten zu lang ({} > {MAX_TAGGED_D})",
                        b.payload.len()
                    ));
                }
                let t = s.tag_out((b.channel << 4) | b.kind, &b.payload)?;
                let mut payload = b.payload.clone();
                payload.extend_from_slice(&t);
                Ok(Some(Block {
                    channel: b.channel,
                    kind: b.kind,
                    payload,
                }))
            }
            (None, _) if b.channel == CH_CONTROL => Ok(None),
            (None, _) => Err(NOT_READY.into()),
        }
    }

    /// Eingabe während des Handshakes: wartet, die gemeldete Sende-Id ist
    /// ein Platzhalter (`Delivered` kommt mit ihm). `None` = nicht nötig.
    pub(super) fn hm_sec_queue(&mut self, id: SessionId, text: &str) -> Option<u64> {
        let alias = self.next_alias;
        let sec = self.hm_sec_mut(id)?;
        if sec.ready() {
            return None;
        }
        sec.queued.push((text.to_string(), alias));
        self.next_alias += 1;
        Some(alias)
    }

    /// Ab Version 3: Block vor der Auswertung durch Handshake bzw.
    /// Prüfzeichen. `Some((Block mit D, bestätigt))` = weiter auswerten,
    /// `None` = erledigt.
    pub(super) fn hm_sec_filter(&mut self, id: SessionId, b: Block) -> Option<Rx> {
        let ready = self.hm_sec_mut(id)?.ready();
        if ready {
            return self.hm_sec_check(id, b);
        }
        // Vor dem Abschluss: ein BYE ohne Prüfzeichen beendet wie bisher.
        if (b.channel, b.kind) == (CH_CONTROL, CTRL_BYE) {
            return Some(Rx::plain(b, true));
        }
        let sec = self.hm_sec_mut(id)?;
        let phase = std::mem::replace(&mut sec.phase, Phase::Busy);
        let res = match (phase, b.channel, b.kind) {
            (Phase::WaitHelloB(key), CH_CONTROL, CTRL_HELLO) => {
                self.hm_hello_b(id, key, &b.payload)
            }
            (Phase::WaitHelloA(hs), CH_CONTROL, CTRL_HELLO) => self.hm_hello_a(id, *hs, &b.payload),
            (Phase::WaitConfirm(mut s), CH_CONTROL, CTRL_CONFIRM) => {
                if s.check_confirm(&b.payload) {
                    Ok(Phase::Ready(s))
                } else {
                    Err("CONFIRM mit falschem Prüfzeichen".to_string())
                }
            }
            (_, ch, kind) => Err(format!(
                "unerwarteter Block Kanal {ch} Art {kind} ({} B) im Handshake",
                b.payload.len()
            )),
        };
        match res {
            Ok(phase) => {
                let done = matches!(phase, Phase::Ready(_));
                if let Some(sec) = self.hm_sec_mut(id) {
                    sec.phase = phase;
                }
                if done {
                    self.hm_sec_authenticated(id);
                }
            }
            Err(detail) => {
                self.hm_log(id, &format!("hamterm-Modus: {AUTH_FAILED}: {detail}"));
                // Vor dem Abschluss: BYE ohne Prüfzeichen (Sitzung nicht bereit).
                self.hm_end(id, AUTH_FAILED, true);
            }
        }
        None
    }

    /// A: HELLO_B prüfen, HELLO_A senden.
    fn hm_hello_b(
        &mut self,
        id: SessionId,
        key: Box<OwnKey>,
        payload: &[u8],
    ) -> Result<Phase, String> {
        let hello = Hello::decode(payload)?;
        let sec = self.hm_sec_mut(id).ok_or(NOT_READY)?;
        let (v_off, v_agr, seen) = (sec.v_off, sec.v_agr, sec.seen.clone());
        let (hello_a, session) = Handshake::initiator_finish(
            &key.key,
            &key.call,
            &seen,
            v_off,
            v_agr,
            &hello,
            key.kc.clone(),
        )?;
        // Der Stationsschlüssel wird hier freigegeben (gelöscht).
        drop(key);
        let block = Block {
            channel: CH_CONTROL,
            kind: CTRL_HELLO,
            payload: hello_a.encode()?,
        };
        let sid = self.hm_send_block(id, &block)?;
        let now = self.now_ms();
        let s = self.sessions.get_mut(&id).ok_or(NOT_READY)?;
        s.hidden_sends.insert(sid);
        let deadline = now + answer_ms(&s.link);
        if let Some(sec) = self.hm_sec_mut(id) {
            // Frist für das CONFIRM ab dem Senden von HELLO_A.
            sec.deadline = Some(deadline);
        }
        Ok(Phase::WaitConfirm(Box::new(session)))
    }

    /// B: HELLO_A prüfen, Sitzung ableiten, CONFIRM senden.
    fn hm_hello_a(
        &mut self,
        id: SessionId,
        hs: Handshake,
        payload: &[u8],
    ) -> Result<Phase, String> {
        let hello = Hello::decode(payload)?;
        let mut session = hs.responder_finish(&hello)?;
        let t = session.confirm()?;
        let block = Block {
            channel: CH_CONTROL,
            kind: CTRL_CONFIRM,
            payload: t.to_vec(),
        };
        // Phase ist noch `Busy`: das CONFIRM geht ohne weiteres Prüfzeichen.
        let sid = self.hm_send_block(id, &block)?;
        if let Some(s) = self.sessions.get_mut(&id) {
            s.hidden_sends.insert(sid);
        }
        Ok(Phase::Ready(Box::new(session)))
    }

    /// Der Nutzer hat Schlüssel des Rufzeichens `call` neu bewertet: jede
    /// laufende Sitzung mit Version 3 und diesem erklärten Rufzeichen liest
    /// den Status ihres Schlüssels neu und meldet ihn (nur bei Änderung).
    pub(in crate::engine) fn hm_peer_trust_changed(
        &mut self,
        call: &str,
    ) -> Result<CommandReply, String> {
        let call = call.trim().to_ascii_uppercase();
        let ids: Vec<SessionId> = self.sessions.keys().copied().collect();
        for id in ids {
            let Some((peer_call, pk, seen)) = self.hm_sec_mut(id).and_then(|sec| {
                let peer_call = sec.info.as_ref()?.peer_call.clone();
                let seen = sec.seen.clone();
                let pk = sec.session_mut()?.peer_id;
                Some((peer_call, pk, seen))
            }) else {
                continue;
            };
            if peer_call.to_ascii_uppercase() != call {
                continue;
            }
            // Ohne lesbaren Speicher, ohne Eintrag oder bei fremdem
            // Grundrufzeichen vorsichtig: strittig.
            let level = match self
                .directory
                .as_deref()
                .filter(|_| same_base(&peer_call, &seen))
                .map(|d| d.key_status(&peer_call, &pk))
            {
                Some(Ok(Some(TrustStatus::Unconfirmed))) => TrustLevel::Unconfirmed,
                Some(Ok(Some(TrustStatus::Confirmed))) => TrustLevel::Confirmed,
                _ => TrustLevel::Disputed,
            };
            let changed = match self.hm_sec_mut(id).and_then(|s| s.info.as_mut()) {
                Some(i) if i.trust != level => {
                    i.trust = level;
                    true
                }
                _ => false,
            };
            if changed {
                self.hm_emit(id, None, Default::default());
            }
            if level == TrustLevel::Disputed {
                // Strittig: keine Verschlüsselung (mehr), offene Anfragen enden.
                self.hm_enc_disputed(id);
            }
        }
        Ok(CommandReply::None)
    }

    /// Handshake abgeschlossen (A: gültiges CONFIRM, B: CONFIRM gesendet):
    /// Vertrauensspeicher, Anzeige, Hinweise, wartende Eingaben senden.
    fn hm_sec_authenticated(&mut self, id: SessionId) {
        let Some(port) = self.sessions.get(&id).map(|s| s.port) else {
            return;
        };
        let Some(sec) = self.hm_sec_mut(id) else {
            return;
        };
        let (own_pk, own_call, seen) = (sec.own_pk, sec.own_call.clone(), sec.seen.clone());
        let Some(s) = sec.session_mut() else {
            return;
        };
        let (peer_call, peer_id, sees_me, kc) = (
            s.peer_call.clone(),
            s.peer_id,
            s.peer_sees_me.clone(),
            s.peer_keychange.clone(),
        );
        // Erst jetzt (authentisiert) in den Vertrauensspeicher (9.9) – aber
        // nur unter dem verbundenen Grundrufzeichen: Nennt die Gegenstelle ein
        // fremdes, wird nichts gespeichert und die Verbindung gilt als
        // strittig (sonst könnte sie Schlüssel für Fremde vorbelegen).
        let trust = match self.directory.as_deref() {
            Some(_) if !same_base(&peer_call, &seen) => {
                self.debug(
                    port,
                    format!("Vertrauensspeicher: {peer_call} nicht über {seen} verbunden, nichts gespeichert"),
                );
                None
            }
            Some(d) => d
                .key_seen(&peer_call, &peer_id, wall_ms() as i64, kc.as_ref())
                .map_err(|e| self.debug(port, format!("Vertrauensspeicher: {e}")))
                .ok(),
            None => {
                self.debug(port, "Vertrauensspeicher nicht verfügbar");
                None
            }
        };
        // Ohne Vertrauensspeicher vorsichtig: strittig (keine Verschlüsselung).
        let level = match trust.map(|t| t.status) {
            Some(TrustStatus::Unconfirmed) => TrustLevel::Unconfirmed,
            Some(TrustStatus::Confirmed) => TrustLevel::Confirmed,
            _ => TrustLevel::Disputed,
        };
        let info = SecurityInfo {
            peer_call: peer_call.clone(),
            peer_fingerprint: fingerprint_text(&peer_id),
            peer_pubkey: peer_id.iter().map(|b| format!("{b:02x}")).collect(),
            trust: level,
            check_code: check_code(&own_pk, &peer_id),
            tag_failures: 0,
            encryption: None,
            enc_pending: None,
            enc_request: None,
            keychange: trust.is_some_and(|t| t.keychange_applied),
            new_key: trust.is_some_and(|t| t.is_new),
            other_keys: trust.is_some_and(|t| t.other_keys),
            call_mismatch: !same_base(&peer_call, &seen),
        };
        let fp = info.peer_fingerprint.clone();
        let queued = match self.hm_sec_mut(id) {
            Some(sec) => {
                sec.deadline = None;
                sec.info = Some(Box::new(info));
                std::mem::take(&mut sec.queued)
            }
            None => Vec::new(),
        };
        if let Some(s) = self.sessions.get_mut(&id) {
            s.hm_v3_seen = true;
            s.hm_watch = None;
            s.hm_no_sig = false;
        }
        self.debug(
            port,
            format!("hamterm-Modus: {peer_call} authentisiert ({fp}, {level:?})"),
        );
        if !same_base(&peer_call, &seen) {
            self.hm_note(
                id,
                HamtermNote::CallMismatch {
                    declared: peer_call,
                    seen,
                },
            );
        }
        if sees_me != own_call {
            self.hm_note(id, HamtermNote::SeenAs { seen: sees_me });
        }
        self.hm_emit(id, None, Default::default());
        for (text, alias) in queued {
            match self.hm_send_chat(id, &text) {
                Ok(real) => {
                    if let Some(s) = self.sessions.get_mut(&id) {
                        s.send_alias.insert(real, alias);
                    }
                }
                Err(e) => self.debug(port, format!("Eingabe nicht gesendet: {e}")),
            }
        }
    }

    /// Nach dem Handshake: Prüfzeichen prüfen, Fehlschläge zählen, Lücken
    /// behandeln, Steuerblöcke nach 9.2/9.5 filtern.
    fn hm_sec_check(&mut self, id: SessionId, b: Block) -> Option<Rx> {
        let port = self.sessions.get(&id)?.port;
        if b.channel == CH_SEC {
            // Öffnen mit den angenommenen Schlüsseln (9.6 Punkt 7, 9.7).
            return self.hm_enc_open(id, b);
        }
        let (check, d) = check_block(self.hm_sec_mut(id)?.session_mut()?, &b);
        let verified = match check {
            None => {
                // Nicht erreichbar: SEC geht oben zum Öffnen.
                self.hm_tag_failures(id, 1);
                self.hm_note(id, HamtermNote::SecUnreadable);
                return None;
            }
            Some(Check::Miss) => {
                self.hm_tag_failures(id, 1);
                self.debug(
                    port,
                    format!(
                        "hamterm-Modus: Block Kanal {} Art {} ohne gültiges Prüfzeichen",
                        b.channel, b.kind
                    ),
                );
                false
            }
            Some(Check::Hit { gap, uncounted }) => {
                if uncounted > 0 {
                    self.hm_tag_failures(id, uncounted);
                }
                if gap > 0 {
                    self.hm_gap(id, gap);
                }
                true
            }
        };
        let b = Block {
            channel: b.channel,
            kind: b.kind,
            payload: d,
        };
        match (b.channel, b.kind) {
            (CH_CONTROL, CTRL_BYE) => {
                let ok = verified && b.payload.is_empty();
                Some(Rx::plain(b, ok))
            }
            (CH_CONTROL, kind @ CTRL_ENC_REQ..=CTRL_ENC_OFF) if verified => {
                // Steuerblöcke bleiben Klartext mit Prüfzeichen (keine Warnung).
                self.hm_enc_ctrl(id, kind, &b.payload);
                None
            }
            (CH_CONTROL, kind) => {
                // HELLO/CONFIRM nach dem Handshake, ENC_* ohne gültiges
                // Prüfzeichen, unbekannte Arten: verworfen, ändern nie den Zustand.
                self.debug(
                    port,
                    format!(
                        "hamterm-Modus: Steuerblock Art {kind} ({} B) verworfen",
                        b.payload.len()
                    ),
                );
                None
            }
            (CH_FILE, _) if !verified => {
                self.debug(
                    port,
                    "hamterm-Datei: Block ohne gültiges Prüfzeichen verworfen",
                );
                None
            }
            _ => {
                // Klartext-CHAT/FILE: Warnung, wenn die Verschlüsselung gilt.
                let unencrypted = self.hm_enc_plain(id, b.channel, verified);
                Some(Rx {
                    block: b,
                    verified,
                    encryption: None,
                    unencrypted,
                })
            }
        }
    }

    /// Zählerlücke: Hinweis, laufenden Dateiempfang abbrechen, Chat-Entpacker
    /// sperren (9.5).
    pub(super) fn hm_gap(&mut self, id: SessionId, gap: u64) {
        if let Some(port) = self.sessions.get(&id).map(|s| s.port) {
            self.debug(
                port,
                format!("hamterm-Modus: {gap} Blöcke fehlen (Zählerlücke)"),
            );
        }
        self.hm_note(id, HamtermNote::BlocksMissing { count: gap });
        let rx = match self.sessions.get_mut(&id).map(|s| &mut s.hmode) {
            Some(HState::Active(a)) => {
                if let Some(u) = a.unz.as_mut() {
                    u.lock();
                }
                a.rx.is_some()
            }
            _ => false,
        };
        if rx {
            self.hm_rx_end(
                id,
                TransferState::Failed,
                Some(WHY_DATA_MISSING.into()),
                true,
                false,
            );
        }
    }

    pub(super) fn hm_tag_failures(&mut self, id: SessionId, n: u64) {
        if let Some(sec) = self.hm_sec_mut(id) {
            if let Some(i) = sec.info.as_mut() {
                i.tag_failures = i.tag_failures.saturating_add(n);
                sec.dirty = true;
            }
        }
    }

    pub(super) fn hm_note(&self, id: SessionId, note: HamtermNote) {
        self.emit(Event::HamtermNote { id, note });
    }

    // --- Herabstufung (9.9) ---

    /// Verbindungsaufbau bzw. Zielwechsel: Merken, ob die Zielstation schon
    /// als Version-3-Gegenstelle bekannt war (vor dieser Verbindung), und
    /// dann eine Frist für den Hinweis „Gegenstelle ohne Signatur“ setzen.
    pub(in crate::engine) fn hm_watch_start(&mut self, id: SessionId) {
        let known = self.hm_seen_call(id).is_some_and(|c| {
            self.directory
                .as_deref()
                .is_some_and(|d| d.peer_known(&c).unwrap_or(false))
        });
        let now = self.now_ms();
        let Some(s) = self.sessions.get_mut(&id) else {
            return;
        };
        let had = s.hm_no_sig;
        s.hm_known = known;
        s.hm_v3_seen = false;
        s.hm_no_sig = false;
        // Kennzeile, Angebot und Handshake: zweimal die Absprache-Frist.
        s.hm_watch = known.then(|| now + 2 * offer_ms(s.link.params()));
        if had {
            self.hm_emit(id, None, Default::default());
        }
    }

    /// Kein Modus mit Version 3 zustande gekommen (`why` fürs Debug): bei
    /// einer bekannten Gegenstelle „Gegenstelle ohne Signatur“ (Systemzeile
    /// einmal je Sitzung und Station, Kennzeichen in `HamtermInfo` bleibt). Nur wenn die eigene Seite Version 3
    /// kann (Einstellung an, Stationsschlüssel verfügbar).
    pub(super) fn hm_downgrade(&mut self, id: SessionId, why: &str) {
        let Some(s) = self.sessions.get(&id) else {
            return;
        };
        if s.hm_v3_seen || !s.hm_known {
            return;
        }
        let port = s.port;
        if !self.settings.advanced.hamterm_mode
            || self.mode_version < VERSION_SEC
            || self.hm_own_key(id).is_none()
        {
            return;
        }
        let call = self.hm_seen_call(id);
        let mut first = true;
        if let Some(s) = self.sessions.get_mut(&id) {
            s.hm_v3_seen = true;
            s.hm_watch = None;
            s.hm_no_sig = true;
            first = s.hm_sig_noted != call;
            s.hm_sig_noted = call;
        }
        let target = self.target(id).unwrap_or_default();
        self.debug(
            port,
            format!("hamterm-Modus: {target} ohne Signatur ({why})"),
        );
        // Systemzeile nur einmal je Station; die Info-Spalte zeigt es weiter an.
        if first {
            self.hm_note(id, HamtermNote::NoSignature);
        }
        self.hm_emit(id, None, Default::default());
    }

    /// Frist des Hinweises abgelaufen: läuft gerade Absprache oder Handshake,
    /// wird verlängert, sonst geprüft.
    pub(super) fn hm_watch_tick(&mut self, id: SessionId, now: u64) {
        let Some(s) = self.sessions.get_mut(&id) else {
            return;
        };
        if !s.hm_watch.is_some_and(|d| d <= now) {
            return;
        }
        let busy = match &s.hmode {
            HState::Offered { .. } => true,
            HState::Active(a) => a.sec.as_ref().is_some_and(|x| !x.ready()),
            HState::Off => false,
        };
        if busy {
            s.hm_watch = Some(now + offer_ms(s.link.params()));
            return;
        }
        s.hm_watch = None;
        self.hm_downgrade(id, "keine Version 3 innerhalb der Frist");
    }

    /// Kennzeile mit `H` vom Ziel: im Vertrauensspeicher merken (9.9).
    pub(super) fn hm_mark_h_seen(&self, id: SessionId) {
        let (Some(call), Some(d)) = (self.hm_seen_call(id), self.directory.as_deref()) else {
            return;
        };
        if let Err(e) = d.h_seen_mark(&call) {
            if let Some(port) = self.sessions.get(&id).map(|s| s.port) {
                self.debug(port, format!("Vertrauensspeicher: {e}"));
            }
        }
    }
}
