//! `hamterm-sim --call OE0SIM-8 --local 47100 --remote 127.0.0.1:47101 [--loss 10]`

use hamterm_sim::{run, SimConfig};

const USAGE: &str =
    "Aufruf: hamterm-sim --call OE0SIM-8 --local 47100 --remote 127.0.0.1:47101 [--loss 10]";

fn parse(args: &[String]) -> Result<SimConfig, String> {
    let (mut call, mut local, mut remote, mut loss) = (None, None, None, 0u8);
    if args.iter().any(|a| a == "--help" || a == "-h") {
        println!("{USAGE}");
        std::process::exit(0);
    }
    let mut it = args.iter();
    while let Some(a) = it.next() {
        let v = it.next().ok_or(format!("Wert für {a} fehlt"))?;
        match a.as_str() {
            "--call" => call = Some(v.clone()),
            "--local" => local = Some(v.parse::<u16>().map_err(|e| format!("--local: {e}"))?),
            "--remote" => remote = Some(v.clone()),
            "--loss" => {
                loss = v.parse::<u8>().map_err(|e| format!("--loss: {e}"))?;
                if loss > 100 {
                    return Err("--loss muss zwischen 0 und 100 liegen".into());
                }
            }
            _ => return Err(format!("Unbekannte Option {a}")),
        }
    }
    let remote = remote.ok_or("--remote fehlt")?;
    let (host, port) = remote
        .rsplit_once(':')
        .ok_or("--remote erwartet HOST:PORT")?;
    Ok(SimConfig {
        call: call.ok_or("--call fehlt")?,
        local_port: local.ok_or("--local fehlt")?,
        remote_host: host.to_string(),
        remote_port: port.parse().map_err(|e| format!("--remote: {e}"))?,
        loss_percent: loss,
        seed: None,
    })
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let cfg = match parse(&args) {
        Ok(c) => c,
        Err(e) => {
            eprintln!("{e}\n{USAGE}");
            std::process::exit(2);
        }
    };
    match run(cfg) {
        Ok(_sim) => loop {
            std::thread::park();
        },
        Err(e) => {
            eprintln!("{e}");
            std::process::exit(1);
        }
    }
}
