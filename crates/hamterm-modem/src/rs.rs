//! Reed-Solomon über GF(256) für FX.25: Feldpolynom 0x11D, Nullstellen
//! α¹ … αⁿ, verkürzte Blöcke (die fehlenden Datenbyte gelten als 0 und stehen
//! zwischen Daten und Prüfbyte; gesendet werden sie nicht).

/// Länge des unverkürzten Codeworts.
const N: usize = 255;

struct Field {
    exp: [u8; 2 * N],
    log: [u8; 256],
}

const fn field() -> Field {
    let mut exp = [0u8; 2 * N];
    let mut log = [0u8; 256];
    let mut x: u16 = 1;
    let mut i = 0;
    while i < N {
        exp[i] = x as u8;
        exp[i + N] = x as u8;
        log[x as usize] = i as u8;
        x <<= 1;
        if x & 0x100 != 0 {
            x ^= 0x11D;
        }
        i += 1;
    }
    Field { exp, log }
}

static GF: Field = field();

fn mul(a: u8, b: u8) -> u8 {
    if a == 0 || b == 0 {
        0
    } else {
        GF.exp[usize::from(GF.log[usize::from(a)]) + usize::from(GF.log[usize::from(b)])]
    }
}

/// `b` ≠ 0.
fn div(a: u8, b: u8) -> u8 {
    if a == 0 {
        0
    } else {
        GF.exp[usize::from(GF.log[usize::from(a)]) + N - usize::from(GF.log[usize::from(b)])]
    }
}

/// α^e.
fn alpha(e: usize) -> u8 {
    GF.exp[e % N]
}

/// Polynomwert an der Stelle `x`, Koeffizienten ab der niedrigsten Potenz.
fn eval(p: &[u8], x: u8) -> u8 {
    p.iter().rev().fold(0, |acc, &c| mul(acc, x) ^ c)
}

/// Prüfbyte zu `data` (höchstens 255 − `n_check` Byte), höchste Potenz zuerst.
pub(crate) fn encode(data: &[u8], n_check: usize) -> Vec<u8> {
    debug_assert!(data.len() + n_check <= N);
    // Generatorpolynom ∏ (x − αⁱ), niedrigste Potenz zuerst
    let mut gen = vec![1u8];
    for i in 1..=n_check {
        let root = alpha(i);
        gen.push(0);
        for k in (0..gen.len()).rev() {
            let low = if k > 0 { gen[k - 1] } else { 0 };
            gen[k] = mul(gen[k], root) ^ low;
        }
    }
    let mut rem = vec![0u8; n_check];
    let fill = N - n_check - data.len();
    for &d in data.iter().chain(std::iter::repeat_n(&0u8, fill)) {
        let f = d ^ rem[0];
        rem.rotate_left(1);
        rem[n_check - 1] = 0;
        for (k, r) in rem.iter_mut().enumerate() {
            *r ^= mul(f, gen[n_check - 1 - k]);
        }
    }
    rem
}

/// Potenz von x, die das Byte `i` eines verkürzten Blocks der Länge `len` trägt.
fn power_of(i: usize, len: usize, n_check: usize) -> usize {
    if i < len - n_check {
        N - 1 - i
    } else {
        len - 1 - i
    }
}

/// Syndrome S₁ … Sₙ; alle 0 bei einem gültigen Codewort.
fn syndromes(block: &[u8], n_check: usize) -> Vec<u8> {
    (1..=n_check)
        .map(|j| {
            block.iter().enumerate().fold(0, |acc, (i, &b)| {
                acc ^ mul(b, alpha(power_of(i, block.len(), n_check) * j))
            })
        })
        .collect()
}

/// Korrigiert `block` (Daten und Prüfbyte, verkürzt) an Ort und Stelle.
/// Liefert die Anzahl korrigierter Byte oder `None`, wenn mehr als
/// `n_check`/2 Byte falsch sind (dann bleibt `block` unverändert).
pub(crate) fn decode(block: &mut [u8], n_check: usize) -> Option<usize> {
    let len = block.len();
    if len <= n_check || len > N {
        return None;
    }
    let syn = syndromes(block, n_check);
    if syn.iter().all(|&s| s == 0) {
        return Some(0);
    }
    // Berlekamp-Massey: Fehlerort-Polynom Λ, niedrigste Potenz zuerst
    let mut lambda = vec![0u8; n_check + 1];
    let mut prev = vec![0u8; n_check + 1];
    lambda[0] = 1;
    prev[0] = 1;
    let (mut errs, mut shift, mut prev_d) = (0usize, 1usize, 1u8);
    for n in 0..n_check {
        let d = (1..=errs).fold(syn[n], |acc, i| acc ^ mul(lambda[i], syn[n - i]));
        if d == 0 {
            shift += 1;
            continue;
        }
        let old = lambda.clone();
        let f = div(d, prev_d);
        for i in shift..=n_check {
            lambda[i] ^= mul(f, prev[i - shift]);
        }
        if 2 * errs <= n {
            errs = n + 1 - errs;
            prev = old;
            prev_d = d;
            shift = 1;
        } else {
            shift += 1;
        }
    }
    if errs > n_check / 2 || lambda[errs] == 0 || lambda[errs + 1..].iter().any(|&c| c != 0) {
        return None;
    }
    // Fehlerwert-Polynom Ω = S·Λ mod xⁿ
    let omega: Vec<u8> = (0..n_check)
        .map(|k| (0..=k.min(errs)).fold(0, |acc, i| acc ^ mul(lambda[i], syn[k - i])))
        .collect();
    // Nur gesendete Byte kommen als Fehlerort in Frage; liegt eine Nullstelle
    // in der Verkürzung, fehlt sie hier und der Block gilt als unlesbar.
    let mut fixes = Vec::with_capacity(errs);
    for i in 0..len {
        let x_inv = alpha(N - power_of(i, len, n_check) % N);
        if eval(&lambda, x_inv) != 0 {
            continue;
        }
        // Formale Ableitung: nur ungerade Potenzen bleiben
        let deriv = (1..=errs)
            .step_by(2)
            .fold(0, |acc, k| acc ^ mul(lambda[k], pow(x_inv, k - 1)));
        if deriv == 0 {
            return None;
        }
        // Erste Nullstelle α¹: Fehlerwert = Ω(X⁻¹) / Λ'(X⁻¹)
        fixes.push((i, div(eval(&omega, x_inv), deriv)));
    }
    if fixes.len() != errs {
        return None;
    }
    for &(i, v) in &fixes {
        block[i] ^= v;
    }
    if syndromes(block, n_check).iter().any(|&s| s != 0) {
        for &(i, v) in &fixes {
            block[i] ^= v;
        }
        return None;
    }
    Some(errs)
}

