//! Wahl der eigenen SSID für eine neue Verbindung.

use hamterm_ax25::Callsign;
use hamterm_transport::PortId;

/// Wählt das eigene Rufzeichen für eine ausgehende Verbindung aus dem Pool
/// einer SSID-Unterkonfiguration. `call.ssid` wird ignoriert. Der Pool darf
/// unsortiert sein; es wird nie eine SSID außerhalb des Pools gewählt.
///
/// Die niedrigste SSID gilt zuerst. Ist sie mit derselben Gegenstelle schon
/// belegt und `auto` an, kommt die nächste freie SSID des Pools (Rückgabe
/// `true`). Ohne `auto` bleibt es bei der niedrigsten (der Aufrufer meldet die
/// Doppelverbindung selbst). `Err(String::new())` heißt: Pool leer oder
/// erschöpft; den Meldungstext setzt der Aufrufer (mit `profile_label`).
pub fn choose_in_pool(
    call: &Callsign,
    pool: &[u8],
    remote: &Callsign,
    active: &[(Callsign, Callsign, PortId)],
    auto: bool,
) -> Result<(Callsign, bool), String> {
    let mut sorted: Vec<u8> = pool.to_vec();
    sorted.sort_unstable();
    sorted.dedup();
    let with = |ssid: u8| Callsign {
        call: call.call.clone(),
        ssid,
    };
    let used = |ssid: u8| {
        active
            .iter()
            .any(|(l, r, _)| l.call == call.call && l.ssid == ssid && r == remote)
    };
    let Some(&lowest) = sorted.first() else {
        return Err(String::new());
    };
    if !auto || !used(lowest) {
        return Ok((with(lowest), false));
    }
    sorted
        .iter()
        .copied()
        .find(|s| !used(*s))
        .map(|s| (with(s), true))
        .ok_or_else(String::new)
}

#[cfg(test)]
mod tests {
    use super::*;

    const P1: PortId = PortId(1);
    const P2: PortId = PortId(2);

    fn cs(s: &str) -> Callsign {
        Callsign::parse(s).unwrap()
    }

    fn pool_active(pairs: &[(&str, &str)]) -> Vec<(Callsign, Callsign, PortId)> {
        pairs.iter().map(|(l, r)| (cs(l), cs(r), P1)).collect()
    }

    #[test]
    fn pool_lowest_first() {
        let r = choose_in_pool(&cs("OE2WAO"), &[0, 1, 2, 3, 4], &cs("OE5DXL"), &[], true);
        assert_eq!(r, Ok((cs("OE2WAO"), false)));
    }

    #[test]
    fn pool_second_connection_next_free() {
        let a = pool_active(&[("OE2WAO", "OE5DXL")]);
        let r = choose_in_pool(&cs("OE2WAO"), &[0, 1, 2, 3, 4], &cs("OE5DXL"), &a, true);
        assert_eq!(r, Ok((cs("OE2WAO-1"), true)));
    }

    #[test]
    fn pool_never_leaves_pool() {
        let a = pool_active(&[("OE2WAO-5", "OE5DXL"), ("OE2WAO-6", "OE5DXL")]);
        let r = choose_in_pool(&cs("OE2WAO"), &[5, 6], &cs("OE5DXL"), &a, true);
        assert_eq!(r, Err(String::new()));
    }

    #[test]
    fn pool_other_remote_reuses_lowest() {
        let a = pool_active(&[("OE2WAO", "OE5DXL")]);
        let r = choose_in_pool(&cs("OE2WAO"), &[0, 1, 2, 3, 4], &cs("OE1ABC"), &a, true);
        assert_eq!(r, Ok((cs("OE2WAO"), false)));
    }

    #[test]
    fn pool_unsorted_input() {
        let r = choose_in_pool(&cs("OE2WAO-9"), &[4, 2, 3], &cs("OE5DXL"), &[], true);
        assert_eq!(r, Ok((cs("OE2WAO-2"), false)));
    }

    #[test]
    fn pool_without_auto_keeps_lowest_even_if_used() {
        let a = pool_active(&[("OE2WAO-2", "OE5DXL")]);
        let r = choose_in_pool(&cs("OE2WAO"), &[2, 3], &cs("OE5DXL"), &a, false);
        assert_eq!(r, Ok((cs("OE2WAO-2"), false)));
    }

    #[test]
    fn pool_other_port_counts_too() {
        // Dieselbe Gegenstelle auf einem anderen Port: trotzdem nächste SSID
        // (sonst zwei Verbindungen OE2WAO > OE5DXL gleichzeitig).
        let a = [(cs("OE2WAO"), cs("OE5DXL"), P2)];
        let r = choose_in_pool(&cs("OE2WAO"), &[0, 1], &cs("OE5DXL"), &a, true);
        assert_eq!(r, Ok((cs("OE2WAO-1"), true)));
    }

    #[test]
    fn pool_empty_is_error() {
        let r = choose_in_pool(&cs("OE2WAO"), &[], &cs("OE5DXL"), &[], true);
        assert_eq!(r, Err(String::new()));
    }
}
