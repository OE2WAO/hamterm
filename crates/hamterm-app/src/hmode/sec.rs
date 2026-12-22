//! Sicherheit im hamterm-Modus ab Version 3 (rein, ohne I/O):
//! Stationsschlüssel, Fingerabdruck, Prüfcode, HELLO-Handshake mit
//! Schlüsselableitung, Prüfzeichen und Verschlüsselung (Kanal 3 SEC).
//!
//! Bytegenau nach `docs/protokolle/hamterm.md` Abschnitt 9. Nur etablierte
//! Bausteine: Ed25519 (`verify_strict`), X25519, SHA-256, HKDF-SHA256,
//! HMAC-SHA256, ChaCha20-Poly1305. Zufall nur aus `OsRng`.

use chacha20poly1305::aead::{Aead, KeyInit, Payload};
use chacha20poly1305::{ChaCha20Poly1305, Key, Nonce};
use ed25519_dalek::{Signature, Signer, SigningKey, VerifyingKey};
use hkdf::Hkdf;
use hmac::{Hmac, Mac};
use rand::rngs::OsRng;
use sha2::{Digest, Sha256};
use x25519_dalek::{PublicKey as XPublic, StaticSecret};
use zeroize::Zeroizing;

/// Kanal 3: verschlüsselte Blöcke.
pub const CH_SEC: u8 = 3;
/// CTRL-Arten ab Version 3 (Abschnitt 9.2).
pub const CTRL_BYE: u8 = 0;
pub const CTRL_HELLO: u8 = 1;
pub const CTRL_ENC_REQ: u8 = 2;
pub const CTRL_ENC_ACK: u8 = 3;
pub const CTRL_ENC_NO: u8 = 4;
pub const CTRL_ENC_OFF: u8 = 5;
pub const CTRL_CONFIRM: u8 = 6;
/// H des CONFIRM-Blocks (Kanal 0, Art 6).
pub const H_CONFIRM: u8 = CTRL_CONFIRM;

/// Länge des Prüfzeichens (HMAC-SHA256, gekürzt).
pub const TAG_LEN: usize = 8;
/// Länge des AEAD-Kennzeichens (ChaCha20-Poly1305).
pub const AEAD_TAG: usize = 16;
/// Prüffenster beim Empfang: Zähler `r … r+7`.
pub const TAG_WINDOW: u64 = 8;
/// Größte Nutzdaten D eines Blocks mit Prüfzeichen (`L = |D| + 8 ≤ 250`).
pub const MAX_TAGGED_D: usize = 250 - TAG_LEN;
/// Größte innere Nutzdaten eines SEC-Blocks (`L = 1 + n + 16 ≤ 250`).
pub const MAX_SEC_INNER: usize = 250 - 1 - AEAD_TAG;
/// Länge eines Ed25519-Fingerabdrucks.
pub const FP_LEN: usize = 8;

/// Grund für jedes Scheitern des Handshakes (Anzeige in der Oberfläche).
pub const AUTH_FAILED: &str = "Authentisierung fehlgeschlagen";
/// Fehler beim Senden vor abgeschlossenem Handshake.
pub const NOT_READY: &str = "Handshake nicht abgeschlossen";
/// Meldung, wenn ein SEC-Block sich nicht öffnen lässt.
pub const SEC_UNREADABLE: &str = "geschützter Block nicht lesbar";

const HELLO_CTX: &[u8] = b"hamterm-hello-v1";
const KEYCHANGE_CTX: &[u8] = b"hamterm-keychange-v1";
const CHECK_CODE_CTX: &[u8] = b"hamterm-pruefcode-v1";
/// Durchläufe je Prüfcode-Teil: h_0 plus 65535 weitere = 2^16.
const CHECK_CODE_ROUNDS: u32 = 65_535;
const HELLO_FLAG_KEYCHANGE: u8 = 0x01;
/// HELLO ohne Rufzeichen und KEYCHANGE: Flags, c1, c2, eph, id, sig.
const HELLO_FIXED: usize = 1 + 1 + 1 + 32 + 32 + 64;
const KEYCHANGE_LEN: usize = FP_LEN + 64;

type HmacSha256 = Hmac<Sha256>;

// ---------------------------------------------------------------------------
// Rufzeichen (9.1)

/// Rufzeichen für HELLO und Signaturen: ohne SSID, Großbuchstaben,
/// nur `A–Z 0–9`, 1..6 Zeichen. `oe2wao-8` → `OE2WAO`.
pub fn normalize_call(call: &str) -> Result<String, String> {
    let base = call.trim().split('-').next().unwrap_or("");
    let up = base.to_ascii_uppercase();
    if valid_call(up.as_bytes()) {
        Ok(up)
    } else {
        Err(format!("Rufzeichen „{call}“ ungültig für Version 3"))
    }
}

fn valid_call(b: &[u8]) -> bool {
    (1..=6).contains(&b.len())
        && b.iter()
            .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit())
}

// ---------------------------------------------------------------------------
// Stationsschlüssel, Fingerabdruck, Prüfcode (9.1)

