//! Verschlüsselung im hamterm-Modus ab Version 3 (Protokoll 9.6–9.8):
//! Anfrage und Antwort über die Steuerblöcke ENC_REQ/ENC_ACK/ENC_NO/ENC_OFF,
//! Sende- und Empfangszustand je Richtung mit eigenem Umschaltpunkt,
//! Kreuzungsfenster, Wettlauf nach eigenem Aufgeben, Sperre der Eingabe
//! nach einem Ende durch die Gegenstelle.
//!
//! Nur mit eingeschalteten Notfallfunktionen und nach abgeschlossenem
//! Handshake; das Vertrauen in den Schlüssel der Gegenstelle wird bei jeder
//! Entscheidung frisch aus dem Vertrauensspeicher gelesen. Die
//! Kryptographie liegt in `crate::hmode::sec` (`seal_out`, `try_open_in`,
//! `group_keys`); Gruppenschlüssel kommen versiegelt aus dem
//! Stationsverzeichnis und werden nur in der Sitzung abgeleitet.

use serde::{Deserialize, Serialize};

use super::offer_ms;
use super::sec::HamtermNote;
use super::Rx;
use crate::engine::state::Engine;
use crate::engine::{CommandReply, SessionId};
use crate::hmode::frame::{Block, CH_CONTROL, CH_FILE};
use crate::hmode::sec::{
    EncKey, Role, AEAD_TAG, CTRL_ENC_ACK, CTRL_ENC_NO, CTRL_ENC_OFF, CTRL_ENC_REQ,
};
use crate::store::TrustStatus;

/// So lange (ms) wartet eine Anfrage auf die Entscheidung des Nutzers der
/// Gegenstelle (9.6 Punkt 2); die anfragende Seite wartet zusätzlich die
/// Absprache-Zeitgrenze.
pub const ENC_ANSWER_MS: u64 = 60_000;
/// Platz für Art und AEAD-Kennzeichen eines SEC-Blocks (`L = n + 17`, 9.7).
pub(super) const ENC_ROOM: usize = 1 + AEAD_TAG;

/// Grundcodes von ENC_NO (9.2).
pub const ENC_NO_EMERGENCY: u8 = 1;
pub const ENC_NO_DISPUTED: u8 = 2;
pub const ENC_NO_GROUP: u8 = 3;
pub const ENC_NO_USER: u8 = 4;
pub const ENC_NO_ANSWER: u8 = 5;

pub const MSG_EMERGENCY_OFF: &str = "Notfallfunktionen sind ausgeschaltet";
pub const MSG_ENC_NOT_READY: &str =
    "Inhaltsschutz nur im hamterm-Modus mit Signatur (Version 3, Handshake abgeschlossen)";
pub const MSG_ENC_DISPUTED: &str = "Schlüssel der Gegenstelle strittig – kein Inhaltsschutz";
pub const MSG_ENC_ON: &str = "Inhaltsschutz läuft schon";
pub const MSG_ENC_BUSY: &str = "Anfrage zum Inhaltsschutz läuft schon";
pub const MSG_ENC_PEER_ASKS: &str = "Die Gegenstelle fragt gerade selbst an";
pub const MSG_ENC_IS_OFF: &str = "Inhaltsschutz ist aus";
pub const MSG_ENC_NO_REQUEST: &str = "Keine Anfrage zum Inhaltsschutz offen";
pub const MSG_ENC_SETTLING: &str =
    "Die letzte Anfrage zum Inhaltsschutz wird noch abgewickelt – bitte kurz warten";
pub const MSG_ENC_ACK_FAILED: &str = "Annahme nicht gesendet – Anfrage bleibt offen";
pub const MSG_GROUP_MISSING: &str = "Gruppenschlüssel nicht vorhanden oder nicht lesbar";
/// Eingabe gesperrt, nachdem die Verschlüsselung ohne eigenes Zutun endete.
pub const MSG_PLAIN_LOCKED: &str = "Inhaltsschutz beendet – Klartext senden?";

/// Art der Verschlüsselung (Anzeige).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum EncMethod {
    Station,
    Group,
}

/// Verwendeter Schlüssel für die Oberfläche: „Stationsschlüssel“ bzw.
/// „Gruppe <Name>“. Nie geheimes Material.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct EncryptionInfo {
    pub method: EncMethod,
    /// Name des Gruppenschlüssels.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub group: Option<String>,
    /// Kennung des Gruppenschlüssels (hex, 8 Zeichen).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub group_id: Option<String>,
}

/// Auswahl einer Anfrage bzw. eines Zustands: Schlüssel und Gruppenname.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Sel {
    pub key: EncKey,
    pub name: Option<String>,
}

impl Sel {
    pub(super) fn station() -> Sel {
        Sel {
            key: EncKey::Station,
            name: None,
        }
    }

    /// D von ENC_REQ/ENC_ACK: `01` bzw. `02 ‖ Kennung`.
    pub(super) fn wire(&self) -> Vec<u8> {
        match self.key {
            EncKey::Station => vec![1],
            EncKey::Group(id) => {
                let mut v = vec![2];
                v.extend_from_slice(&id);
                v
            }
        }
    }

