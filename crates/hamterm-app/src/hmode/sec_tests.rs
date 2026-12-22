//! Tests für `sec.rs` (Abschnitt 9). Referenzwerte „Python“ stammen aus einer
//! unabhängigen Umsetzung mit dem Python-Paket `cryptography` (OpenSSL).

use super::*;
use rand::{Rng, RngCore, SeedableRng};

fn hex(s: &str) -> Vec<u8> {
    let s: String = s.split_whitespace().collect();
    (0..s.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap())
        .collect()
}

fn arr<const N: usize>(s: &str) -> [u8; N] {
    hex(s).try_into().unwrap()
}

fn seq(start: u8) -> [u8; 32] {
    std::array::from_fn(|i| start + i as u8)
}

/// Vollständiger Handshake mit Zufallsschlüsseln: (A, B, HELLO_B, HELLO_A).
fn pair() -> (Session, Session, Hello, Hello) {
    let ka = StationKey::generate();
    let kb = StationKey::generate();
    let (hs, hb) = Handshake::responder(&kb, "OE1XYZ", "OE2WAO", 3, 3, None).unwrap();
    let (ha, mut sa) =
        Handshake::initiator_finish(&ka, "OE2WAO", "OE1XYZ", 3, 3, &hb, None).unwrap();
    let mut sb = hs.responder_finish(&ha).unwrap();
    let c = sb.confirm().unwrap();
    assert!(sa.check_confirm(&c));
    (sa, sb, hb, ha)
}

// --- Bausteine: offizielle Testvektoren -----------------------------------

#[test]
fn ed25519_rfc8032_vector_1() {
    // RFC 8032, 7.1, TEST 1 (leere Nachricht).
    let sk = arr::<32>("9d61b19deffd5a60ba844af492ec2cc44449c5697b326919703bac031cae7f60");
    let pk = hex("d75a980182b10ab7d54bfed3c964073a0ee172f3daa62325af021a68f707511a");
    let sig = hex(
        "e5564300c360ac729086e2cc806e828a84877f1eb8e5d974d873e06522490155\
         5fb8821590a33bacc61e39701cf9b46bd25bf5f0595bbe24655141438e7a100b",
    );
    let k = StationKey::from_bytes(&sk);
    assert_eq!(k.public().to_vec(), pk);
    assert_eq!(k.sign(b"").to_vec(), sig);
    assert!(verify(&k.public(), b"", &k.sign(b"")));
    assert!(!verify(&k.public(), b"x", &k.sign(b"")));
    assert_eq!(*k.to_bytes(), sk);
}

#[test]
fn x25519_rfc7748_vector() {
    // RFC 7748, 5.2, erster Vektor.
    let scalar = arr::<32>("a546e36bf0527c9d3b16154b82465edd62144c0ac1fc5a18506a2244ba449ac4");
    let u = arr::<32>("e6db6867583030db3594c1a424b15f7c726624ec26b3353b10a903a6d0ab1c4c");
    let out = hex("c3da55379de9c6908e94ea4df28d084f32eccf03491c71f754b4075577a28552");
    assert_eq!(x25519_dalek::x25519(scalar, u).to_vec(), out);
    // RFC 7748, 6.1 (Alice/Bob).
    let a = StaticSecret::from(arr::<32>(
        "77076d0a7318a57d3c16c17251b26645df4c2f87ebc0992ab177fba51db92c2a",
    ));
    let b = StaticSecret::from(arr::<32>(
        "5dab087e624a8a4b79e17f8b83800ee66f3bb1292618b6fd1c2f8b27ff88e0eb",
    ));
    let pa = XPublic::from(&a);
    let pb = XPublic::from(&b);
    assert_eq!(
        pa.as_bytes().to_vec(),
        hex("8520f0098930a754748b7ddcb43ef75a0dbf3a0d26381af4eba4a98eaa9b4e6a")
    );
    assert_eq!(
        pb.as_bytes().to_vec(),
        hex("de9edb7d7b7dc1b4d35b61c2ece435373f8343c85b78674dadfc7e146f882b4f")
    );
    let k = hex("4a5d9d5ba4ce2de1728e3bf480350f25e07e21c947d19e3376f09b3c1e161742");
    assert_eq!(a.diffie_hellman(&pb).as_bytes().to_vec(), k);
    assert_eq!(b.diffie_hellman(&pa).as_bytes().to_vec(), k);
}

// --- Referenzwerte der ganzen Kette (Python) -------------------------------

const REF_HELLO_B: &str = "00064f453158595a064f453257414f244fe3b963e899dd295baffce248d3530f3a9a7479ba063002680ebfe7adad49e7f162a10bec559afea195e4dce84b69568d5d2cb0963eb446c0685e2b17f2f0e8fa584a0c297b3ffd113e9ff727e6d211a6a581cd298480ffd5858f679940a2984356b23bb8b30595d6e6737b5eb2fc37e3c0c251489afd0a0cec16f75e5507";
const REF_HELLO_A: &str = "00064f453257414f064f453158595a64b101b1d0be5a8704bd078f9895001fc03e8e9f9522f188dd128d9846d4846679b5562e8fe654f94078b112e8a98ba7901f853ae695bed7e0e3910bad049664018c65f391c191db15fcd99638e147679feb5b6ab6ac62091be5db6ea0dad8d7ea45b9a393517bc361b0c09d7d69bdef0354f2dc780c4fbb4c37f72cfa6e0909";
const REF_HELLO_B_KC: &str = "01064f453158595a064f453257414f244fe3b963e899dd295baffce248d3530f3a9a7479ba063002680ebfe7adad49e7f162a10bec559afea195e4dce84b69568d5d2cb0963eb446c0685e2b17f2f0e76bf3cc5fbe21ceda01958b16f54ce0eb3569681187112463cde26988f63304a7b5cbfba76d70704005d753cda4530987e5c0076be26cc05fc4f1262f985d3715af4a3a0540160c44dec164a41a70297e427e356084362dc260d07b1d833bbf5c8fa9971e83279cc1eab2f18262392dcb60a09915b0d929e9ecd98d16304b816fc12058b76c520b";

/// Handshake mit festen Schlüsseln wie im Python-Bezug.
fn fixed_pair() -> (Session, Session, Hello, Hello) {
    let ka = StationKey::from_bytes(&seq(0x01));
    let kb = StationKey::from_bytes(&seq(0x21));
    let (hs, hb) = Handshake::responder_with(
        &kb,
        "OE1XYZ",
        "OE2WAO",
        3,
        3,
        None,
        StaticSecret::from(seq(0x61)),
    )
    .unwrap();
    let (ha, sa) = Handshake::initiator_finish_with(
        &ka,
        "OE2WAO",
        "OE1XYZ",
        3,
        3,
        &hb,
        None,
        StaticSecret::from(seq(0x41)),
    )
    .unwrap();
    let sb = hs.responder_finish(&ha).unwrap();
    (sa, sb, hb, ha)
}