/// Ed25519-Stationsschlüssel. Der geheime Teil wird beim Freigeben gelöscht
/// (`ed25519-dalek` mit `zeroize`).
pub struct StationKey(SigningKey);

impl StationKey {
    /// Neuer Schlüssel aus dem Zufall des Betriebssystems.
    pub fn generate() -> Self {
        Self(SigningKey::generate(&mut OsRng))
    }

    /// Aus dem geheimen Schlüssel (32 Byte Seed nach RFC 8032).
    pub fn from_bytes(secret: &[u8; 32]) -> Self {
        Self(SigningKey::from_bytes(secret))
    }

    /// Geheimer Schlüssel (Seed), für Tresor und Export.
    pub fn to_bytes(&self) -> Zeroizing<[u8; 32]> {
        Zeroizing::new(self.0.to_bytes())
    }

    /// Öffentlicher Schlüssel `id`.
    pub fn public(&self) -> [u8; 32] {
        self.0.verifying_key().to_bytes()
    }

    /// Geheimer X25519-Schlüssel zum Öffnen von Mail an diese Station (9.11):
    /// `SigningKey::to_scalar_bytes()` → `StaticSecret`.
    pub fn x25519_secret(&self) -> StaticSecret {
        let scalar = Zeroizing::new(self.0.to_scalar_bytes());
        StaticSecret::from(*scalar)
    }

    pub(crate) fn sign(&self, msg: &[u8]) -> [u8; 64] {
        self.0.sign(msg).to_bytes()
    }
}

impl std::fmt::Debug for StationKey {
    // Nie geheimes Material ausgeben, nur den Fingerabdruck.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "StationKey({})", fingerprint_text(&self.public()))
    }
}

/// Öffentlicher Ed25519-Schlüssel → öffentlicher X25519-Schlüssel (9.11):
/// `VerifyingKey::to_montgomery()`. Ungültige oder schwache Schlüssel → Fehler.
pub fn ed_to_x25519_public(pk: &[u8; 32]) -> Result<[u8; 32], String> {
    let vk = VerifyingKey::from_bytes(pk).map_err(|_| "Schlüssel ungültig".to_string())?;
    if vk.is_weak() {
        return Err("Schlüssel ungültig".into());
    }
    Ok(vk.to_montgomery().to_bytes())
}

/// Ed25519-Prüfung mit `verify_strict`; jeder Fehler → `false`.
fn verify(id: &[u8; 32], msg: &[u8], sig: &[u8; 64]) -> bool {
    match VerifyingKey::from_bytes(id) {
        Ok(vk) => vk.verify_strict(msg, &Signature::from_bytes(sig)).is_ok(),
        Err(_) => false,
    }
}

/// Fingerabdruck: `SHA-256(id)[0..8]`.
pub fn fingerprint(pk: &[u8; 32]) -> [u8; FP_LEN] {
    let d = Sha256::digest(pk);
    let mut out = [0u8; FP_LEN];
    out.copy_from_slice(&d[..FP_LEN]);
    out
}

/// Fingerabdruck als Text: hex klein in Vierergruppen, `a1b2 c3d4 e5f6 0718`.
pub fn fingerprint_text(pk: &[u8; 32]) -> String {
    let hex: String = fingerprint(pk).iter().map(|b| format!("{b:02x}")).collect();
    group4(&hex)
}

fn group4(s: &str) -> String {
    s.as_bytes()
        .chunks(4)
        .map(|c| std::str::from_utf8(c).unwrap_or(""))
        .collect::<Vec<_>>()
        .join(" ")
}

/// Ein Teil des Prüfcodes: 16 Dezimalziffern (2^16 SHA-256-Durchläufe).
pub fn check_code_part(pk: &[u8; 32]) -> String {
    let mut h: [u8; 32] = Sha256::new()
        .chain_update(CHECK_CODE_CTX)
        .chain_update(pk)
        .finalize()
        .into();
    for _ in 0..CHECK_CODE_ROUNDS {
        h = Sha256::new()
            .chain_update(h)
            .chain_update(pk)
            .finalize()
            .into();
    }
    let mut n = [0u8; 8];
    n.copy_from_slice(&h[..8]);
    format!("{:016}", u64::from_be_bytes(n) % 10_000_000_000_000_000)
}

/// Prüfcode eines Paars, auf beiden Seiten gleich:
/// `Teil(min) ‖ Teil(max)`, Anzeige 8 Gruppen à 4 Ziffern.
pub fn check_code(a: &[u8; 32], b: &[u8; 32]) -> String {
    let (lo, hi) = if a <= b { (a, b) } else { (b, a) };
    group4(&(check_code_part(lo) + &check_code_part(hi)))
}

// ---------------------------------------------------------------------------
// HELLO und KEYCHANGE (9.3, 9.9)

/// Schlüsselwechsel-Nachweis im HELLO: Fingerabdruck des bisherigen
/// Schlüssels und dessen Signatur über den neuen.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KeyChange {
    pub old_fp: [u8; FP_LEN],
    pub sig_old: [u8; 64],
}

