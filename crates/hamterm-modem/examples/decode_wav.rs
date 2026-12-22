//! Dekodiert Rahmen aus einer WAV-Datei (PCM 16 Bit, Mono/Stereo links).
//!
//! `cargo run -p hamterm-modem --example decode_wav -- <datei.wav> [Schalter]`
//!
//! Schalter: `--afsk <baud>` (Vorgabe 1200), `--mid <hz>`, `--shift <hz>`,
//! `--fsk <baud>`, `--scrambler` (G3RUH), z. B. `--fsk 9600 --scrambler`.
//!
//! Je Rahmen eine Zeile `qualität  hex`, am Ende die Anzahl – zum Vergleich mit
//! afskmodem oder Direwolf an derselben Aufnahme.

#[path = "common/args.rs"]
mod args;

use hamterm_modem::{new_modem, wav};
use std::path::PathBuf;
use std::process::ExitCode;

fn main() -> ExitCode {
    let mut rest = Vec::new();
    let params = match args::modem_params(std::env::args().skip(1).collect(), &mut rest) {
        Ok(p) => p,
        Err(e) => {
            eprintln!("{e}");
            return ExitCode::from(2);
        }
    };
    let [path] = rest.as_slice() else {
        eprintln!("Aufruf: decode_wav <datei.wav> [--afsk|--fsk <baud>] [--mid <hz>] [--shift <hz>] [--scrambler]");
        return ExitCode::from(2);
    };
    let path = PathBuf::from(path);
    let (rate, samples) = match wav::read_mono(&path) {
        Ok(v) => v,
        Err(e) => {
            eprintln!("{}: {e}", path.display());
            return ExitCode::FAILURE;
        }
    };
    let (_, mut rx) = new_modem(params, rate, 0.5);
    let mut frames = Vec::new();
    let mut count = 0usize;
    // In Blöcken wie von einer Soundkarte (etwa 20 ms)
    for chunk in samples.chunks((rate as usize / 50).max(1)) {
        rx.process(chunk, &mut frames);
        for f in frames.drain(..) {
            let hex: String = f.data.iter().map(|b| format!("{b:02x}")).collect();
            println!("{:3}  {hex}", f.quality);
            count += 1;
        }
    }
    let fx25 = rx.fx25_stats();
    println!(
        "{count} Rahmen, davon mit FX.25 {} (gerettet {})",
        fx25.frames, fx25.rescued
    );
    ExitCode::SUCCESS
}