    /// Streng: genau `01` oder `02 ‖ Kennung (4)`, sonst ungültig.
    pub(super) fn parse(d: &[u8]) -> Option<EncKey> {
        match d {
            [1] => Some(EncKey::Station),
            [2, a, b, c, e] => Some(EncKey::Group([*a, *b, *c, *e])),
            _ => None,
        }
    }

    pub(super) fn info(&self) -> EncryptionInfo {
        match self.key {
            EncKey::Station => EncryptionInfo {
                method: EncMethod::Station,
                group: None,
                group_id: None,
            },
            EncKey::Group(id) => EncryptionInfo {
                method: EncMethod::Group,
                group: Some(self.name.clone().unwrap_or_default()),
                group_id: Some(id.iter().map(|b| format!("{b:02x}")).collect()),
            },
        }
    }
}

/// Mit welchem angenommenen Zustand ein SEC-Block geöffnet wurde.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Slot {
    /// Aktueller Empfangszustand.
    Current,
    /// Bisheriger Zustand im Kreuzungsfenster (9.6 Punkt 7).
    Prev,
    /// Angefragter Schlüssel nach eigenem Aufgeben (ENC_ACK-Wettlauf).
    Race,
}

/// Verschlüsselungszustand einer Sitzung mit abgeschlossenem Handshake.
#[derive(Default)]
pub(super) struct Enc {
    /// Sendezustand: `None` = Klartext.
    pub tx: Option<Sel>,
    /// Empfangszustand (Gegenstelle → eigene Seite).
    pub rx: Option<Sel>,
    /// Kreuzungsfenster: bisheriger Empfangszustand, angenommen bis zum
    /// ersten Block der Gegenstelle im neuen Zustand, längstens bis `until`.
    prev: Option<(Option<Sel>, u64)>,
    /// Eigene offene Anfrage, Aufgeben bei Ablauf (ms).
    own_req: Option<(Sel, u64)>,
    /// Anfrage der Gegenstelle, wartet auf den Nutzer bis (ms).
    peer_req: Option<(Sel, u64)>,
    /// Nach eigenem Aufgeben: SEC-Blöcke unter diesem Schlüssel werden bis
    /// zum ersten Klartextblock der Gegenstelle geöffnet und verworfen.
    race: Option<Sel>,
    /// Bis hierhin (ms) kann ein verspätetes ENC_ACK zur aufgegebenen
    /// Anfrage noch unterwegs sein: keine neue Anfrage (es würde ihr sonst
    /// zugeschrieben).
    race_until: u64,
    /// Warnung „unverschlüsselt empfangen“ für Dateiblöcke schon gegeben.
    file_warned: bool,
}

impl Enc {
    /// Verschlüsselung in einer Richtung an.
    pub(super) fn on(&self) -> bool {
        self.tx.is_some() || self.rx.is_some()
    }

    /// Nächste Frist (Antwort auf eine Anfrage).
    pub(super) fn deadline(&self) -> Option<u64> {
        [
            self.own_req.as_ref().map(|r| r.1),
            self.peer_req.as_ref().map(|r| r.1),
        ]
        .into_iter()
        .flatten()
        .min()
    }

    /// Empfangszustand am eigenen Umschaltpunkt wechseln; der bisherige
    /// gilt noch im Kreuzungsfenster bis `until`.
    pub(super) fn switch_rx(&mut self, new: Option<Sel>, until: u64) {
        let old = std::mem::replace(&mut self.rx, new);
        self.prev = Some((old, until));
        self.file_warned = false;
        if self.rx.is_some() {
            self.race = None;
        }
    }

    /// Angenommene Schlüssel für einen SEC-Block zum Zeitpunkt `now`, in
    /// dieser Reihenfolge: aktueller Zustand, bisheriger (nur im
    /// Kreuzungsfenster), Wettlauf. Ohne angenommenen Schlüssel leer: der
    /// Block ist dann ohne Öffnungsversuch nicht lesbar.
    pub(super) fn candidates(&self, now: u64) -> Vec<(Sel, Slot)> {
        let mut v: Vec<(Sel, Slot)> = Vec::new();
        let add = |s: &Sel, slot: Slot, v: &mut Vec<(Sel, Slot)>| {
            if !v.iter().any(|(x, _)| x.key == s.key) {
                v.push((s.clone(), slot));
            }
        };
        if let Some(r) = &self.rx {
            add(r, Slot::Current, &mut v);
        }
        if let Some((Some(p), until)) = &self.prev {
            if now < *until {
                add(p, Slot::Prev, &mut v);
            }
        }
        if let Some(r) = &self.race {
            add(r, Slot::Race, &mut v);
        }
        v
    }

    /// Ein SEC-Block ließ sich unter `slot` öffnen: der erste Block im
    /// neuen Zustand schließt das Kreuzungsfenster.
    pub(super) fn opened(&mut self, slot: Slot) {
        if slot == Slot::Current {
            self.prev = None;
        }
    }