/// Nutzdaten eines HELLO (CTRL/1, ohne Prüfzeichen).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Hello {
    /// Gemeldetes eigenes Rufzeichen (signiert).
    pub own_call: String,
    /// Gesehenes Rufzeichen der Gegenstelle.
    pub seen_call: String,
    /// Flüchtiger öffentlicher X25519-Schlüssel.
    pub eph: [u8; 32],
    /// Öffentlicher Ed25519-Stationsschlüssel.
    pub id: [u8; 32],
    pub keychange: Option<KeyChange>,
    pub sig: [u8; 64],
}

impl Hello {
    /// Bytegenau nach 9.3. Ungültige Rufzeichen (Format 9.1) → Fehler, nie
    /// fehlerhafte Bytes.
    pub fn encode(&self) -> Result<Vec<u8>, String> {
        let mut out = self.unsigned()?;
        out.extend_from_slice(&self.sig);
        Ok(out)
    }

    /// `HELLO⁻`: alles außer den letzten 64 Byte (`sig`).
    fn unsigned(&self) -> Result<Vec<u8>, String> {
        if !valid_call(self.own_call.as_bytes()) || !valid_call(self.seen_call.as_bytes()) {
            return Err("HELLO ungültig: Rufzeichen".into());
        }
        Ok(hello_unsigned(
            &self.own_call,
            &self.seen_call,
            &self.eph,
            &self.id,
            self.keychange.as_ref(),
        ))
    }

    /// Streng: Länge genau `131 + c1 + c2` (+72 mit KEYCHANGE), Flags-Bits
    /// 1..7 null, Rufzeichen 1..6 Zeichen `A–Z 0–9`. Prüft keine Signatur.
    pub fn decode(b: &[u8]) -> Result<Hello, String> {
        let bad = |what: &str| format!("HELLO ungültig: {what}");
        let mut r = Reader { b, pos: 0 };
        let flags = r.byte().ok_or_else(|| bad("zu kurz"))?;
        if flags & !HELLO_FLAG_KEYCHANGE != 0 {
            return Err(bad("unbekannte Flags"));
        }
        let own_call = r.call().ok_or_else(|| bad("Rufzeichen"))?;
        let seen_call = r.call().ok_or_else(|| bad("Rufzeichen"))?;
        let mut expect = HELLO_FIXED + own_call.len() + seen_call.len();
        if flags & HELLO_FLAG_KEYCHANGE != 0 {
            expect += KEYCHANGE_LEN;
        }
        if b.len() != expect {
            return Err(bad("falsche Länge"));
        }
        let eph = r.array::<32>().ok_or_else(|| bad("zu kurz"))?;
        let id = r.array::<32>().ok_or_else(|| bad("zu kurz"))?;
        let keychange = if flags & HELLO_FLAG_KEYCHANGE != 0 {
            Some(KeyChange {
                old_fp: r.array::<FP_LEN>().ok_or_else(|| bad("zu kurz"))?,
                sig_old: r.array::<64>().ok_or_else(|| bad("zu kurz"))?,
            })
        } else {
            None
        };
        let sig = r.array::<64>().ok_or_else(|| bad("zu kurz"))?;
        Ok(Hello {
            own_call,
            seen_call,
            eph,
            id,
            keychange,
            sig,
        })
    }
}

struct Reader<'a> {
    b: &'a [u8],
    pos: usize,
}

impl Reader<'_> {
    fn take(&mut self, n: usize) -> Option<&[u8]> {
        let end = self.pos.checked_add(n)?;
        let s = self.b.get(self.pos..end)?;
        self.pos = end;
        Some(s)
    }
    fn byte(&mut self) -> Option<u8> {
        self.take(1).map(|s| s[0])
    }
    fn array<const N: usize>(&mut self) -> Option<[u8; N]> {
        self.take(N).and_then(|s| s.try_into().ok())
    }
    fn call(&mut self) -> Option<String> {
        let n = self.byte()? as usize;
        let s = self.take(n)?;
        if !valid_call(s) {
            return None;
        }
        String::from_utf8(s.to_vec()).ok()
    }
}

fn hello_unsigned(
    own: &str,
    seen: &str,
    eph: &[u8; 32],
    id: &[u8; 32],
    kc: Option<&KeyChange>,
) -> Vec<u8> {
    debug_assert!(valid_call(own.as_bytes()) && valid_call(seen.as_bytes()));
    let mut out = Vec::with_capacity(HELLO_FIXED + 12 + KEYCHANGE_LEN);
    out.push(if kc.is_some() {
        HELLO_FLAG_KEYCHANGE
    } else {
        0
    });
    out.push(own.len() as u8);
    out.extend_from_slice(own.as_bytes());
    out.push(seen.len() as u8);
    out.extend_from_slice(seen.as_bytes());
    out.extend_from_slice(eph);
    out.extend_from_slice(id);
    if let Some(kc) = kc {
        out.extend_from_slice(&kc.old_fp);
        out.extend_from_slice(&kc.sig_old);
    }
    out
}