fn pow(x: u8, e: usize) -> u8 {
    if e == 0 {
        1
    } else if x == 0 {
        0
    } else {
        alpha(usize::from(GF.log[usize::from(x)]) * e)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::Rng;

    /// (Datenbyte, Prüfbyte) aller FX.25-Blöcke.
    const SIZES: [(usize, usize); 11] = [
        (239, 16),
        (128, 16),
        (64, 16),
        (32, 16),
        (223, 32),
        (128, 32),
        (64, 32),
        (32, 32),
        (191, 64),
        (128, 64),
        (64, 64),
    ];

    fn block(rng: &mut Rng, k: usize, n: usize) -> Vec<u8> {
        let mut b: Vec<u8> = (0..k).map(|_| rng.next_u64() as u8).collect();
        let check = encode(&b, n);
        b.extend(check);
        b
    }

    /// Kippt `count` verschiedene Byte.
    fn damage(rng: &mut Rng, b: &mut [u8], count: usize) {
        let mut hit = vec![false; b.len()];
        let mut left = count;
        while left > 0 {
            let i = rng.next_u64() as usize % b.len();
            if !hit[i] {
                hit[i] = true;
                b[i] ^= 1 + (rng.next_u64() % 255) as u8;
                left -= 1;
            }
        }
    }

    /// Multiplikation ohne Tabellen (Schieben und Reduzieren mit 0x11D).
    fn slow_mul(mut a: u8, mut b: u8) -> u8 {
        let mut r = 0;
        while b != 0 {
            if b & 1 != 0 {
                r ^= a;
            }
            a = (a << 1) ^ if a & 0x80 != 0 { 0x1D } else { 0 };
            b >>= 1;
        }
        r
    }

    /// Unabhängig von `syndromes`: Das volle Codewort (Daten, Nullen,
    /// Prüfbyte) verschwindet an α¹ … αⁿ und nicht an αⁿ⁺¹.
    #[test]
    fn codeword_has_the_defined_roots() {
        let mut rng = Rng::new(1);
        for (k, n) in SIZES {
            let b = block(&mut rng, k, n);
            let mut full = b[..k].to_vec();
            full.resize(N - n, 0);
            full.extend(&b[k..]);
            let value = |x: u8| full.iter().fold(0u8, |acc, &c| slow_mul(acc, x) ^ c);
            let mut x = 1u8;
            for i in 1..=n {
                x = slow_mul(x, 2);
                assert_eq!(value(x), 0, "({k},{n}) Nullstelle {i}");
            }
            assert_ne!(value(slow_mul(x, 2)), 0, "({k},{n})");
        }
    }

    #[test]
    fn corrects_up_to_half_the_check_bytes() {
        let mut rng = Rng::new(2);
        for (k, n) in SIZES {
            for errs in 0..=n / 2 {
                let good = block(&mut rng, k, n);
                let mut b = good.clone();
                damage(&mut rng, &mut b, errs);
                assert_eq!(decode(&mut b, n), Some(errs), "({k},{n}) {errs} Fehler");
                assert_eq!(b, good);
            }
        }
    }

    /// Über der Grenze: nie der Anschein eines Erfolgs mit ungültigem Block;
    /// ein abgelehnter Block bleibt unverändert.
    #[test]
    fn too_many_errors_do_not_pass_silently() {
        let mut rng = Rng::new(3);
        let mut rejected = 0;
        for round in 0..400 {
            let (k, n) = SIZES[round % SIZES.len()];
            let mut b = block(&mut rng, k, n);
            damage(&mut rng, &mut b, n / 2 + 1 + round % 5);
            let before = b.clone();
            match decode(&mut b, n) {
                None => {
                    assert_eq!(b, before);
                    rejected += 1;
                }
                Some(_) => assert!(syndromes(&b, n).iter().all(|&s| s == 0)),
            }
        }
        assert!(rejected >= 395, "nur {rejected} von 400 abgelehnt");
    }

    #[test]
    fn nonsense_lengths_are_rejected() {
        assert_eq!(decode(&mut [0; 16], 16), None);
        assert_eq!(decode(&mut [0; 256], 16), None);
    }
}