#[test]
fn reference_vectors_handshake_bytes() {
    let (mut sa, mut sb, hb, ha) = fixed_pair();
    assert_eq!(hb.encode().unwrap(), hex(REF_HELLO_B));
    assert_eq!(ha.encode().unwrap(), hex(REF_HELLO_A));
    assert_eq!(hb.encode().unwrap().len(), 143);
    assert_eq!(
        sa.transcript_hash().to_vec(),
        hex("5dd44d901cbd8c4447741e68bbfb7dcb38f24aa7a938e28eacf77cc5e3bf08aa")
    );
    assert_eq!(sa.transcript_hash(), sb.transcript_hash());
    assert_eq!(
        sa.mac_out.to_vec(),
        hex("a4b2bdf30c4f38b91c9bf7abd9706574f8c49e39361966cb17b8b92d76daf611")
    );
    assert_eq!(
        sb.mac_out.to_vec(),
        hex("a3316c8812eb5cd52d1fb5b1df47b23ba0983e5f38b1d4527a1e7d3f1cd7e53c")
    );
    assert_eq!(
        sa.enc_out.to_vec(),
        hex("73b2cc078efe62d73f83baf9fd268ff9311549c0bc3716bd2eaf63bfb5084467")
    );
    assert_eq!(
        sb.enc_out.to_vec(),
        hex("52d9daf01eb7e2de45fc8982163df03942fd30dffe9269271fff41917a03fef2")
    );
    assert_eq!(
        sa.k_group.to_vec(),
        hex("c7c08b2669ff2ba2f55669b42b599417088b74663dd5c3d9a77c77568839a407")
    );
    // CONFIRM = Prüfzeichen B>A, Zähler 0, H = 0x06, D leer.
    let c = sb.confirm().unwrap();
    assert_eq!(c.to_vec(), hex("39b1efdda129ff85"));
    assert!(sa.check_confirm(&c));
    // Erster Block von A: CHAT/0 „hi“, Zähler 0.
    let t = sa.tag_out(0x10, b"hi").unwrap();
    assert_eq!(t.to_vec(), hex("194f763e3881acd6"));
    assert_eq!(
        sb.check_in(0x10, b"hi", &t),
        Check::Hit {
            gap: 0,
            uncounted: 0
        }
    );
    // SEC von A, Zähler 1, H = 0x31, innere Art 0, „geheim“.
    let ct = sa.seal_out(0x31, 0, b"geheim", EncKey::Station).unwrap();
    assert_eq!(ct, hex("39e76e66d784e314a38a4feaa18dbbbd356f20ef0b574e"));
    let o = sb.open_in(0x31, &ct, EncKey::Station).unwrap();
    assert_eq!((o.inner_kind, o.inner.as_slice()), (0, &b"geheim"[..]));
    // Gruppe G = 81..A0: Kennung und SEC von B, Zähler 1.
    let g = seq(0x81);
    assert_eq!(group_id(&g).to_vec(), hex("091829fc"));
    let id = sa.group_keys(&g).unwrap();
    assert_eq!(sb.group_keys(&g).unwrap(), id);
    assert_eq!(
        sa.groups[0].out.to_vec(),
        hex("6149200389369f627884c7a4037a356d08771d5238bf2ba9184d67d32f3b6d51")
    );
    assert_eq!(
        sb.groups[0].out.to_vec(),
        hex("201c96902fa3f45c774df1b77f141aa3766a6ba33d726bf1fe8404dcb1e3b666")
    );
    let ct = sb.seal_out(0x32, 3, &[1, 2], EncKey::Group(id)).unwrap();
    assert_eq!(ct, hex("17ed594984154158ab27077ac6c47df430d289"));
    let o = sa.open_in(0x32, &ct, EncKey::Group(id)).unwrap();
    assert_eq!((o.inner_kind, o.inner.to_vec()), (3, vec![1, 2]));
}

#[test]
fn reference_vectors_versions_in_signature() {
    // v_off = 4, v_agr = 3: Reihenfolge der Versionen in sig_B und sig_A.
    let ka = StationKey::from_bytes(&seq(0x01));
    let kb = StationKey::from_bytes(&seq(0x21));
    let (hs, hb) = Handshake::responder_with(
        &kb,
        "OE1XYZ",
        "OE2WAO",
        4,
        3,
        None,
        StaticSecret::from(seq(0x61)),
    )
    .unwrap();
    assert_eq!(
        hb.sig.to_vec(),
        hex("61750d4f5afcb5312f50f00352f138755d3d93845310b57ce336d5ffa2058f68             332292aba3cd81592dec56647183ecfb8778a364b5496713a19fc56a5239090d")
    );
    let (ha, _) = Handshake::initiator_finish_with(
        &ka,
        "OE2WAO",
        "OE1XYZ",
        4,
        3,
        &hb,
        None,
        StaticSecret::from(seq(0x41)),
    )
    .unwrap();
    assert_eq!(
        ha.sig.to_vec(),
        hex("504a82fe2d89044fa827d2e12b8d3e18ac3ec0f1f8b55404c1c3561ceef352b3             e4e86553b90eb40aba8344d52133fd9a7210f59227a8ba6fd5d722bcd2e2ad06")
    );
    assert!(hs.responder_finish(&ha).is_ok());
}

#[test]
fn reference_vector_keychange() {
    let old = StationKey::from_bytes(&seq(0xa1));
    let kb = StationKey::from_bytes(&seq(0x21));
    assert_eq!(
        old.public().to_vec(),
        hex("0b47823e71095dd59be78ac271c576ef389f87b64561ab07cf9a4ebcd02d2041")
    );
    let kc = sign_keychange(&old, "OE1XYZ", &kb.public()).unwrap();
    assert_eq!(kc.old_fp.to_vec(), hex("e76bf3cc5fbe21ce"));
    assert_eq!(
        kc.sig_old.to_vec(),
        hex(
            "da01958b16f54ce0eb3569681187112463cde26988f63304a7b5cbfba76d7070\
             4005d753cda4530987e5c0076be26cc05fc4f1262f985d3715af4a3a0540160c"
        )
    );
    let (_, hb) = Handshake::responder_with(
        &kb,
        "OE1XYZ",
        "OE2WAO",
        3,
        3,
        Some(kc),
        StaticSecret::from(seq(0x61)),
    )
    .unwrap();
    assert_eq!(hb.encode().unwrap(), hex(REF_HELLO_B_KC));
    assert_eq!(hb.encode().unwrap().len(), 215);
}

#[test]
fn check_code_reference_and_symmetry() {
    let a = StationKey::from_bytes(&seq(0x01)).public();
    let b = StationKey::from_bytes(&seq(0x21)).public();
    let code = check_code(&a, &b);
    assert_eq!(code, "7584 9623 0397 5204 2523 7118 7077 4485");
    assert_eq!(check_code(&b, &a), code);
    assert_eq!(code.len(), 8 * 4 + 7);
    assert!(code
        .split(' ')
        .all(|g| g.len() == 4 && g.bytes().all(|c| c.is_ascii_digit())));
    // Je Schlüssel ein eigener Teil: andere Gegenstelle → anderer zweiter Teil.
    let c = StationKey::from_bytes(&seq(0x50)).public();
    assert_ne!(check_code(&a, &c), code);
}

#[test]
fn fingerprint_format() {
    let a = StationKey::from_bytes(&seq(0x01)).public();
    assert_eq!(fingerprint(&a).to_vec(), hex("65b60673d6ed884b"));
    assert_eq!(fingerprint_text(&a), "65b6 0673 d6ed 884b");
}