/// Signierte Daten von `sig_B`.
fn hello_b_msg(v_off: u8, v_agr: u8, hello_b_unsigned: &[u8]) -> Vec<u8> {
    let mut m = Vec::with_capacity(HELLO_CTX.len() + 3 + hello_b_unsigned.len());
    m.extend_from_slice(HELLO_CTX);
    m.extend_from_slice(&[b'B', v_off, v_agr]);
    m.extend_from_slice(hello_b_unsigned);
    m
}

/// Signierte Daten von `sig_A` (mit vollständigem HELLO_B).
fn hello_a_msg(v_off: u8, v_agr: u8, hello_a_unsigned: &[u8], hello_b: &[u8]) -> Vec<u8> {
    let mut m = Vec::with_capacity(HELLO_CTX.len() + 3 + hello_a_unsigned.len() + hello_b.len());
    m.extend_from_slice(HELLO_CTX);
    m.extend_from_slice(&[b'A', v_off, v_agr]);
    m.extend_from_slice(hello_a_unsigned);
    m.extend_from_slice(hello_b);
    m
}

fn keychange_msg(call: &str, new_pk: &[u8; 32]) -> Vec<u8> {
    let mut m = Vec::with_capacity(KEYCHANGE_CTX.len() + call.len() + 1 + 32);
    m.extend_from_slice(KEYCHANGE_CTX);
    m.extend_from_slice(call.as_bytes());
    m.push(0);
    m.extend_from_slice(new_pk);
    m
}

/// KEYCHANGE bilden: `sig_old` mit dem alten Schlüssel über
/// `"hamterm-keychange-v1" ‖ call ‖ 00 ‖ id_neu`; `call` = gemeldetes eigenes
/// Rufzeichen.
pub fn sign_keychange(
    old: &StationKey,
    call: &str,
    new_pk: &[u8; 32],
) -> Result<KeyChange, String> {
    let call = normalize_call(call)?;
    Ok(KeyChange {
        old_fp: fingerprint(&old.public()),
        sig_old: old.sign(&keychange_msg(&call, new_pk)),
    })
}

/// KEYCHANGE prüfen gegen einen gespeicherten alten Schlüssel `old_pk`:
/// Fingerabdruck passt, alter ≠ neuer Schlüssel, `sig_old` gültig. Welcher
/// gespeicherte Schlüssel in Frage kommt und ob sein Status es erlaubt,
/// entscheidet der Vertrauensspeicher (9.9).
pub fn verify_keychange(kc: &KeyChange, old_pk: &[u8; 32], call: &str, new_pk: &[u8; 32]) -> bool {
    let Ok(call) = normalize_call(call) else {
        return false;
    };
    fingerprint(old_pk) == kc.old_fp
        && old_pk != new_pk
        && verify(old_pk, &keychange_msg(&call, new_pk), &kc.sig_old)
}

// ---------------------------------------------------------------------------
// Handshake (9.3) und Schlüsselableitung (9.4)

/// Rolle im Handshake.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    /// A: anbietende Seite.
    Initiator,
    /// B: annehmende Seite.
    Responder,
}

/// Zustand der annehmenden Seite B zwischen HELLO_B und HELLO_A. Hält den
/// geheimen flüchtigen Schlüssel (wird beim Freigeben gelöscht).
pub struct Handshake {
    eph: StaticSecret,
    hello_b: Vec<u8>,
    v_off: u8,
    v_agr: u8,
}

impl std::fmt::Debug for Handshake {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Handshake")
            .field("v_off", &self.v_off)
            .field("v_agr", &self.v_agr)
            .finish_non_exhaustive()
    }
}

impl Handshake {
    /// B: HELLO_B bilden. `me` = eigenes Rufzeichen, `seen_peer` = gesehenes
    /// Rufzeichen von A, `v_off`/`v_agr` aus Angebots- und Annahmezeile.
    pub fn responder(
        key: &StationKey,
        me: &str,
        seen_peer: &str,
        v_off: u8,
        v_agr: u8,
        keychange: Option<KeyChange>,
    ) -> Result<(Handshake, Hello), String> {
        Self::responder_with(
            key,
            me,
            seen_peer,
            v_off,
            v_agr,
            keychange,
            StaticSecret::random_from_rng(OsRng),
        )
    }

    fn responder_with(
        key: &StationKey,
        me: &str,
        seen_peer: &str,
        v_off: u8,
        v_agr: u8,
        keychange: Option<KeyChange>,
        eph: StaticSecret,
    ) -> Result<(Handshake, Hello), String> {
        let own_call = normalize_call(me)?;
        let seen_call = normalize_call(seen_peer)?;
        let eph_pub = XPublic::from(&eph).to_bytes();
        let id = key.public();
        let unsigned = hello_unsigned(&own_call, &seen_call, &eph_pub, &id, keychange.as_ref());
        let sig = key.sign(&hello_b_msg(v_off, v_agr, &unsigned));
        let hello = Hello {
            own_call,
            seen_call,
            eph: eph_pub,
            id,
            keychange,
            sig,
        };
        let hs = Handshake {
            eph,
            hello_b: hello.encode()?,
            v_off,
            v_agr,
        };
        Ok((hs, hello))
    }