    /// Bestätigter Klartext-Block (CHAT/FILE) der Gegenstelle. `true` =
    /// Warnung „unverschlüsselt empfangen“ (Station oder Gruppe gilt, auch
    /// im Kreuzungsfenster). Gilt Klartext, ist er der erste Block im neuen
    /// Zustand und schließt das Fenster. Beendet den Wettlauf.
    pub(super) fn plain_seen(&mut self) -> bool {
        self.race = None;
        if self.rx.is_some() {
            true
        } else {
            self.prev = None;
            false
        }
    }

    /// Anzeige in `SecurityInfo`.
    pub(super) fn fill(&self, i: &mut super::SecurityInfo) {
        i.encryption = self.tx.as_ref().map(Sel::info);
        i.enc_pending = self.own_req.as_ref().map(|r| r.0.info());
        i.enc_request = self.peer_req.as_ref().map(|r| r.0.info());
    }
}

impl Engine {
    /// Notfallfunktionen an (nur mit bestätigtem Rechtshinweis).
    fn hm_emergency_on(&self) -> bool {
        let e = &self.settings.advanced.emergency;
        e.enabled && e.validate().is_ok()
    }

    /// Verschlüsselungszustand (nur mit abgeschlossenem Handshake).
    fn hm_enc(&mut self, id: SessionId) -> Option<&mut Enc> {
        self.hm_sec_mut(id)?.parts().map(|(e, _)| e)
    }

    fn hm_enc_ready(&mut self, id: SessionId) -> bool {
        self.hm_enc(id).is_some()
    }

    /// Ist der Schlüssel der Gegenstelle jetzt strittig? Frisch aus dem
    /// Vertrauensspeicher; ohne Speicher bzw. Eintrag vorsichtig: ja.
    fn hm_peer_disputed(&mut self, id: SessionId) -> bool {
        let Some((call, pk)) = self.hm_sec_mut(id).and_then(|sec| {
            let call = sec.info.as_ref()?.peer_call.clone();
            let pk = sec.parts()?.1.peer_id;
            Some((call, pk))
        }) else {
            return true;
        };
        !matches!(
            self.directory.as_deref().map(|d| d.key_status(&call, &pk)),
            Some(Ok(Some(TrustStatus::Unconfirmed | TrustStatus::Confirmed)))
        )
    }

    fn hm_enc_port_debug(&self, id: SessionId, text: String) {
        if let Some(port) = self.sessions.get(&id).map(|s| s.port) {
            self.debug(port, format!("hamterm-Inhaltsschutz: {text}"));
        }
    }

    /// Eigener Steuerblock ENC_* (Klartext mit Prüfzeichen, Zustellung nicht gemeldet).
    fn hm_enc_send(&mut self, id: SessionId, kind: u8, d: Vec<u8>) -> Result<(), String> {
        let block = Block {
            channel: CH_CONTROL,
            kind,
            payload: d,
        };
        let sid = self.hm_send_block(id, &block)?;
        if let Some(s) = self.sessions.get_mut(&id) {
            s.hidden_sends.insert(sid);
        }
        Ok(())
    }

    fn hm_enc_send_logged(&mut self, id: SessionId, kind: u8, d: Vec<u8>) {
        if let Err(e) = self.hm_enc_send(id, kind, d) {
            self.hm_enc_port_debug(id, format!("Steuerblock Art {kind} nicht gesendet: {e}"));
        }
    }

    /// Gruppenschlüssel aus dem Stationsverzeichnis öffnen (Tresor ohne
    /// Entsperr-Abfrage) und die Gruppen-Sitzungsschlüssel ableiten (9.8).
    fn hm_enc_group(&mut self, id: SessionId, gid: [u8; 4]) -> Result<Sel, String> {
        let (name, sealed) = self
            .directory
            .as_deref()
            .ok_or(MSG_GROUP_MISSING)?
            .group_key_sealed(&gid)?
            .ok_or(MSG_GROUP_MISSING)?;
        let creds = self.credentials.as_deref().ok_or(MSG_GROUP_MISSING)?;
        let g = crate::store::groupkeys::unseal_row(&gid, name, &sealed, |s| creds.open_sealed(s))?;
        let (_, s) = self
            .hm_sec_mut(id)
            .and_then(|sec| sec.parts())
            .ok_or(MSG_ENC_NOT_READY)?;
        let derived = s.group_keys(&g.key)?;
        if derived != gid {
            return Err(MSG_GROUP_MISSING.into());
        }
        Ok(Sel {
            key: EncKey::Group(gid),
            name: Some(g.name.clone()),
        })
    }

    /// Prüfungen vor einer Annahme (Reihenfolge der Grundcodes 1, 2, 3).
    fn hm_enc_check(&mut self, id: SessionId, key: EncKey) -> Result<Sel, u8> {
        if !self.hm_emergency_on() {
            return Err(ENC_NO_EMERGENCY);
        }
        if self.hm_peer_disputed(id) {
            return Err(ENC_NO_DISPUTED);
        }
        match key {
            EncKey::Station => Ok(Sel::station()),
            EncKey::Group(g) => self.hm_enc_group(id, g).map_err(|e| {
                self.hm_enc_port_debug(id, format!("Gruppe unbekannt: {e}"));
                ENC_NO_GROUP
            }),
        }
    }