#[test]
fn ed_to_x25519_matches_reference_and_mail_dh() {
    let kb = StationKey::from_bytes(&seq(0x21));
    let mont = ed_to_x25519_public(&kb.public()).unwrap();
    assert_eq!(
        mont.to_vec(),
        hex("577faef0060dfd00c039272bc6fe7c42689ce16db47b6fc2aa41d19819ffa936")
    );
    // DH(eph, X25519 aus id_B) == DH(X25519-Geheimnis von B, eph_pub).
    let eph = StaticSecret::from(seq(0x41));
    let d1 = eph.diffie_hellman(&XPublic::from(mont));
    let d2 = kb.x25519_secret().diffie_hellman(&XPublic::from(&eph));
    let want = hex("248eeef6cee4bbd2670c1ca4d97add557a36dcf6abe30f705303680c45b93d73");
    assert_eq!(d1.as_bytes().to_vec(), want);
    assert_eq!(d2.as_bytes().to_vec(), want);
    // Zufallsschlüssel: beide Wege gleich.
    for _ in 0..20 {
        let k = StationKey::generate();
        let e = StaticSecret::random_from_rng(OsRng);
        let x = XPublic::from(ed_to_x25519_public(&k.public()).unwrap());
        assert_eq!(
            e.diffie_hellman(&x).as_bytes(),
            k.x25519_secret()
                .diffie_hellman(&XPublic::from(&e))
                .as_bytes()
        );
    }
    // Kein gültiger Punkt bzw. schwacher Schlüssel → Fehler.
    let invalid = (0u8..=255)
        .map(|i| {
            let mut b = [0u8; 32];
            b[0] = i;
            b[1] = 0x42;
            b
        })
        .find(|b| VerifyingKey::from_bytes(b).is_err())
        .expect("ein Wert ohne Kurvenpunkt");
    assert!(ed_to_x25519_public(&invalid).is_err());
    let mut ident = [0u8; 32];
    ident[0] = 1; // neutrales Element (y = 1), kleine Ordnung
    assert!(ed_to_x25519_public(&ident).is_err());
}

#[test]
fn normalize_call_rules() {
    assert_eq!(normalize_call("oe2wao-8").unwrap(), "OE2WAO");
    assert_eq!(normalize_call("DL1ABC").unwrap(), "DL1ABC");
    assert_eq!(normalize_call("K1").unwrap(), "K1");
    assert!(normalize_call("").is_err());
    assert!(normalize_call("-1").is_err());
    assert!(normalize_call("OE2WAOX").is_err());
    assert!(normalize_call("OE/2W").is_err());
    assert!(normalize_call("ÖE2WAO").is_err());
}

// --- Handshake ------------------------------------------------------------

#[test]
fn handshake_roundtrip_same_keys() {
    let (mut sa, mut sb, hb, ha) = pair();
    assert_eq!(sa.mac_out.as_ref(), sb.mac_in.as_ref());
    assert_eq!(sa.mac_in.as_ref(), sb.mac_out.as_ref());
    assert_eq!(sa.enc_out.as_ref(), sb.enc_in.as_ref());
    assert_eq!(sa.enc_in.as_ref(), sb.enc_out.as_ref());
    // Getrennte Richtungsschlüssel.
    assert_ne!(sa.mac_out.as_ref(), sa.mac_in.as_ref());
    assert_ne!(sa.enc_out.as_ref(), sa.enc_in.as_ref());
    assert_ne!(sa.mac_out.as_ref(), sa.enc_out.as_ref());
    assert_eq!(sa.peer_id, hb.id);
    assert_eq!(sb.peer_id, ha.id);
    assert_eq!(sa.peer_call, "OE1XYZ");
    assert_eq!(sb.peer_call, "OE2WAO");
    assert!(sa.is_confirmed() && sb.is_confirmed());
    for i in 0..100u32 {
        let d = format!("Block {i}").into_bytes();
        let t = sa.tag_out(0x10, &d).unwrap();
        assert_eq!(
            sb.check_in(0x10, &d, &t),
            Check::Hit {
                gap: 0,
                uncounted: 0
            }
        );
        let t = sb.tag_out(0x20, &d).unwrap();
        assert_eq!(
            sa.check_in(0x20, &d, &t),
            Check::Hit {
                gap: 0,
                uncounted: 0
            }
        );
    }
    // A: 100 Blöcke ab 0; B: CONFIRM + 100.
    assert_eq!((sa.tx_counter(), sb.rx_counter()), (100, 100));
    assert_eq!((sb.tx_counter(), sa.rx_counter()), (101, 101));
}

#[test]
fn calls_are_normalized_in_hello() {
    let kb = StationKey::generate();
    let (_, hb) = Handshake::responder(&kb, "oe1xyz-3", "oe2wao-15", 3, 3, None).unwrap();
    assert_eq!(
        (hb.own_call.as_str(), hb.seen_call.as_str()),
        ("OE1XYZ", "OE2WAO")
    );
    assert!(Handshake::responder(&kb, "TOOLONG1", "OE2WAO", 3, 3, None).is_err());
}

#[test]
fn seen_calls_reported_not_rejected() {
    // Über Knoten: B sieht A als Knotenrufzeichen – Hinweis, kein Abbruch.
    let ka = StationKey::generate();
    let kb = StationKey::generate();
    let (hs, hb) = Handshake::responder(&kb, "OE1XYZ", "OE5NOD", 3, 3, None).unwrap();
    let (ha, sa) = Handshake::initiator_finish(&ka, "OE2WAO", "OE1ABC", 3, 3, &hb, None).unwrap();
    let sb = hs.responder_finish(&ha).unwrap();
    assert_eq!(sa.peer_call, "OE1XYZ");
    assert_eq!(sa.peer_sees_me, "OE5NOD");
    assert_eq!(sb.peer_call, "OE2WAO");
    assert_eq!(sb.peer_sees_me, "OE1ABC");
}

#[test]
fn wrong_sig_rejected() {
    let ka = StationKey::generate();
    let kb = StationKey::generate();
    let (_, hb) = Handshake::responder(&kb, "OE1XYZ", "OE2WAO", 3, 3, None).unwrap();
    for i in [0usize, 31, 63] {
        let mut bad = hb.clone();
        bad.sig[i] ^= 0x01;
        let r = Handshake::initiator_finish(&ka, "OE2WAO", "OE1XYZ", 3, 3, &bad, None);
        assert_eq!(r.err().as_deref(), Some(AUTH_FAILED));
    }
    // Fremder Schlüssel unter B's Signatur.
    let mut bad = hb.clone();
    bad.id = StationKey::generate().public();
    assert!(Handshake::initiator_finish(&ka, "OE2WAO", "OE1XYZ", 3, 3, &bad, None).is_err());
    // Getauschtes eph.
    let mut bad = hb.clone();
    bad.eph[5] ^= 0x80;
    assert!(Handshake::initiator_finish(&ka, "OE2WAO", "OE1XYZ", 3, 3, &bad, None).is_err());
    // sig_A falsch → B lehnt ab.
    let (hs, hb) = Handshake::responder(&kb, "OE1XYZ", "OE2WAO", 3, 3, None).unwrap();
    let (mut ha, _) =
        Handshake::initiator_finish(&ka, "OE2WAO", "OE1XYZ", 3, 3, &hb, None).unwrap();
    ha.sig[10] ^= 0x04;
    assert_eq!(hs.responder_finish(&ha).err().as_deref(), Some(AUTH_FAILED));
}