    /// A: HELLO_B prüfen (`sig_B` mit eigenem `v_off` und empfangenem
    /// `v_agr`), HELLO_A bilden und die Sitzung ableiten. Jeder Fehler →
    /// [`AUTH_FAILED`].
    pub fn initiator_finish(
        key: &StationKey,
        me: &str,
        seen_peer: &str,
        v_off: u8,
        v_agr: u8,
        hello_b: &Hello,
        keychange: Option<KeyChange>,
    ) -> Result<(Hello, Session), String> {
        Self::initiator_finish_with(
            key,
            me,
            seen_peer,
            v_off,
            v_agr,
            hello_b,
            keychange,
            StaticSecret::random_from_rng(OsRng),
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn initiator_finish_with(
        key: &StationKey,
        me: &str,
        seen_peer: &str,
        v_off: u8,
        v_agr: u8,
        hello_b: &Hello,
        keychange: Option<KeyChange>,
        eph: StaticSecret,
    ) -> Result<(Hello, Session), String> {
        let own_call = normalize_call(me)?;
        let seen_call = normalize_call(seen_peer)?;
        let hb_unsigned = hello_b.unsigned().map_err(|_| AUTH_FAILED.to_string())?;
        if !verify(
            &hello_b.id,
            &hello_b_msg(v_off, v_agr, &hb_unsigned),
            &hello_b.sig,
        ) {
            return Err(AUTH_FAILED.into());
        }
        let hb = hello_b.encode().map_err(|_| AUTH_FAILED.to_string())?;
        let eph_pub = XPublic::from(&eph).to_bytes();
        let id = key.public();
        let unsigned = hello_unsigned(&own_call, &seen_call, &eph_pub, &id, keychange.as_ref());
        let sig = key.sign(&hello_a_msg(v_off, v_agr, &unsigned, &hb));
        let hello_a = Hello {
            own_call,
            seen_call,
            eph: eph_pub,
            id,
            keychange,
            sig,
        };
        let session = derive(Role::Initiator, &eph, hello_b, &hb, &hello_a.encode()?)?;
        // `eph` wird hier freigegeben und gelöscht (Vorwärtssicherheit).
        Ok((hello_a, session))
    }

    /// B: HELLO_A prüfen (`sig_A` inkl. des eigenen HELLO_B) und die Sitzung
    /// ableiten. Danach sofort [`Session::confirm`] senden.
    pub fn responder_finish(self, hello_a: &Hello) -> Result<Session, String> {
        let ha_unsigned = hello_a.unsigned().map_err(|_| AUTH_FAILED.to_string())?;
        if !verify(
            &hello_a.id,
            &hello_a_msg(self.v_off, self.v_agr, &ha_unsigned, &self.hello_b),
            &hello_a.sig,
        ) {
            return Err(AUTH_FAILED.into());
        }
        let ha = hello_a.encode().map_err(|_| AUTH_FAILED.to_string())?;
        derive(Role::Responder, &self.eph, hello_a, &self.hello_b, &ha)
    }
}

fn hkdf32(salt: &[u8], ikm: &[u8], info: &[u8]) -> Zeroizing<[u8; 32]> {
    let mut out = Zeroizing::new([0u8; 32]);
    Hkdf::<Sha256>::new(Some(salt), ikm)
        .expand(info, out.as_mut())
        .expect("32 Byte sind für HKDF-SHA256 zulässig");
    out
}

fn v3_info(x: &str) -> Vec<u8> {
    let mut v = b"hamterm-v3 ".to_vec();
    v.extend_from_slice(x.as_bytes());
    v
}

/// Ableitung nach 9.4. `peer` = HELLO der Gegenstelle.
fn derive(
    role: Role,
    eph: &StaticSecret,
    peer: &Hello,
    hello_b: &[u8],
    hello_a: &[u8],
) -> Result<Session, String> {
    let dh = eph.diffie_hellman(&XPublic::from(peer.eph));
    if !dh.was_contributory() {
        return Err(AUTH_FAILED.into());
    }
    let th: [u8; 32] = Sha256::new()
        .chain_update(hello_b)
        .chain_update(hello_a)
        .finalize()
        .into();
    let k = |x: &str| hkdf32(&th, dh.as_bytes(), &v3_info(x));
    let (mac_ab, mac_ba) = (k("mac A>B"), k("mac B>A"));
    let (enc_ab, enc_ba) = (k("enc A>B"), k("enc B>A"));
    let k_group = k("group");
    // `dh` (SharedSecret) wird am Ende dieser Funktion gelöscht.
    let (mac_out, mac_in, enc_out, enc_in) = match role {
        Role::Initiator => (mac_ab, mac_ba, enc_ab, enc_ba),
        Role::Responder => (mac_ba, mac_ab, enc_ba, enc_ab),
    };
    Ok(Session {
        peer_id: peer.id,
        peer_call: peer.own_call.clone(),
        peer_sees_me: peer.seen_call.clone(),
        peer_keychange: peer.keychange.clone(),
        role,
        th,
        mac_out,
        mac_in,
        enc_out,
        enc_in,
        k_group,
        groups: Vec::new(),
        tx: 0,
        rx: 0,
        misses: 0,
        confirmed: false,
    })
}

// ---------------------------------------------------------------------------
// Sitzung: Prüfzeichen (9.5), SEC (9.7), Gruppen (9.8)

/// Schlüssel für einen SEC-Block.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EncKey {
    /// `k_enc` der Richtung.
    Station,
    /// Gruppen-Sitzungsschlüssel zur Kennung (vorher [`Session::group_keys`]).
    Group([u8; 4]),
}

/// Ergebnis der Prüfung eines empfangenen Prüfzeichens.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Check {
    /// Bestätigt. `gap` = `c − r` (fehlende Blöcke, normal 0);
    /// `uncounted` = davon noch nicht als „nicht bestätigt“ gezählt
    /// (Zuschlag für `tag_failures`, 9.5).
    Hit { gap: u64, uncounted: u64 },
    /// Nicht bestätigt; Zähler unverändert.
    Miss,
}