    fn hm_enc_wait_ms(&self, id: SessionId) -> u64 {
        self.sessions
            .get(&id)
            .map_or(super::OFFER_TIMEOUT_MS, |s| offer_ms(s.link.params()))
    }

    fn hm_peer_call(&mut self, id: SessionId) -> String {
        self.hm_sec_mut(id)
            .and_then(|s| s.info.as_ref().map(|i| i.peer_call.clone()))
            .unwrap_or_default()
    }

    /// Eigenes Rufzeichen der Sitzung (ohne SSID).
    fn hm_own_call(&self, id: SessionId) -> String {
        self.session_entry(id)
            .and_then(|e| crate::hmode::sec::normalize_call(&e.call).ok())
            .unwrap_or_default()
    }

    // --- Befehle der Oberfläche ---

    /// `Command::EncryptionRequest`: ENC_REQ mit Stationsschlüssel bzw. Gruppe.
    pub(in crate::engine) fn hm_enc_request(
        &mut self,
        id: SessionId,
        group: Option<[u8; 4]>,
    ) -> Result<CommandReply, String> {
        if !self.hm_emergency_on() {
            return Err(MSG_EMERGENCY_OFF.into());
        }
        let enc = self.hm_enc(id).ok_or(MSG_ENC_NOT_READY)?;
        if enc.on() {
            return Err(MSG_ENC_ON.into());
        }
        if enc.own_req.is_some() {
            return Err(MSG_ENC_BUSY.into());
        }
        if enc.peer_req.is_some() {
            return Err(MSG_ENC_PEER_ASKS.into());
        }
        let settling = enc.race.is_some() && enc.race_until > self.now_ms();
        if settling {
            return Err(MSG_ENC_SETTLING.into());
        }
        if self.hm_peer_disputed(id) {
            return Err(MSG_ENC_DISPUTED.into());
        }
        let sel = match group {
            None => Sel::station(),
            Some(g) => self.hm_enc_group(id, g)?,
        };
        self.hm_enc_send(id, CTRL_ENC_REQ, sel.wire())?;
        let until = self.now_ms() + ENC_ANSWER_MS + self.hm_enc_wait_ms(id);
        self.hm_enc_port_debug(id, "Anfrage gesendet".into());
        if let Some(enc) = self.hm_enc(id) {
            // Ein laufender Wettlauf bleibt: späte SEC-Blöcke unter dem
            // aufgegebenen Schlüssel werden weiter verworfen (M6).
            enc.own_req = Some((sel, until));
        }
        self.hm_emit(id, None, Default::default());
        Ok(CommandReply::None)
    }

    /// `Command::EncryptionAnswer`: Entscheidung des Nutzers über die
    /// Anfrage der Gegenstelle.
    pub(in crate::engine) fn hm_enc_answer(
        &mut self,
        id: SessionId,
        accept: bool,
    ) -> Result<CommandReply, String> {
        let (sel, until) = self
            .hm_enc(id)
            .and_then(|e| e.peer_req.take())
            .ok_or(MSG_ENC_NO_REQUEST)?;
        if !accept {
            self.hm_enc_send_logged(id, CTRL_ENC_NO, vec![ENC_NO_USER]);
            self.hm_enc_port_debug(id, "Anfrage abgelehnt (Nutzer)".into());
            self.hm_emit(id, None, Default::default());
            return Ok(CommandReply::None);
        }
        // Zwischenzeitlich geändert (Notfallfunktionen, Vertrauen)? Neu prüfen.
        match self.hm_enc_check(id, sel.key) {
            Ok(sel) => {
                if !self.hm_enc_accept(id, sel, until) {
                    return Err(MSG_ENC_ACK_FAILED.into());
                }
            }
            Err(r) => {
                self.hm_enc_send_logged(id, CTRL_ENC_NO, vec![r]);
                self.hm_emit(id, None, Default::default());
                return Err(match r {
                    ENC_NO_EMERGENCY => MSG_EMERGENCY_OFF,
                    ENC_NO_DISPUTED => MSG_ENC_DISPUTED,
                    _ => MSG_GROUP_MISSING,
                }
                .into());
            }
        }
        Ok(CommandReply::None)
    }

    /// `Command::EncryptionOff`: eigene Verschlüsselung beenden bzw. eine
    /// offene eigene Anfrage zurückziehen.
    pub(in crate::engine) fn hm_enc_off(&mut self, id: SessionId) -> Result<CommandReply, String> {
        let enc = self.hm_enc(id).ok_or(MSG_ENC_IS_OFF)?;
        if enc.own_req.is_some() {
            self.hm_enc_abandon(id);
            self.hm_emit(id, None, Default::default());
            return Ok(CommandReply::None);
        }
        if !enc.on() {
            return Err(MSG_ENC_IS_OFF.into());
        }
        self.hm_enc_stop(id, false);
        Ok(CommandReply::None)
    }