#[test]
fn swapped_calls_rejected() {
    let ka = StationKey::generate();
    let kb = StationKey::generate();
    let (_, hb) = Handshake::responder(&kb, "OE1XYZ", "OE2WAO", 3, 3, None).unwrap();
    // Angreifer ändert im HELLO_B das gemeldete bzw. gesehene Rufzeichen.
    let mut bad = hb.clone();
    bad.own_call = "OE9EVE".into();
    assert!(Handshake::initiator_finish(&ka, "OE2WAO", "OE1XYZ", 3, 3, &bad, None).is_err());
    let mut bad = hb.clone();
    bad.seen_call = "OE9EVE".into();
    assert!(Handshake::initiator_finish(&ka, "OE2WAO", "OE1XYZ", 3, 3, &bad, None).is_err());
    let mut bad = hb.clone();
    std::mem::swap(&mut bad.own_call, &mut bad.seen_call);
    assert!(Handshake::initiator_finish(&ka, "OE2WAO", "OE1XYZ", 3, 3, &bad, None).is_err());
    // HELLO_B als HELLO_A zurückgespielt (Rolle 'B' statt 'A' signiert).
    let (hs, _) = Handshake::responder(&kb, "OE1XYZ", "OE2WAO", 3, 3, None).unwrap();
    assert!(hs.responder_finish(&hb).is_err());
    // Rufzeichen im HELLO_A geändert.
    let (hs, hb) = Handshake::responder(&kb, "OE1XYZ", "OE2WAO", 3, 3, None).unwrap();
    let (mut ha, _) =
        Handshake::initiator_finish(&ka, "OE2WAO", "OE1XYZ", 3, 3, &hb, None).unwrap();
    ha.own_call = "OE9EVE".into();
    assert!(hs.responder_finish(&ha).is_err());
}

#[test]
fn versions_are_signed() {
    let ka = StationKey::generate();
    let kb = StationKey::generate();
    // B signierte v_off = 4, A hatte 3 angeboten (oder umgekehrt) → Abbruch.
    let (_, hb) = Handshake::responder(&kb, "OE1XYZ", "OE2WAO", 4, 3, None).unwrap();
    assert!(Handshake::initiator_finish(&ka, "OE2WAO", "OE1XYZ", 3, 3, &hb, None).is_err());
    let (_, hb) = Handshake::responder(&kb, "OE1XYZ", "OE2WAO", 3, 3, None).unwrap();
    assert!(Handshake::initiator_finish(&ka, "OE2WAO", "OE1XYZ", 3, 4, &hb, None).is_err());
    // A signiert HELLO_A mit anderen Versionen als B → B lehnt ab.
    let (hs, hb) = Handshake::responder(&kb, "OE1XYZ", "OE2WAO", 4, 3, None).unwrap();
    let (mut ha, _) =
        Handshake::initiator_finish(&ka, "OE2WAO", "OE1XYZ", 4, 3, &hb, None).unwrap();
    ha.sig = ka.sign(&hello_a_msg(
        3,
        3,
        &ha.unsigned().unwrap(),
        &hb.encode().unwrap(),
    ));
    assert_eq!(hs.responder_finish(&ha).err().as_deref(), Some(AUTH_FAILED));
    // Mit gleichen Versionen geht es.
    let (hs, hb) = Handshake::responder(&kb, "OE1XYZ", "OE2WAO", 4, 3, None).unwrap();
    let (ha, _) = Handshake::initiator_finish(&ka, "OE2WAO", "OE1XYZ", 4, 3, &hb, None).unwrap();
    assert!(hs.responder_finish(&ha).is_ok());
}

#[test]
fn replayed_hello_b_gives_other_keys() {
    let ka = StationKey::generate();
    let kb = StationKey::generate();
    // Aufgezeichneter Lauf.
    let (hs1, hb1) = Handshake::responder(&kb, "OE1XYZ", "OE2WAO", 3, 3, None).unwrap();
    let (ha1, _) = Handshake::initiator_finish(&ka, "OE2WAO", "OE1XYZ", 3, 3, &hb1, None).unwrap();
    let mut sb1 = hs1.responder_finish(&ha1).unwrap();
    let old_confirm = sb1.confirm().unwrap();
    let old_tag = sb1.tag_out(0x10, b"hallo").unwrap();
    // Angreifer spielt HELLO_B erneut ein: Signatur gültig, …
    let (_, mut sa2) =
        Handshake::initiator_finish(&ka, "OE2WAO", "OE1XYZ", 3, 3, &hb1, None).unwrap();
    // … aber ohne das Geheimnis von eph_B kein gültiges CONFIRM.
    assert!(!sa2.check_confirm(&old_confirm));
    assert!(!sa2.check_confirm(&[0u8; 8]));
    assert!(!sa2.is_confirmed());
    // Vor dem CONFIRM nimmt A nichts an.
    assert_eq!(sa2.check_in(0x10, b"hallo", &old_tag), Check::Miss);
    assert_ne!(sa2.mac_in.as_ref(), sb1.mac_out.as_ref());
}

#[test]
fn replayed_hello_a_rejected() {
    let ka = StationKey::generate();
    let kb = StationKey::generate();
    let (_, hb1) = Handshake::responder(&kb, "OE1XYZ", "OE2WAO", 3, 3, None).unwrap();
    let (ha1, _) = Handshake::initiator_finish(&ka, "OE2WAO", "OE1XYZ", 3, 3, &hb1, None).unwrap();
    // Neuer Handshake von B (neues eph_B): altes HELLO_A passt nicht mehr.
    let (hs2, _) = Handshake::responder(&kb, "OE1XYZ", "OE2WAO", 3, 3, None).unwrap();
    assert!(hs2.responder_finish(&ha1).is_err());
}

#[test]
fn all_zero_dh_rejected() {
    let ka = StationKey::generate();
    let kb = StationKey::generate();
    // Kleine Ordnung (u = 0, u = 1): Ergebnis alles 0 → Abbruch, auch mit gültiger Signatur.
    for u in [0u8, 1] {
        let mut eph = [0u8; 32];
        eph[0] = u;
        let unsigned = hello_unsigned("OE1XYZ", "OE2WAO", &eph, &kb.public(), None);
        let hb = Hello {
            own_call: "OE1XYZ".into(),
            seen_call: "OE2WAO".into(),
            eph,
            id: kb.public(),
            keychange: None,
            sig: kb.sign(&hello_b_msg(3, 3, &unsigned)),
        };
        let r = Handshake::initiator_finish(&ka, "OE2WAO", "OE1XYZ", 3, 3, &hb, None);
        assert_eq!(r.err().as_deref(), Some(AUTH_FAILED));
        // Gleiches für HELLO_A.
        let (hs, hb) = Handshake::responder(&kb, "OE1XYZ", "OE2WAO", 3, 3, None).unwrap();
        let hb_bytes = hb.encode().unwrap();
        let unsigned = hello_unsigned("OE2WAO", "OE1XYZ", &eph, &ka.public(), None);
        let ha = Hello {
            own_call: "OE2WAO".into(),
            seen_call: "OE1XYZ".into(),
            eph,
            id: ka.public(),
            keychange: None,
            sig: ka.sign(&hello_a_msg(3, 3, &unsigned, &hb_bytes)),
        };
        assert_eq!(hs.responder_finish(&ha).err().as_deref(), Some(AUTH_FAILED));
    }
}

#[test]
fn keychange_is_signed_inside_hello() {
    let ka = StationKey::generate();
    let kb = StationKey::generate();
    let old = StationKey::generate();
    let kc = sign_keychange(&old, "OE1XYZ", &kb.public()).unwrap();
    let (hs, hb) = Handshake::responder(&kb, "OE1XYZ", "OE2WAO", 3, 3, Some(kc.clone())).unwrap();
    let (ha, sa) = Handshake::initiator_finish(&ka, "OE2WAO", "OE1XYZ", 3, 3, &hb, None).unwrap();
    assert!(hs.responder_finish(&ha).is_ok());
    assert_eq!(sa.peer_keychange.as_ref(), Some(&kc));
    // Entfernt oder verändert → Signatur des HELLO stimmt nicht.
    let mut bad = hb.clone();
    bad.keychange = None;
    assert!(Handshake::initiator_finish(&ka, "OE2WAO", "OE1XYZ", 3, 3, &bad, None).is_err());
    let mut bad = hb.clone();
    bad.keychange.as_mut().unwrap().old_fp[0] ^= 1;
    assert!(Handshake::initiator_finish(&ka, "OE2WAO", "OE1XYZ", 3, 3, &bad, None).is_err());
}

