//! Gemeinsame Schalter der Beispiele für die Modem-Kennwerte.
//!
//! `--afsk <baud>` (Vorgabe 1200), `--mid <hz>` (1700), `--shift <hz>` (1000),
//! `--fsk <baud>`, `--scrambler` (G3RUH, nur mit `--fsk`).

use hamterm_modem::{ModemMode, ModemParams};

/// Liest die Modem-Schalter aus `args`; übrige Argumente bleiben in `rest`.
pub fn modem_params(args: Vec<String>, rest: &mut Vec<String>) -> Result<ModemParams, String> {
    let mut baud = 1200u32;
    let (mut mid, mut shift) = (1700u32, 1000u32);
    let mut fsk = false;
    let mut scrambler = false;
    let mut it = args.into_iter();
    while let Some(a) = it.next() {
        let mut num = |name: &str| -> Result<u32, String> {
            it.next()
                .and_then(|v| v.parse().ok())
                .ok_or_else(|| format!("{name} braucht eine Zahl"))
        };
        match a.as_str() {
            "--afsk" => {
                baud = num("--afsk")?;
                fsk = false;
            }
            "--fsk" => {
                baud = num("--fsk")?;
                fsk = true;
            }
            "--mid" => mid = num("--mid")?,
            "--shift" => shift = num("--shift")?,
            "--scrambler" => scrambler = true,
            _ => rest.push(a),
        }
    }
    let mode = if fsk {
        ModemMode::Fsk { scrambler }
    } else {
        ModemMode::Afsk {
            mid_hz: mid,
            shift_hz: shift,
        }
    };
    Ok(ModemParams { mode, baud })
}

/// Holt `--<name> <zahl>` aus `rest` (Vorgabe `default`).
#[allow(dead_code)] // nicht jedes Beispiel braucht es
pub fn take_num(rest: &mut Vec<String>, name: &str, default: f64) -> Result<f64, String> {
    match rest.iter().position(|a| a == name) {
        None => Ok(default),
        Some(i) => {
            let v = rest
                .get(i + 1)
                .and_then(|v| v.parse().ok())
                .ok_or_else(|| format!("{name} braucht eine Zahl"))?;
            rest.drain(i..i + 2);
            Ok(v)
        }
    }
}