    /// `Command::ConfirmPlaintext`: Nutzer bestätigt, wieder im Klartext zu senden.
    pub(in crate::engine) fn hm_confirm_plaintext(
        &mut self,
        id: SessionId,
    ) -> Result<CommandReply, String> {
        let s = self
            .sessions
            .get_mut(&id)
            .ok_or_else(|| format!("Sitzung {} nicht vorhanden", id.0))?;
        if std::mem::take(&mut s.hm_plain_lock) {
            self.hm_emit(id, None, Default::default());
            // Angehaltene Dateiübertragung läuft jetzt im Klartext weiter.
            self.hm_file_resume(id);
        }
        Ok(CommandReply::None)
    }

    /// Eingabe sperren (9.6 Punkt 5). Eine laufende eigene Dateiübertragung
    /// hält an (keine DATA/END-Blöcke), bis der Nutzer den Klartext bestätigt;
    /// läuft dabei ihre Frist ab, endet sie fortsetzbar (Abschnitt 7).
    fn hm_enc_lock(&mut self, id: SessionId) {
        let Some(s) = self.sessions.get_mut(&id) else {
            return;
        };
        if std::mem::replace(&mut s.hm_plain_lock, true) {
            return;
        }
        if self.hm_file_tx_running(id) {
            self.hm_enc_port_debug(id, "Dateiübertragung angehalten".into());
            self.hm_note(id, HamtermNote::FileTxPaused);
        }
    }

    // --- Abläufe ---

    /// Annehmen: ENC_ACK senden, danach (ab dem nächsten Block) verschlüsseln.
    /// Lässt sich das ENC_ACK nicht senden, bleibt die Anfrage bis `until`
    /// offen (Rückfrage; danach ENC_NO 5), statt die Gegenstelle ohne
    /// Antwort warten zu lassen. `false` = nicht angenommen.
    fn hm_enc_accept(&mut self, id: SessionId, sel: Sel, until_req: u64) -> bool {
        if let Err(e) = self.hm_enc_send(id, CTRL_ENC_ACK, sel.wire()) {
            self.hm_enc_port_debug(id, format!("Annahme nicht gesendet: {e}"));
            if let Some(enc) = self.hm_enc(id) {
                enc.peer_req = Some((sel, until_req));
            }
            self.hm_emit(id, None, Default::default());
            return false;
        }
        let until = self.now_ms() + self.hm_enc_wait_ms(id);
        let by = self.hm_peer_call(id);
        if let Some(enc) = self.hm_enc(id) {
            enc.tx = Some(sel.clone());
            enc.switch_rx(Some(sel.clone()), until);
        }
        self.hm_enc_port_debug(id, format!("ein ({by}, angenommen)"));
        self.hm_note(
            id,
            HamtermNote::EncOn {
                by,
                encryption: sel.info(),
            },
        );
        self.hm_emit(id, None, Default::default());
        true
    }

    /// Eigene Anfrage aufgeben: ENC_OFF, damit eine Gegenstelle, deren
    /// ENC_ACK unterwegs ist, wieder ausschaltet; ihre SEC-Blöcke unter dem
    /// angefragten Schlüssel werden bis zu ihrem ersten Klartextblock
    /// verworfen (ENC_ACK-Wettlauf).
    fn hm_enc_abandon(&mut self, id: SessionId) {
        let Some((sel, _)) = self.hm_enc(id).and_then(|e| e.own_req.take()) else {
            return;
        };
        self.hm_enc_send_logged(id, CTRL_ENC_OFF, Vec::new());
        let until = self.now_ms() + self.hm_enc_wait_ms(id);
        if let Some(enc) = self.hm_enc(id) {
            enc.race = Some(sel);
            enc.race_until = until;
        }
        self.hm_enc_port_debug(id, "eigene Anfrage aufgegeben, ENC_OFF gesendet".into());
    }

    /// Verschlüsselung von der eigenen Seite beenden: ENC_OFF, danach
    /// Klartext. `lock`: Eingabe sperren (Ende ohne ausdrücklichen Wunsch
    /// des Nutzers, z. B. Schlüssel wurde strittig).
    fn hm_enc_stop(&mut self, id: SessionId, lock: bool) {
        self.hm_enc_send_logged(id, CTRL_ENC_OFF, Vec::new());
        let until = self.now_ms() + self.hm_enc_wait_ms(id);
        if let Some(enc) = self.hm_enc(id) {
            enc.tx = None;
            enc.switch_rx(None, until);
        }
        if lock {
            self.hm_enc_lock(id);
        }
        let by = self.hm_own_call(id);
        self.hm_enc_port_debug(id, format!("aus ({by})"));
        self.hm_note(id, HamtermNote::EncOff { by });
        self.hm_emit(id, None, Default::default());
    }