#[test]
fn keychange_valid_and_invalid() {
    let old = StationKey::generate();
    let new = StationKey::generate();
    let other = StationKey::generate();
    let kc = sign_keychange(&old, "oe1xyz-2", &new.public()).unwrap();
    assert_eq!(kc.old_fp, fingerprint(&old.public()));
    assert!(verify_keychange(
        &kc,
        &old.public(),
        "OE1XYZ",
        &new.public()
    ));
    // Anderes Rufzeichen, anderer neuer Schlüssel, falscher alter Schlüssel.
    assert!(!verify_keychange(
        &kc,
        &old.public(),
        "OE1XYY",
        &new.public()
    ));
    assert!(!verify_keychange(
        &kc,
        &old.public(),
        "OE1XYZ",
        &other.public()
    ));
    assert!(!verify_keychange(
        &kc,
        &other.public(),
        "OE1XYZ",
        &new.public()
    ));
    // Signatur gekippt.
    let mut bad = kc.clone();
    bad.sig_old[7] ^= 0x10;
    assert!(!verify_keychange(
        &bad,
        &old.public(),
        "OE1XYZ",
        &new.public()
    ));
    // Fingerabdruck passt nicht zum gegebenen alten Schlüssel.
    let mut bad = kc.clone();
    bad.old_fp[0] ^= 1;
    assert!(!verify_keychange(
        &bad,
        &old.public(),
        "OE1XYZ",
        &new.public()
    ));
    // old_fp == Fingerabdruck(id): wird ignoriert.
    let self_kc = sign_keychange(&new, "OE1XYZ", &new.public()).unwrap();
    assert!(!verify_keychange(
        &self_kc,
        &new.public(),
        "OE1XYZ",
        &new.public()
    ));
    // Ungültiges Rufzeichen.
    assert!(sign_keychange(&old, "", &new.public()).is_err());
    assert!(!verify_keychange(
        &kc,
        &old.public(),
        "OE1XYZ123",
        &new.public()
    ));
}

// --- HELLO-Format ----------------------------------------------------------

#[test]
fn hello_encode_decode_roundtrip() {
    let (_, _, hb, ha) = pair();
    for h in [hb, ha] {
        let b = h.encode().unwrap();
        let d = Hello::decode(&b).unwrap();
        assert_eq!(d, h);
        assert_eq!(d.encode().unwrap(), b);
    }
    let old = StationKey::generate();
    let kb = StationKey::generate();
    let kc = sign_keychange(&old, "K", &kb.public()).unwrap();
    let (_, hb) = Handshake::responder(&kb, "K", "A", 3, 3, Some(kc)).unwrap();
    let b = hb.encode().unwrap();
    assert_eq!(b.len(), 205);
    assert_eq!(Hello::decode(&b).unwrap(), hb);
}

#[test]
fn hello_decode_rejects_malformed() {
    let (_, _, hb, _) = pair();
    let b = hb.encode().unwrap();
    // Abgeschnitten und verlängert.
    for n in 0..b.len() {
        assert!(Hello::decode(&b[..n]).is_err(), "Länge {n}");
    }
    let mut long = b.clone();
    long.push(0);
    assert!(Hello::decode(&long).is_err());
    // Reservierte Flag-Bits; KEYCHANGE-Bit ohne Daten.
    for f in [0x02u8, 0x80, 0x01] {
        let mut x = b.clone();
        x[0] = f;
        assert!(Hello::decode(&x).is_err(), "Flags {f:#x}");
    }
    // Rufzeichenlänge 0 und 7, Kleinbuchstabe, Sonderzeichen.
    let mut x = b.clone();
    x[1] = 0;
    assert!(Hello::decode(&x).is_err());
    let mut x = b.clone();
    x[1] = 7;
    assert!(Hello::decode(&x).is_err());
    let mut x = b.clone();
    x[2] = b'o';
    assert!(Hello::decode(&x).is_err());
    let mut x = b.clone();
    x[10] = b'-';
    assert!(Hello::decode(&x).is_err());
}

#[test]
fn hello_decode_garbage() {
    let mut rng = rand::rngs::StdRng::seed_from_u64(0x5ec);
    let (_, _, hb, _) = pair();
    let good = hb.encode().unwrap();
    for i in 0..10_000 {
        let b = if i % 2 == 0 {
            let n = rng.gen_range(0..300);
            let mut v = vec![0u8; n];
            rng.fill_bytes(&mut v);
            // Manchmal plausibler Anfang, damit der Leser tiefer kommt.
            if n > 3 && rng.gen_bool(0.5) {
                v[0] = rng.gen_range(0..2);
                v[1] = rng.gen_range(0..8);
            }
            v
        } else {
            let mut v = good.clone();
            for _ in 0..rng.gen_range(1..4) {
                let p = rng.gen_range(0..v.len());
                v[p] = rng.gen();
            }
            v.truncate(rng.gen_range(0..=v.len()));
            v
        };
        if let Ok(h) = Hello::decode(&b) {
            // Was der Leser annimmt, ist kanonisch.
            assert_eq!(h.encode().unwrap(), b);
        }
    }
}

// --- Prüfzeichen -----------------------------------------------------------

#[test]
fn tag_mismatch_after_bitflip() {
    let (mut sa, mut sb, _, _) = pair();
    let d = b"Hallo Welt".to_vec();
    let t = sa.tag_out(0x10, &d).unwrap();
    let r = sb.rx_counter();
    let mut d2 = d.clone();
    d2[0] ^= 1;
    assert_eq!(sb.check_in(0x10, &d2, &t), Check::Miss);
    assert_eq!(sb.check_in(0x11, &d, &t), Check::Miss); // anderes H
    let mut t2 = t;
    t2[7] ^= 0x80;
    assert_eq!(sb.check_in(0x10, &d, &t2), Check::Miss);
    assert_eq!(sb.check_in(0x10, &d, &t[..7]), Check::Miss); // falsche Länge
    assert_eq!(sb.check_in(0x10, &d, &[]), Check::Miss);
    assert_eq!(sb.rx_counter(), r, "Zähler steigt nur bei Treffer");
    // Der echte Block kommt danach trotzdem an, ohne Lücke.
    assert_eq!(
        sb.check_in(0x10, &d, &t),
        Check::Hit {
            gap: 0,
            uncounted: 0
        }
    );
}

#[test]
fn counter_window_gap_and_replay() {
    let (mut sa, mut sb, _, _) = pair();
    let blocks: Vec<(Vec<u8>, [u8; 8])> = (0..20u8)
        .map(|i| {
            let d = vec![i; 3];
            let t = sa.tag_out(0x20, &d).unwrap();
            (d, t)
        })
        .collect();
    // Block 0 normal.
    assert_eq!(
        sb.check_in(0x20, &blocks[0].0, &blocks[0].1),
        Check::Hit {
            gap: 0,
            uncounted: 0
        }
    );
    // Wiederholung von Block 0 (älterer Zähler) → nie angenommen.
    assert_eq!(sb.check_in(0x20, &blocks[0].0, &blocks[0].1), Check::Miss);
    // Blöcke 1..3 fehlen, Block 4 → Lücke 3; ein Miss schon gezählt → 2 offen.
    assert_eq!(
        sb.check_in(0x20, &blocks[4].0, &blocks[4].1),
        Check::Hit {
            gap: 3,
            uncounted: 2
        }
    );
    assert_eq!(sb.rx_counter(), 5);
    // Spätere Wiederholung der übersprungenen Blöcke → Miss.
    assert_eq!(sb.check_in(0x20, &blocks[2].0, &blocks[2].1), Check::Miss);
    // Block 5+8 = 13 liegt außerhalb des Fensters r..r+7 → Miss.
    assert_eq!(sb.check_in(0x20, &blocks[13].0, &blocks[13].1), Check::Miss);
    assert_eq!(sb.rx_counter(), 5);
    // Block 12 = r+7 liegt gerade noch im Fenster.
    assert_eq!(
        sb.check_in(0x20, &blocks[12].0, &blocks[12].1),
        Check::Hit {
            gap: 7,
            uncounted: 5
        }
    );
    assert_eq!(
        sb.check_in(0x20, &blocks[13].0, &blocks[13].1),
        Check::Hit {
            gap: 0,
            uncounted: 0
        }
    );
}

