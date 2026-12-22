//! Schreibt eine WAV-Datei (PCM 16 Bit, Mono) mit 20 Testrahmen, je Rahmen ein
//! Sendedurchgang mit 100 ms TXDelay, dazwischen 200 ms Stille.
//!
//! `cargo run -p hamterm-modem --example encode_wav -- <datei.wav> [Schalter]`
//!
//! Schalter: `--rate <hz>` (Vorgabe 48000), `--level <0..1>` (0,5),
//! `--afsk <baud>` (1200), `--mid <hz>`, `--shift <hz>`, `--fsk <baud>`,
//! `--scrambler` (G3RUH), z. B. `--fsk 9600 --scrambler`,
//! `--fx25 <16|32|64>` (Fehlerkorrektur).
//!
//! Gibt die Rahmen wie `decode_wav` aus (`hex` je Zeile), zum Vergleich.

#[path = "common/args.rs"]
mod args;

use hamterm_modem::{new_modem, wav};
use std::path::PathBuf;
use std::process::ExitCode;

const FRAMES: usize = 20;

/// Rahmen `n`: 16 bis 200 Byte, Inhalt aus einem einfachen Zähler.
fn frame(n: usize) -> Vec<u8> {
    let mut x = 0x1234_5678u32.wrapping_mul(n as u32 + 1) | 1;
    let len = 16 + (n * 37) % 185;
    (0..len)
        .map(|_| {
            x ^= x << 13;
            x ^= x >> 17;
            x ^= x << 5;
            x as u8
        })
        .collect()
}

fn main() -> ExitCode {
    let mut rest = Vec::new();
    let parsed = args::modem_params(std::env::args().skip(1).collect(), &mut rest).and_then(|p| {
        let rate = args::take_num(&mut rest, "--rate", 48_000.0)?;
        let level = args::take_num(&mut rest, "--level", 0.5)?;
        let fx25 = args::take_num(&mut rest, "--fx25", 0.0)?;
        Ok((p, rate as u32, level as f32, fx25 as u8))
    });
    let (params, rate, level, fx25) = match parsed {
        Ok(v) => v,
        Err(e) => {
            eprintln!("{e}");
            return ExitCode::from(2);
        }
    };
    let [path] = rest.as_slice() else {
        eprintln!("Aufruf: encode_wav <datei.wav> [--rate <hz>] [--level <0..1>] [--afsk|--fsk <baud>] [--mid <hz>] [--shift <hz>] [--scrambler] [--fx25 <16|32|64>]");
        return ExitCode::from(2);
    };
    let (mut tx, _) = new_modem(params, rate, level);
    tx.set_fx25(fx25);
    let gap = vec![0.0f32; rate as usize / 5];
    let mut samples = gap.clone();
    for n in 0..FRAMES {
        let f = frame(n);
        let hex: String = f.iter().map(|b| format!("{b:02x}")).collect();
        println!("{hex}");
        samples.extend(tx.modulate(&[f], 100, 10));
        samples.extend(&gap);
    }
    let path = PathBuf::from(path);
    if let Err(e) = wav::write_mono_i16(&path, rate, &samples) {
        eprintln!("{}: {e}", path.display());
        return ExitCode::FAILURE;
    }
    println!("{FRAMES} Rahmen");
    ExitCode::SUCCESS
}