    /// Bestätigter Steuerblock ENC_* der Gegenstelle (9.6). Ungültige
    /// Nutzdaten und unpassende Antworten werden verworfen.
    pub(super) fn hm_enc_ctrl(&mut self, id: SessionId, kind: u8, d: &[u8]) {
        if !self.hm_enc_ready(id) {
            return;
        }
        match kind {
            CTRL_ENC_REQ => self.hm_enc_on_req(id, d),
            CTRL_ENC_ACK => self.hm_enc_on_ack(id, d),
            CTRL_ENC_NO => self.hm_enc_on_no(id, d),
            CTRL_ENC_OFF => self.hm_enc_on_off(id, d),
            _ => {}
        }
    }

    fn hm_enc_on_req(&mut self, id: SessionId, d: &[u8]) {
        let Some(key) = Sel::parse(d) else {
            return self.hm_enc_port_debug(id, format!("ENC_REQ ungültig ({} B)", d.len()));
        };
        let role = self
            .hm_sec_mut(id)
            .and_then(|s| s.parts())
            .map(|(_, s)| s.role());
        let Some(enc) = self.hm_enc(id) else {
            return;
        };
        if enc.own_req.is_some() {
            // Gekreuzte Anfragen: die von A gilt (9.6 Punkt 4).
            if role == Some(Role::Initiator) {
                return self
                    .hm_enc_port_debug(id, "gekreuzte Anfrage verworfen (eigene gilt)".into());
            }
            enc.own_req = None;
            self.hm_enc_port_debug(id, "eigene Anfrage zurückgezogen (gekreuzt)".into());
        }
        let Some(enc) = self.hm_enc(id) else {
            return;
        };
        if enc.peer_req.is_some() || enc.on() {
            return self.hm_enc_port_debug(
                id,
                "Anfrage verworfen (Anfrage offen bzw. Inhaltsschutz läuft)".into(),
            );
        }
        match self.hm_enc_check(id, key) {
            Err(r) => {
                self.hm_enc_port_debug(id, format!("Anfrage automatisch abgelehnt (Grund {r})"));
                self.hm_enc_send_logged(id, CTRL_ENC_NO, vec![r]);
                self.hm_emit(id, None, Default::default());
            }
            Ok(sel) if self.settings.advanced.emergency.auto_accept_encryption => {
                // Scheitert das ENC_ACK, bleibt die Anfrage als Rückfrage offen.
                let until = self.now_ms() + ENC_ANSWER_MS;
                self.hm_enc_accept(id, sel, until);
            }
            Ok(sel) => {
                let until = self.now_ms() + ENC_ANSWER_MS;
                if let Some(enc) = self.hm_enc(id) {
                    enc.peer_req = Some((sel, until));
                }
                self.hm_enc_port_debug(id, "Anfrage – Rückfrage an den Nutzer".into());
                self.hm_emit(id, None, Default::default());
            }
        }
    }

    fn hm_enc_on_ack(&mut self, id: SessionId, d: &[u8]) {
        let key = Sel::parse(d);
        let until = self.now_ms() + self.hm_enc_wait_ms(id);
        let Some(enc) = self.hm_enc(id) else {
            return;
        };
        let matched = enc
            .own_req
            .as_ref()
            .filter(|(sel, _)| Some(sel.key) == key)
            .map(|(sel, _)| sel.clone());
        let Some(sel) = matched else {
            return self
                .hm_enc_port_debug(id, "ENC_ACK ohne passende offene Anfrage verworfen".into());
        };
        enc.own_req = None;
        enc.tx = Some(sel.clone());
        enc.switch_rx(Some(sel.clone()), until);
        let by = self.hm_own_call(id);
        self.hm_enc_port_debug(id, format!("ein ({by}, von der Gegenstelle angenommen)"));
        self.hm_note(
            id,
            HamtermNote::EncOn {
                by,
                encryption: sel.info(),
            },
        );
        self.hm_emit(id, None, Default::default());
    }

    fn hm_enc_on_no(&mut self, id: SessionId, d: &[u8]) {
        let reason = match d {
            [r @ 1..=5] => *r,
            _ => return self.hm_enc_port_debug(id, format!("ENC_NO ungültig ({} B)", d.len())),
        };
        if self.hm_enc(id).and_then(|e| e.own_req.take()).is_none() {
            return self.hm_enc_port_debug(id, "ENC_NO ohne offene Anfrage verworfen".into());
        }
        self.hm_enc_port_debug(id, format!("abgelehnt (Grund {reason})"));
        self.hm_note(id, HamtermNote::EncRefused { reason });
        self.hm_emit(id, None, Default::default());
    }

    fn hm_enc_on_off(&mut self, id: SessionId, d: &[u8]) {
        if !d.is_empty() {
            return self.hm_enc_port_debug(id, format!("ENC_OFF ungültig ({} B)", d.len()));
        }
        let until = self.now_ms() + self.hm_enc_wait_ms(id);
        let Some(enc) = self.hm_enc(id) else {
            return;
        };
        let withdrawn = enc.peer_req.take().is_some();
        let was_on = enc.on();
        if was_on {
            enc.tx = None;
            enc.switch_rx(None, until);
        }
        if was_on {
            // Anti-Ziel: nie unbemerkt im Klartext weiterschreiben.
            self.hm_enc_lock(id);
            let by = self.hm_peer_call(id);
            self.hm_enc_port_debug(id, format!("aus ({by})"));
            self.hm_note(id, HamtermNote::EncOff { by });
        } else if withdrawn {
            self.hm_enc_port_debug(id, "Anfrage von der Gegenstelle zurückgezogen".into());
        } else {
            return self.hm_enc_port_debug(id, "ENC_OFF ohne Inhaltsschutz – ignoriert".into());
        }
        self.hm_emit(id, None, Default::default());
    }