#[test]
fn injected_block_does_not_desync() {
    let (mut sa, mut sb, _, _) = pair();
    // Eingeschleuster Block mit falschem Prüfzeichen, dann echte Blöcke.
    assert_eq!(sb.check_in(0x10, b"fake", &[0x55; 8]), Check::Miss);
    for i in 0..5u8 {
        let t = sa.tag_out(0x10, &[i]).unwrap();
        assert_eq!(
            sb.check_in(0x10, &[i], &t),
            Check::Hit {
                gap: 0,
                uncounted: 0
            }
        );
    }
    // Ersetzter Block (eingeschleust statt echtem): Miss, dann Lücke 1, schon gezählt.
    let _lost = sa.tag_out(0x10, b"echt").unwrap();
    assert_eq!(sb.check_in(0x10, b"ersatz", &[0xAA; 8]), Check::Miss);
    let t = sa.tag_out(0x10, b"weiter").unwrap();
    assert_eq!(
        sb.check_in(0x10, b"weiter", &t),
        Check::Hit {
            gap: 1,
            uncounted: 0
        }
    );
}

#[test]
fn counter_desync_detected() {
    let (mut sa, mut sb, _, _) = pair();
    // Mehr als das Fenster verloren → nichts wird mehr bestätigt.
    for _ in 0..TAG_WINDOW {
        sa.tag_out(0x10, b"weg").unwrap();
    }
    let t = sa.tag_out(0x10, b"spaet").unwrap();
    assert_eq!(sb.check_in(0x10, b"spaet", &t), Check::Miss);
    // Sitzungen verschiedener Handshakes passen nie zusammen.
    let (mut sa2, _, _, _) = pair();
    let t = sa2.tag_out(0x10, b"x").unwrap();
    assert_eq!(sb.check_in(0x10, b"x", &t), Check::Miss);
}

#[test]
fn tag_and_seal_share_counter() {
    let (mut sa, mut sb, _, _) = pair();
    let t0 = sa.tag_out(0x10, b"a").unwrap();
    let c1 = sa.seal_out(0x31, 0, b"b", EncKey::Station).unwrap();
    let t2 = sa.tag_out(0x05, b"").unwrap();
    assert_eq!(sa.tx_counter(), 3);
    assert!(matches!(
        sb.check_in(0x10, b"a", &t0),
        Check::Hit { gap: 0, .. }
    ));
    assert_eq!(sb.open_in(0x31, &c1, EncKey::Station).unwrap().gap, 0);
    assert!(matches!(
        sb.check_in(0x05, b"", &t2),
        Check::Hit { gap: 0, .. }
    ));
    // Verlorener SEC-Block zeigt sich als Lücke beim nächsten Prüfzeichen.
    let _lost = sa.seal_out(0x31, 0, b"c", EncKey::Station).unwrap();
    let t = sa.tag_out(0x10, b"d").unwrap();
    assert_eq!(
        sb.check_in(0x10, b"d", &t),
        Check::Hit {
            gap: 1,
            uncounted: 1
        }
    );
}

// --- CONFIRM ---------------------------------------------------------------

#[test]
fn confirm_rules() {
    let ka = StationKey::generate();
    let kb = StationKey::generate();
    let (hs, hb) = Handshake::responder(&kb, "OE1XYZ", "OE2WAO", 3, 3, None).unwrap();
    let (ha, mut sa) =
        Handshake::initiator_finish(&ka, "OE2WAO", "OE1XYZ", 3, 3, &hb, None).unwrap();
    let mut sb = hs.responder_finish(&ha).unwrap();
    assert!(!sa.is_confirmed());
    assert!(sa.confirm().is_err(), "A sendet kein CONFIRM");
    // Vor dem Abschluss sendet keine Seite Blöcke mit Prüfzeichen (nur BYE
    // ohne Prüfzeichen); kein Zähler wird verbraucht.
    assert_eq!(sa.tag_out(0x00, b"").err().as_deref(), Some(NOT_READY));
    assert_eq!(sb.tag_out(0x10, b"x").err().as_deref(), Some(NOT_READY));
    assert_eq!((sa.tx_counter(), sb.tx_counter()), (0, 0));
    // Ist der Zähler von B schon weiter, ist CONFIRM nicht mehr möglich.
    let mut sb_other = {
        let (hs, hb) = Handshake::responder(&kb, "OE1XYZ", "OE2WAO", 3, 3, None).unwrap();
        let (ha, _) =
            Handshake::initiator_finish(&ka, "OE2WAO", "OE1XYZ", 3, 3, &hb, None).unwrap();
        hs.responder_finish(&ha).unwrap()
    };
    sb_other.tx = 1;
    assert!(sb_other.confirm().is_err());
    // Ein Prüfzeichen für Zähler 1 gilt nicht als CONFIRM (kein Fenster).
    let mut probe = sb.mac_out.clone();
    let t1 = {
        let full = mac_at(&probe, 1, H_CONFIRM, &[]).finalize().into_bytes();
        let mut t = [0u8; 8];
        t.copy_from_slice(&full[..8]);
        t
    };
    probe.fill(0);
    assert!(!sa.check_confirm(&t1));
    assert!(!sa.check_confirm(&[0; 7]));
    assert!(!sa.check_confirm(&[0; 9]));
    let c = sb.confirm().unwrap();
    assert!(sb.confirm().is_err(), "nur einmal");
    assert!(sb.is_confirmed());
    assert!(!sb.check_confirm(&c), "B prüft kein CONFIRM");
    assert!(sa.check_confirm(&c));
    assert!(sa.is_confirmed());
    assert!(!sa.check_confirm(&c), "ein zweites CONFIRM gilt nicht");
    assert_eq!(sa.rx_counter(), 1);
    // Danach normaler Empfang ab Zähler 1.
    let t = sb.tag_out(0x10, b"ok").unwrap();
    assert_eq!(
        sa.check_in(0x10, b"ok", &t),
        Check::Hit {
            gap: 0,
            uncounted: 0
        }
    );
}

#[test]
fn initiator_rejects_blocks_before_confirm() {
    let ka = StationKey::generate();
    let kb = StationKey::generate();
    let (hs, hb) = Handshake::responder(&kb, "OE1XYZ", "OE2WAO", 3, 3, None).unwrap();
    let (ha, mut sa) =
        Handshake::initiator_finish(&ka, "OE2WAO", "OE1XYZ", 3, 3, &hb, None).unwrap();
    let mut sb = hs.responder_finish(&ha).unwrap();
    let c = sb.confirm().unwrap();
    let t = sb.tag_out(0x10, b"zu frueh").unwrap();
    let s = sb.seal_out(0x31, 0, b"zu frueh", EncKey::Station).unwrap();
    // Ohne CONFIRM: alles Miss, auch das echte CONFIRM als normaler Block.
    assert_eq!(sa.check_in(H_CONFIRM, &[], &c), Check::Miss);
    assert_eq!(sa.check_in(0x10, b"zu frueh", &t), Check::Miss);
    assert!(sa.open_in(0x31, &s, EncKey::Station).is_err());
    assert_eq!(sa.rx_counter(), 0);
}