/// Geöffneter SEC-Block. Der Klartext wird beim Freigeben gelöscht.
#[derive(PartialEq, Eq)]
pub struct Opened {
    pub inner_kind: u8,
    pub inner: Zeroizing<Vec<u8>>,
    pub gap: u64,
    pub uncounted: u64,
}

impl std::fmt::Debug for Opened {
    // Nie den Klartext ausgeben, nur Art und Länge.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Opened")
            .field("inner_kind", &self.inner_kind)
            .field("len", &self.inner.len())
            .field("gap", &self.gap)
            .field("uncounted", &self.uncounted)
            .finish()
    }
}

struct GroupKeys {
    id: [u8; 4],
    out: Zeroizing<[u8; 32]>,
    inn: Zeroizing<[u8; 32]>,
}

/// Abgeleitete Sitzung eines Handshakes. Schlüssel werden beim Freigeben
/// gelöscht. Eine Sitzung gilt nur für einen Modus.
pub struct Session {
    /// Stationsschlüssel der Gegenstelle (signiert).
    pub peer_id: [u8; 32],
    /// Gemeldetes Rufzeichen der Gegenstelle (signiert).
    pub peer_call: String,
    /// Wie die Gegenstelle die eigene Station sieht (signiert).
    pub peer_sees_me: String,
    /// KEYCHANGE der Gegenstelle (noch ungeprüft, 9.9).
    pub peer_keychange: Option<KeyChange>,
    role: Role,
    th: [u8; 32],
    mac_out: Zeroizing<[u8; 32]>,
    mac_in: Zeroizing<[u8; 32]>,
    enc_out: Zeroizing<[u8; 32]>,
    enc_in: Zeroizing<[u8; 32]>,
    k_group: Zeroizing<[u8; 32]>,
    groups: Vec<GroupKeys>,
    /// Nächster Zähler der Senderichtung.
    tx: u64,
    /// Erwarteter Zähler `r` der Empfangsrichtung.
    rx: u64,
    /// Nicht bestätigte Blöcke seit dem letzten bestätigten.
    misses: u64,
    /// A: gültiges CONFIRM empfangen; B: CONFIRM gebildet.
    confirmed: bool,
}

impl std::fmt::Debug for Session {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Session")
            .field("peer_call", &self.peer_call)
            .field("peer_fp", &fingerprint_text(&self.peer_id))
            .field("role", &self.role)
            .field("tx", &self.tx)
            .field("rx", &self.rx)
            .field("confirmed", &self.confirmed)
            .finish_non_exhaustive()
    }
}

fn mac_at(key: &[u8; 32], counter: u64, h: u8, d: &[u8]) -> HmacSha256 {
    let mut m = <HmacSha256 as Mac>::new_from_slice(key).expect("HMAC nimmt jede Schlüssellänge");
    m.update(&counter.to_be_bytes());
    m.update(&[h]);
    m.update(d);
    m
}

fn nonce_for(counter: u64) -> [u8; 12] {
    let mut n = [0u8; 12];
    n[4..].copy_from_slice(&counter.to_be_bytes());
    n
}

fn sec_h_ok(h: u8) -> bool {
    h >> 4 == CH_SEC && matches!(h & 0x0F, 1 | 2)
}

impl Session {
    pub fn role(&self) -> Role {
        self.role
    }

    /// Transkript-Hash `th` (Salz für Gruppenschlüssel).
    pub fn transcript_hash(&self) -> [u8; 32] {
        self.th
    }

    /// Nächster Zähler der Senderichtung.
    pub fn tx_counter(&self) -> u64 {
        self.tx
    }

    /// Erwarteter Zähler `r` der Empfangsrichtung.
    pub fn rx_counter(&self) -> u64 {
        self.rx
    }

    /// A: CONFIRM gültig empfangen; B: CONFIRM gebildet.
    pub fn is_confirmed(&self) -> bool {
        self.confirmed
    }