    /// Fristen: eigene Anfrage ohne Antwort (aufgeben), Anfrage der
    /// Gegenstelle ohne Entscheidung (ENC_NO 5).
    pub(super) fn hm_enc_tick(&mut self, id: SessionId, now: u64) {
        let Some(enc) = self.hm_enc(id) else {
            return;
        };
        let own_late = enc.own_req.as_ref().is_some_and(|r| r.1 <= now);
        let peer_late = enc.peer_req.as_ref().is_some_and(|r| r.1 <= now);
        if own_late {
            self.hm_enc_abandon(id);
            self.hm_note(
                id,
                HamtermNote::EncRefused {
                    reason: ENC_NO_ANSWER,
                },
            );
        }
        if peer_late {
            if let Some(enc) = self.hm_enc(id) {
                enc.peer_req = None;
            }
            self.hm_enc_send_logged(id, CTRL_ENC_NO, vec![ENC_NO_ANSWER]);
            self.hm_enc_port_debug(id, "keine Entscheidung – ENC_NO 5".into());
            self.hm_note(
                id,
                HamtermNote::EncRefused {
                    reason: ENC_NO_ANSWER,
                },
            );
        }
        if own_late || peer_late {
            self.hm_emit(id, None, Default::default());
        }
    }

    /// Notfallfunktionen wurden ausgeschaltet: alle Sitzungen beenden die
    /// Verschlüsselung (ENC_OFF), offene Anfragen werden abgelehnt bzw.
    /// aufgegeben. Der Nutzer hat selbst ausgeschaltet: keine Sperre.
    pub(super) fn hm_enc_emergency_off(&mut self) {
        let ids: Vec<SessionId> = self.sessions.keys().copied().collect();
        for id in ids {
            self.hm_enc_end(id, ENC_NO_EMERGENCY, false);
        }
    }

    /// Schlüssel der Gegenstelle wurde strittig (Nutzerentscheidung): keine
    /// Verschlüsselung mehr; die Eingabe wird gesperrt.
    pub(super) fn hm_enc_disputed(&mut self, id: SessionId) {
        self.hm_enc_end(id, ENC_NO_DISPUTED, true);
    }

    /// Alles beenden: Anfrage der Gegenstelle ablehnen (`reason`), eigene
    /// aufgeben, laufende Verschlüsselung mit ENC_OFF beenden.
    fn hm_enc_end(&mut self, id: SessionId, reason: u8, lock: bool) {
        let Some(enc) = self.hm_enc(id) else {
            return;
        };
        let peer_req = enc.peer_req.take().is_some();
        let own_req = enc.own_req.is_some();
        let on = enc.on();
        if peer_req {
            self.hm_enc_send_logged(id, CTRL_ENC_NO, vec![reason]);
        }
        if own_req {
            self.hm_enc_abandon(id);
        }
        if on {
            self.hm_enc_stop(id, lock);
        } else if peer_req || own_req {
            self.hm_emit(id, None, Default::default());
        }
    }

    // --- Empfang ---

    /// SEC-Block öffnen (9.7) mit den angenommenen Schlüsseln (9.6 Punkt 7).
    /// Liefert den inneren Block mit dem tatsächlich verwendeten Schlüssel.
    pub(super) fn hm_enc_open(&mut self, id: SessionId, b: Block) -> Option<Rx> {
        let now = self.now_ms();
        let h = (b.channel << 4) | b.kind;
        let res = {
            let (enc, s) = self.hm_sec_mut(id)?.parts()?;
            let mut hit = None;
            for (sel, slot) in enc.candidates(now) {
                if let Some(o) = s.try_open_in(h, &b.payload, sel.key) {
                    hit = Some((sel, slot, o));
                    break;
                }
            }
            match &hit {
                Some((_, slot, _)) => enc.opened(*slot),
                // Genau ein Fehlschlag, auch nach mehreren Versuchen.
                None => s.note_miss(),
            }
            hit
        };
        let Some((sel, slot, o)) = res else {
            self.hm_tag_failures(id, 1);
            self.hm_enc_port_debug(
                id,
                format!("SEC-Block ({} B) nicht lesbar", b.payload.len()),
            );
            self.hm_note(id, HamtermNote::SecUnreadable);
            return None;
        };
        if o.uncounted > 0 {
            self.hm_tag_failures(id, o.uncounted);
        }
        if o.gap > 0 {
            self.hm_gap(id, o.gap);
        }
        if slot == Slot::Race {
            self.hm_enc_port_debug(
                id,
                "SEC-Block nach eigenem Aufgeben der Anfrage verworfen".into(),
            );
            self.hm_note(id, HamtermNote::SecDiscarded);
            return None;
        }
        Some(Rx {
            block: Block {
                channel: b.kind,
                kind: o.inner_kind,
                payload: o.inner.to_vec(),
            },
            verified: true,
            encryption: Some(sel.info()),
            unencrypted: false,
        })
    }