// --- Verschlüsselung -------------------------------------------------------

#[test]
fn seal_open_roundtrip_and_tamper() {
    let (mut sa, mut sb, _, _) = pair();
    let ct = sa
        .seal_out(0x31, 1, b"Notfallmeldung", EncKey::Station)
        .unwrap();
    assert_eq!(ct.len(), 1 + 14 + AEAD_TAG);
    // Bitkippen im Chiffrat bzw. im Kennzeichen, anderes H (AAD).
    for p in [0, 5, ct.len() - 1] {
        let mut x = ct.clone();
        x[p] ^= 0x01;
        assert_eq!(
            sb.open_in(0x31, &x, EncKey::Station).err().as_deref(),
            Some(SEC_UNREADABLE)
        );
    }
    assert!(sb.open_in(0x32, &ct, EncKey::Station).is_err());
    assert!(sb.open_in(0x30, &ct, EncKey::Station).is_err());
    assert!(sb.open_in(0x31, &ct[..16], EncKey::Station).is_err());
    // Unter einem nicht abgeleiteten Gruppenschlüssel nicht lesbar.
    assert!(sb.open_in(0x31, &ct, EncKey::Group([1, 2, 3, 4])).is_err());
    assert_eq!(sb.rx_counter(), 0, "Fehlschläge ändern den Zähler nicht");
    let o = sb.open_in(0x31, &ct, EncKey::Station).unwrap();
    assert_eq!(
        o,
        Opened {
            inner_kind: 1,
            inner: Zeroizing::new(b"Notfallmeldung".to_vec()),
            gap: 0,
            uncounted: 0
        }
    );
    // Wiederholung desselben SEC-Blocks → nicht lesbar.
    assert!(sb.open_in(0x31, &ct, EncKey::Station).is_err());
    // Gegenrichtung.
    let ct = sb.seal_out(0x32, 4, &[9; 100], EncKey::Station).unwrap();
    assert_eq!(
        sa.open_in(0x32, &ct, EncKey::Station)
            .unwrap()
            .inner
            .to_vec(),
        vec![9; 100]
    );
}

#[test]
fn seal_limits() {
    let (mut sa, mut sb, _, _) = pair();
    let ct = sa
        .seal_out(0x32, 2, &[0; MAX_SEC_INNER], EncKey::Station)
        .unwrap();
    assert_eq!(ct.len(), 250);
    assert_eq!(
        sb.open_in(0x32, &ct, EncKey::Station).unwrap().inner.len(),
        MAX_SEC_INNER
    );
    assert!(sa
        .seal_out(0x32, 2, &[0; MAX_SEC_INNER + 1], EncKey::Station)
        .is_err());
    assert!(sa.seal_out(0x10, 0, b"x", EncKey::Station).is_err());
    assert!(sa.seal_out(0x33, 0, b"x", EncKey::Station).is_err());
    assert!(sa.seal_out(0x31, 16, b"x", EncKey::Station).is_err());
    assert!(sa.seal_out(0x31, 0, b"x", EncKey::Group([0; 4])).is_err());
    // Abgelehnte Aufrufe verbrauchen keinen Zähler.
    assert_eq!(sa.tx_counter(), 1);
    assert_eq!(MAX_TAGGED_D, 242);
}

#[test]
fn group_keys_per_session_and_direction() {
    let (mut sa, mut sb, _, _) = pair();
    let g = [7u8; 32];
    let id = sa.group_keys(&g).unwrap();
    assert_eq!(id, group_id(&g));
    assert_eq!(sb.group_keys(&g).unwrap(), id);
    let ct = sa.seal_out(0x31, 0, b"Gruppe", EncKey::Group(id)).unwrap();
    // Unter dem Stationsschlüssel nicht lesbar.
    assert!(sb.open_in(0x31, &ct, EncKey::Station).is_err());
    assert_eq!(
        sb.open_in(0x31, &ct, EncKey::Group(id))
            .unwrap()
            .inner
            .to_vec(),
        b"Gruppe"
    );
    // Andere Gruppe: anderer Schlüssel.
    let id2 = sb.group_keys(&[8u8; 32]).unwrap();
    let ct = sa.seal_out(0x31, 0, b"x", EncKey::Group(id)).unwrap();
    assert!(sb.open_in(0x31, &ct, EncKey::Group(id2)).is_err());
    // Dieselbe Gruppe in einer anderen Sitzung: andere Schlüssel.
    let (mut sc, _, _, _) = pair();
    sc.group_keys(&g).unwrap();
    assert_ne!(sc.groups[0].out.as_ref(), sa.groups[0].out.as_ref());
    // Richtungen getrennt.
    assert_ne!(sa.groups[0].out.as_ref(), sa.groups[0].inn.as_ref());
    // Erneutes Ableiten ersetzt den Eintrag.
    sa.group_keys(&g).unwrap();
    assert_eq!(sa.groups.len(), 1);
}

// --- Budget (9.3) ----------------------------------------------------------

#[test]
fn budget_hello_sizes() {
    use crate::hmode::frame::OVERHEAD;
    let ka = StationKey::generate();
    let kb = StationKey::generate();
    let kc = sign_keychange(&StationKey::generate(), "OE1XYZ", &kb.public()).unwrap();
    for with_kc in [false, true] {
        let kcb = with_kc.then(|| kc.clone());
        let (hs, hb) = Handshake::responder(&kb, "OE1XYZ", "OE2WAO", 3, 3, kcb.clone()).unwrap();
        let (ha, _) = Handshake::initiator_finish(&ka, "OE2WAO", "OE1XYZ", 3, 3, &hb, kcb).unwrap();
        let mut sb = hs.responder_finish(&ha).unwrap();
        let confirm = sb.confirm().unwrap();
        let hello_len = hb.encode().unwrap().len();
        assert_eq!(hello_len, if with_kc { 215 } else { 143 });
        assert_eq!(ha.encode().unwrap().len(), hello_len);
        let offer = "[hamterm:mode? 3]\r".len();
        let accept = "[hamterm:mode 3]\r".len();
        assert_eq!((offer, accept), (18, 17));
        let a_to_b = offer + OVERHEAD + hello_len;
        let b_pkt1 = accept + OVERHEAD + hello_len;
        let b_to_a = b_pkt1 + OVERHEAD + confirm.len();
        assert!(b_pkt1 <= 256, "Paket 1 von B: {b_pkt1}");
        assert!(OVERHEAD + hello_len <= 256);
        let limit = if with_kc { 600 } else { 400 };
        assert!(a_to_b <= limit && b_to_a <= limit, "{a_to_b} / {b_to_a}");
        if with_kc {
            assert_eq!((a_to_b, b_pkt1, b_to_a), (239, 238, 252));
        } else {
            assert_eq!((a_to_b, b_pkt1, b_to_a), (167, 166, 180));
        }
    }
    // Prüfzeichen ≤ 8 Byte; Verschlüsselung +9 gegenüber signiert (≤ 16).
    const { assert!(TAG_LEN <= 8) };
    let (mut sa, _, _, _) = pair();
    let ct = sa.seal_out(0x31, 0, &[0; 40], EncKey::Station).unwrap();
    assert_eq!(ct.len() - (40 + TAG_LEN), 9);
}