    /// Empfang gesperrt: A vor dem CONFIRM nimmt nichts an (9.3 Punkt 4).
    fn rx_blocked(&self) -> bool {
        self.role == Role::Initiator && !self.confirmed
    }

    /// Senden (Prüfzeichen, SEC, Gruppen) erst nach abgeschlossenem
    /// Handshake: A nach gültigem CONFIRM, B nach gebildetem CONFIRM. Vorher
    /// geht nur ein BYE ohne Prüfzeichen hinaus (9.3).
    fn tx_ready(&self) -> Result<(), String> {
        if self.confirmed {
            Ok(())
        } else {
            Err(NOT_READY.into())
        }
    }

    /// Nächster Sendezähler. `u64::MAX` wird nie vergeben (dann Fehler);
    /// dadurch ist `c + 1` beim Empfang immer darstellbar.
    fn take_tx(&mut self) -> Result<u64, String> {
        if self.tx == u64::MAX {
            return Err("Zähler erschöpft".into());
        }
        let c = self.tx;
        self.tx += 1;
        Ok(c)
    }

    /// Zählerwerte des Empfangsfensters `r … r+7` (ohne `u64::MAX`).
    fn window(&self) -> impl Iterator<Item = u64> {
        let r = self.rx;
        (0..TAG_WINDOW)
            .filter_map(move |i| r.checked_add(i))
            .filter(|&c| c != u64::MAX)
    }

    fn hit(&mut self, c: u64) -> Option<(u64, u64)> {
        let gap = c.checked_sub(self.rx)?;
        let next = c.checked_add(1)?;
        let uncounted = gap.saturating_sub(self.misses);
        self.rx = next;
        self.misses = 0;
        Some((gap, uncounted))
    }

    fn tag_at(&mut self, h: u8, d: &[u8]) -> Result<[u8; TAG_LEN], String> {
        let c = self.take_tx()?;
        let full = mac_at(&self.mac_out, c, h, d).finalize().into_bytes();
        let mut t = [0u8; TAG_LEN];
        t.copy_from_slice(&full[..TAG_LEN]);
        Ok(t)
    }

    /// Prüfzeichen für einen eigenen Block (`H`, `D`); verbraucht einen
    /// Zählerwert. Nutzdaten = `D ‖ T`. Vor Abschluss des Handshakes oder bei
    /// erschöpftem Zähler → Fehler.
    pub fn tag_out(&mut self, h: u8, d: &[u8]) -> Result<[u8; TAG_LEN], String> {
        self.tx_ready()?;
        self.tag_at(h, d)
    }

    /// Prüfzeichen eines empfangenen Blocks im Fenster `r … r+7` prüfen
    /// (Konstantzeit-Vergleich je Zählerwert). Zähler steigt nur bei Treffer.
    pub fn check_in(&mut self, h: u8, d: &[u8], tag: &[u8]) -> Check {
        if self.rx_blocked() || tag.len() != TAG_LEN {
            self.misses += 1;
            return Check::Miss;
        }
        for c in self.window() {
            if mac_at(&self.mac_in, c, h, d)
                .verify_truncated_left(tag)
                .is_ok()
            {
                if let Some((gap, uncounted)) = self.hit(c) {
                    return Check::Hit { gap, uncounted };
                }
                break;
            }
        }
        self.misses += 1;
        Check::Miss
    }

    /// Ein empfangener Block gilt ohne Prüfung als nicht bestätigt (z. B. ein
    /// SEC-Block unter einem nicht angenommenen Schlüssel, 9.6/9.7): zählt
    /// wie ein Fehlschlag für den Lückenzuschlag; Zähler unverändert.
    pub fn note_miss(&mut self) {
        self.misses += 1;
    }

    /// B: Nutzdaten des CONFIRM (CTRL/6, nur Prüfzeichen, Zähler B>A = 0).
    pub fn confirm(&mut self) -> Result<[u8; TAG_LEN], String> {
        if self.role != Role::Responder || self.tx != 0 {
            return Err("CONFIRM nur als erster Block der annehmenden Seite".into());
        }
        let t = self.tag_at(H_CONFIRM, &[])?;
        self.confirmed = true;
        Ok(t)
    }

    /// A: erster Block von B muss CONFIRM mit gültigem Prüfzeichen für
    /// Zähler 0 sein (kein Fenster). `payload` = Nutzdaten des CTRL/6.
    pub fn check_confirm(&mut self, payload: &[u8]) -> bool {
        if self.role != Role::Initiator || self.confirmed || self.rx != 0 {
            return false;
        }
        if payload.len() != TAG_LEN {
            return false;
        }
        let ok = mac_at(&self.mac_in, 0, H_CONFIRM, &[])
            .verify_truncated_left(payload)
            .is_ok();
        if ok {
            self.rx = 1;
            self.misses = 0;
            self.confirmed = true;
        }
        ok
    }