    /// Klartext-Block (CHAT/FILE) der Gegenstelle nach dem Handshake.
    /// `true` = Warnung „unverschlüsselt empfangen“. Nur bestätigte Blöcke
    /// verschieben Wettlauf und Kreuzungsfenster.
    pub(super) fn hm_enc_plain(&mut self, id: SessionId, channel: u8, verified: bool) -> bool {
        let Some(enc) = self.hm_enc(id) else {
            return false;
        };
        let warn = if verified {
            enc.plain_seen()
        } else {
            enc.rx.is_some()
        };
        if warn && channel == CH_FILE && !std::mem::replace(&mut enc.file_warned, true) {
            self.hm_note(id, HamtermNote::UnencryptedFile);
        }
        warn
    }

    /// Modus endet: lief die Verschlüsselung, bleibt die Eingabe gesperrt
    /// (9.6 Punkt 5); Systemzeile „Verschlüsselung beendet“.
    pub(super) fn hm_enc_mode_ended(&mut self, id: SessionId, was_on: bool) {
        if !was_on {
            return;
        }
        if let Some(s) = self.sessions.get_mut(&id) {
            s.hm_plain_lock = true;
        }
        self.hm_enc_port_debug(id, "Modus beendet – Inhaltsschutz aus".into());
        self.hm_note(id, HamtermNote::EncEnded);
    }

    /// Testhilfe: Sendezustand erzwingen (Gegenstelle, die sich nicht an
    /// die Absprache hält).
    #[cfg(test)]
    pub(super) fn hm_enc_force_tx(&mut self, id: SessionId, key: Option<EncKey>) {
        if let Some(enc) = self.hm_enc(id) {
            enc.tx = key.map(|key| Sel { key, name: None });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn group(n: u8) -> Sel {
        Sel {
            key: EncKey::Group([n; 4]),
            name: Some(format!("G{n}")),
        }
    }

    #[test]
    fn selection_wire_is_strict() {
        assert_eq!(Sel::station().wire(), vec![1]);
        assert_eq!(group(7).wire(), vec![2, 7, 7, 7, 7]);
        assert_eq!(Sel::parse(&[1]), Some(EncKey::Station));
        assert_eq!(
            Sel::parse(&[2, 1, 2, 3, 4]),
            Some(EncKey::Group([1, 2, 3, 4]))
        );
        for bad in [
            &[][..],
            &[0],
            &[3],
            &[1, 0],
            &[2, 1, 2, 3],
            &[2, 1, 2, 3, 4, 5],
        ] {
            assert_eq!(Sel::parse(bad), None, "{bad:?}");
        }
    }

    /// 9.6 Punkt 7: vor dem Umschaltpunkt nur der alte Zustand, danach der
    /// neue und der alte nur im Kreuzungsfenster (bis zum ersten Block im
    /// neuen Zustand, längstens bis zur Frist).
    #[test]
    fn crossing_window_bounded_by_first_new_block_and_deadline() {
        let mut e = Enc::default();
        assert!(e.candidates(0).is_empty(), "Klartext: kein Öffnungsversuch");
        e.switch_rx(Some(Sel::station()), 1000);
        let c = e.candidates(10);
        assert_eq!(c.len(), 1);
        assert_eq!(c[0].1, Slot::Current);
        // Ausschalten: Station nur noch im Fenster.
        e.switch_rx(None, 2000);
        assert_eq!(e.candidates(1999)[0], (Sel::station(), Slot::Prev));
        assert!(e.candidates(2000).is_empty(), "Frist abgelaufen");
        // Erster Klartextblock im neuen Zustand schließt das Fenster.
        assert!(!e.plain_seen());
        assert!(e.candidates(10).is_empty());
    }

    #[test]
    fn plaintext_while_encrypted_is_warned_even_when_crossing() {
        let mut e = Enc::default();
        e.switch_rx(Some(group(1)), 1000);
        assert!(e.plain_seen(), "gekreuzter Klartext: Warnung");
        assert!(e.plain_seen(), "Klartext später: Warnung");
        // Gruppe aktiv: der Stationsschlüssel ist nie angenommen.
        assert!(e
            .candidates(10)
            .iter()
            .all(|(s, _)| s.key != EncKey::Station));
        e.opened(Slot::Current);
        assert_eq!(e.candidates(10).len(), 1);
    }

    #[test]
    fn race_key_until_first_plaintext() {
        let mut e = Enc {
            race: Some(Sel::station()),
            ..Default::default()
        };
        assert_eq!(e.candidates(0), vec![(Sel::station(), Slot::Race)]);
        assert!(!e.plain_seen());
        assert!(e.candidates(0).is_empty());
    }
}