#[test]
fn budget_signed_chat_40_chars() {
    // 40 Zeichen Chat mit Prüfzeichen (gepackt, CHAT/1) nicht größer als
    // dieselbe Zeile im Klartext ohne hamterm-Modus.
    use crate::hmode::zchat::{ChatZ, Packed};
    let lines = [
        "Hallo Mike, wie geht es dir heute? 73 de",
        "Danke fuer die Verbindung, bis bald! 73\r",
        "Good morning, signal is fine here. 73 de",
    ];
    for line in lines {
        assert_eq!(line.len(), 40, "{line:?}");
        let mut z = ChatZ::new();
        let size = match z.pack(line.as_bytes()) {
            Packed::Z(p) => p.len(),
            Packed::Raw => line.len(),
        };
        assert!(
            size + TAG_LEN <= line.len(),
            "{line:?}: {size} + {TAG_LEN} > 40"
        );
    }
}

#[test]
fn debug_never_shows_secret() {
    let sk = seq(0x01);
    let k = StationKey::from_bytes(&sk);
    let secret_hex: String = sk.iter().map(|b| format!("{b:02x}")).collect();
    let s = format!("{k:?}");
    assert!(!s.contains(&secret_hex[..16]));
    assert!(s.contains(&fingerprint_text(&k.public())));
    let (sa, _, _, _) = pair();
    let s = format!("{sa:?}");
    let mac_hex: String = sa.mac_out.iter().map(|b| format!("{b:02x}")).collect();
    assert!(!s.contains(&mac_hex[..16]));
    let kb = StationKey::generate();
    let (hs, _) = Handshake::responder(&kb, "OE1XYZ", "OE2WAO", 3, 3, None).unwrap();
    assert!(format!("{hs:?}").starts_with("Handshake"));
}

// --- Fix-Runde 1: Missbrauchssperren ---------------------------------------

#[test]
fn no_sending_before_handshake_complete() {
    let ka = StationKey::generate();
    let kb = StationKey::generate();
    let (hs, hb) = Handshake::responder(&kb, "OE1XYZ", "OE2WAO", 3, 3, None).unwrap();
    let (ha, mut sa) =
        Handshake::initiator_finish(&ka, "OE2WAO", "OE1XYZ", 3, 3, &hb, None).unwrap();
    let mut sb = hs.responder_finish(&ha).unwrap();
    let g = [3u8; 32];
    // A vor CONFIRM, B vor eigenem CONFIRM: alles verweigert.
    for s in [&mut sa, &mut sb] {
        assert_eq!(s.tag_out(0x10, b"x").err().as_deref(), Some(NOT_READY));
        assert_eq!(
            s.seal_out(0x31, 0, b"x", EncKey::Station).err().as_deref(),
            Some(NOT_READY)
        );
        assert_eq!(s.group_keys(&g).err().as_deref(), Some(NOT_READY));
        assert_eq!(s.tx_counter(), 0);
        assert!(s.groups.is_empty());
    }
    // B nach CONFIRM darf senden, A noch nicht.
    let c = sb.confirm().unwrap();
    assert!(sb.tag_out(0x10, b"x").is_ok());
    assert!(sb.seal_out(0x31, 0, b"x", EncKey::Station).is_ok());
    assert!(sb.group_keys(&g).is_ok());
    assert!(sa.tag_out(0x10, b"x").is_err());
    // Ein falsches CONFIRM gibt A nicht frei.
    assert!(!sa.check_confirm(&[0u8; 8]));
    assert!(sa.seal_out(0x31, 0, b"x", EncKey::Station).is_err());
    assert!(sa.check_confirm(&c));
    assert!(sa.tag_out(0x10, b"x").is_ok());
    assert!(sa.seal_out(0x31, 0, b"x", EncKey::Station).is_ok());
    assert!(sa.group_keys(&g).is_ok());
}

#[test]
fn counter_exhaustion_is_error() {
    let (mut sa, mut sb, _, _) = pair();
    sa.tx = u64::MAX - 1;
    let t = sa.tag_out(0x10, b"letzter").unwrap();
    assert_eq!(sa.tx_counter(), u64::MAX);
    assert_eq!(
        sa.tag_out(0x10, b"zu viel").err().as_deref(),
        Some("Zähler erschöpft")
    );
    assert!(sa.seal_out(0x31, 0, b"zu viel", EncKey::Station).is_err());
    assert_eq!(sa.tx_counter(), u64::MAX, "u64::MAX wird nie vergeben");
    // Empfang am oberen Ende: kein Überlauf, keine Panik.
    sb.rx = u64::MAX - 1;
    assert_eq!(
        sb.check_in(0x10, b"letzter", &t),
        Check::Hit {
            gap: 0,
            uncounted: 0
        }
    );
    assert_eq!(sb.rx_counter(), u64::MAX);
    assert_eq!(sb.check_in(0x10, b"letzter", &t), Check::Miss);
    assert!(sb.open_in(0x31, &[0u8; 20], EncKey::Station).is_err());
    // Fenster nahe u64::MAX: Werte über u64::MAX werden übersprungen.
    sb.rx = u64::MAX - 3;
    assert_eq!(
        sb.check_in(0x10, b"letzter", &t),
        Check::Hit {
            gap: 2,
            uncounted: 0
        }
    );
}

#[test]
fn opened_debug_hides_plaintext() {
    let (mut sa, mut sb, _, _) = pair();
    let ct = sa
        .seal_out(0x31, 0, b"GEHEIMTEXT", EncKey::Station)
        .unwrap();
    let o = sb.open_in(0x31, &ct, EncKey::Station).unwrap();
    let s = format!("{o:?}");
    assert!(!s.contains("GEHEIMTEXT"));
    assert!(!s.contains("71, 69, 72")); // auch nicht als Byte-Liste
    assert!(s.contains("len: 10"), "{s}");
    assert!(s.contains("inner_kind: 0"), "{s}");
}

#[test]
fn hello_encode_refuses_invalid_calls() {
    let (_, _, hb, _) = pair();
    for (own, seen) in [
        ("", "OE2WAO"),
        ("OE1XYZ", "OE2WAOX"),
        ("oe1xyz", "OE2WAO"),
        ("OE1XYZ", "OE-2"),
    ] {
        let mut bad = hb.clone();
        bad.own_call = own.into();
        bad.seen_call = seen.into();
        assert!(bad.encode().is_err(), "{own}/{seen}");
        let ka = StationKey::generate();
        let r = Handshake::initiator_finish(&ka, "OE2WAO", "OE1XYZ", 3, 3, &bad, None);
        assert_eq!(r.err().as_deref(), Some(AUTH_FAILED));
    }
    // 200-stelliges Rufzeichen: früher wäre die Länge als u8 abgeschnitten worden.
    let mut bad = hb.clone();
    bad.own_call = "A".repeat(300);
    assert!(bad.encode().is_err());
}

#[test]
fn note_miss_counts_for_gap_surcharge() {
    let (mut sa, mut sb, _, _) = pair();
    let b0 = (vec![1u8], sa.tag_out(0x20, &[1]).unwrap());
    let b1 = (vec![2u8], sa.tag_out(0x20, &[2]).unwrap());
    let _ = b0;
    // Block 0 fehlt; statt seiner kam ein ungeprüfter (z. B. SEC) Block.
    sb.note_miss();
    assert_eq!(sb.rx_counter(), 0, "Zähler unverändert");
    assert_eq!(
        sb.check_in(0x20, &b1.0, &b1.1),
        Check::Hit {
            gap: 1,
            uncounted: 0
        }
    );
}