    /// Gruppen-Sitzungsschlüssel beider Richtungen ableiten (9.8); liefert
    /// die Kennung `SHA-256(G)[0..4]`. Erst nach abgeschlossenem Handshake.
    pub fn group_keys(&mut self, group: &[u8; 32]) -> Result<[u8; 4], String> {
        self.tx_ready()?;
        let id = group_id(group);
        let mut ikm = Zeroizing::new([0u8; 64]);
        ikm[..32].copy_from_slice(group);
        ikm[32..].copy_from_slice(self.k_group.as_ref());
        let ab = hkdf32(&self.th, ikm.as_ref(), b"hamterm-v3 group enc A>B");
        let ba = hkdf32(&self.th, ikm.as_ref(), b"hamterm-v3 group enc B>A");
        let (out, inn) = match self.role {
            Role::Initiator => (ab, ba),
            Role::Responder => (ba, ab),
        };
        self.groups.retain(|g| g.id != id);
        self.groups.push(GroupKeys { id, out, inn });
        Ok(id)
    }

    fn enc_key(&self, key: EncKey, outgoing: bool) -> Option<&[u8; 32]> {
        match key {
            EncKey::Station => Some(if outgoing {
                &self.enc_out
            } else {
                &self.enc_in
            }),
            EncKey::Group(id) => self.groups.iter().find(|g| g.id == id).map(|g| {
                if outgoing {
                    &*g.out
                } else {
                    &*g.inn
                }
            }),
        }
    }

    /// SEC-Block bilden: Nutzdaten = ChaCha20-Poly1305(K, Nonce = 00000000 ‖
    /// Zähler, AAD = H) über `innere Art ‖ innere Nutzdaten`. Verbraucht
    /// einen Zählerwert.
    pub fn seal_out(
        &mut self,
        h: u8,
        inner_kind: u8,
        inner: &[u8],
        key: EncKey,
    ) -> Result<Vec<u8>, String> {
        self.tx_ready()?;
        if !sec_h_ok(h) {
            return Err(format!("H {h:#04x} ist kein SEC-Block"));
        }
        if inner_kind > 15 {
            return Err(format!("innere Art {inner_kind} zu groß"));
        }
        if inner.len() > MAX_SEC_INNER {
            return Err(format!(
                "innere Nutzdaten zu lang ({} > {MAX_SEC_INNER})",
                inner.len()
            ));
        }
        let aead = ChaCha20Poly1305::new(Key::from_slice(
            self.enc_key(key, true)
                .ok_or_else(|| "Gruppenschlüssel nicht abgeleitet".to_string())?,
        ));
        let c = self.take_tx()?;
        let mut msg = Zeroizing::new(Vec::with_capacity(1 + inner.len()));
        msg.push(inner_kind);
        msg.extend_from_slice(inner);
        let n = nonce_for(c);
        let out = aead.encrypt(
            Nonce::from_slice(&n),
            Payload {
                msg: &msg,
                aad: &[h],
            },
        );
        out.map_err(|_| "Schützen fehlgeschlagen".to_string())
    }

    /// SEC-Block öffnen, Fenster `r … r+7` wie bei Prüfzeichen. Fehler →
    /// [`SEC_UNREADABLE`], zählt als nicht bestätigt, Zähler unverändert.
    pub fn open_in(&mut self, h: u8, ct: &[u8], key: EncKey) -> Result<Opened, String> {
        match self.try_open(h, ct, key) {
            Some(o) => Ok(o),
            None => {
                self.misses += 1;
                Err(SEC_UNREADABLE.into())
            }
        }
    }

    /// Wie [`Session::open_in`], zählt einen Fehlschlag aber nicht mit: Wer
    /// mehrere angenommene Schlüssel nacheinander versucht (Kreuzungsfenster,
    /// 9.6 Punkt 7), ruft danach genau einmal [`Session::note_miss`] auf.
    pub fn try_open_in(&mut self, h: u8, ct: &[u8], key: EncKey) -> Option<Opened> {
        self.try_open(h, ct, key)
    }

    fn try_open(&mut self, h: u8, ct: &[u8], key: EncKey) -> Option<Opened> {
        if self.rx_blocked() || !sec_h_ok(h) || ct.len() < 1 + AEAD_TAG || ct.len() > 250 {
            return None;
        }
        let aead = ChaCha20Poly1305::new(Key::from_slice(self.enc_key(key, false)?));
        for c in self.window() {
            let n = nonce_for(c);
            if let Ok(pt) = aead.decrypt(Nonce::from_slice(&n), Payload { msg: ct, aad: &[h] }) {
                let pt = Zeroizing::new(pt);
                let (gap, uncounted) = self.hit(c)?;
                return Some(Opened {
                    inner_kind: pt[0],
                    inner: Zeroizing::new(pt[1..].to_vec()),
                    gap,
                    uncounted,
                });
            }
        }
        None
    }
}

/// Kennung eines Gruppenschlüssels: `SHA-256(G)[0..4]`.
pub fn group_id(group: &[u8; 32]) -> [u8; 4] {
    let d = Sha256::digest(group);
    [d[0], d[1], d[2], d[3]]
}

#[cfg(test)]
#[path = "sec_tests.rs"]
mod tests;
