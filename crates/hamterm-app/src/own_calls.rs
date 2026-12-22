//! Eigene Rufzeichen mit SSID-Unterkonfigurationen (`[[calls]]`,
//! `[[calls.profiles]]`) und die Übernahme der alten Einstellungen
//! (`[station]` mit einem Rufzeichen, `incoming.reach`).

use std::collections::{BTreeSet, HashSet};

use hamterm_ax25::Callsign;
use hamterm_transport::PortId;
use serde::{Deserialize, Serialize};

use crate::settings::{MailSettings, PortSettings, Settings, WinlinkSettings};

/// Kennung einer SSID-Unterkonfiguration, eindeutig über alle Rufzeichen.
pub type ProfileId = u32;

/// Höchste SSID.
const SSID_MAX: u8 = 15;

/// Ein eigenes Rufzeichen (Grundrufzeichen ohne SSID) mit seinen Angaben
/// und SSID-Unterkonfigurationen.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct CallSettings {
    pub call: String,
    pub name: String,
    pub locator: String,
    pub qth: String,
    pub email: String,
    pub website: String,
    pub note: String,
    /// Verbindungen dieses Rufzeichens nicht ins Logbuch eintragen.
    pub no_log: bool,
    pub profiles: Vec<SsidProfile>,
    /// Mail-Einstellungen dieses Rufzeichens (Abschnitt `[calls.mail]`).
    pub mail: MailSettings,
    /// Winlink-Konto dieses Rufzeichens (Abschnitt `[calls.winlink]`).
    pub winlink: WinlinkSettings,
}

/// SSID-Unterkonfiguration: ein Pool von SSIDs auf bestimmten Ports.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct SsidProfile {
    pub id: ProfileId,
    /// Bezeichnung (optional), z. B. „HAMNET“.
    pub label: String,
    /// SSIDs 0–15, mindestens eine.
    pub ssids: Vec<u8>,
    /// Port-Kennungen, auf denen die Unterkonfiguration gilt.
    pub ports: Vec<u32>,
}

impl SsidProfile {
    /// Niedrigste SSID des Pools (für ausgehende Verbindungen).
    pub fn lowest(&self) -> Option<u8> {
        self.ssids.iter().copied().min()
    }

    /// Gilt die Unterkonfiguration auf `port`?
    pub fn has_port(&self, port: PortId) -> bool {
        self.ports.contains(&port.0)
    }

    /// Kurzform des Pools: zusammenhängende Läufe mit Bindestrich, sonst
    /// Komma („0–4, 7“).
    pub fn pool_text(&self) -> String {
        let set: BTreeSet<u8> = self.ssids.iter().copied().collect();
        let mut parts = Vec::new();
        let mut it = set.into_iter().peekable();
        while let Some(start) = it.next() {
            let mut end = start;
            while it.peek() == Some(&(end + 1)) {
                end += 1;
                it.next();
            }
            parts.push(if end == start {
                start.to_string()
            } else {
                format!("{start}–{end}")
            });
        }
        parts.join(", ")
    }
}

/// Anzeige einer Unterkonfiguration: `OE2WAO (0–4)` bzw. `OE2WAO (0–4) · HAMNET`.
pub fn profile_label(entry: &CallSettings, p: &SsidProfile) -> String {
    let base = format!("{} ({})", entry.call.trim(), p.pool_text());
    let label = p.label.trim();
    if label.is_empty() {
        base
    } else {
        format!("{base} · {label}")
    }
}

/// Ergebnis der Eingangsprüfung eines Frames an `dest` auf einem Port.
#[derive(Debug)]
pub enum IncomingMatch<'a> {
    /// Rufzeichen eingetragen, SSID im Pool, Port freigegeben.
    Ours {
        entry: &'a CallSettings,
        profile: &'a SsidProfile,
    },
    /// Kein eigenes Rufzeichen.
    NotOurs,
    /// Eigenes Rufzeichen, aber die SSID liegt in keinem Pool.
    SsidNotSet,
    /// SSID eingerichtet, aber nicht auf diesem Port.
    PortNotAllowed,
}

/// Grundrufzeichen ohne SSID, getrimmt und in Großbuchstaben.
pub(crate) fn base_call(call: &str) -> String {
    call.trim()
        .split('-')
        .next()
        .unwrap_or("")
        .trim()
        .to_ascii_uppercase()
}

impl Settings {
    /// Eintrag zu `call` (Groß/klein egal, SSID wird ignoriert).
    pub fn call_entry(&self, call: &str) -> Option<&CallSettings> {
        let base = base_call(call);
        if base.is_empty() {
            return None;
        }
        self.calls
            .iter()
            .find(|c| c.call.trim().eq_ignore_ascii_case(&base))
    }

    /// Unterkonfiguration mit Kennung `id` und ihr Rufzeichen.
    pub fn profile(&self, id: ProfileId) -> Option<(&CallSettings, &SsidProfile)> {
        self.calls
            .iter()
            .flat_map(|c| c.profiles.iter().map(move |p| (c, p)))
            .find(|(_, p)| p.id == id)
    }

    /// Standard-Unterkonfiguration; fehlt sie, die erste vorhandene.
    pub fn default_profile(&self) -> Option<(&CallSettings, &SsidProfile)> {
        self.profile(self.station.default_profile).or_else(|| {
            self.calls
                .iter()
                .flat_map(|c| c.profiles.iter().map(move |p| (c, p)))
                .next()
        })
    }

    /// Standard-Rufzeichen (das der Standard-Unterkonfiguration, sonst das erste).
    pub fn default_call(&self) -> Option<&str> {
        self.default_profile()
            .map(|(c, _)| c)
            .or_else(|| self.calls.first())
            .map(|c| c.call.as_str())
    }

    /// Gehört ein Frame an `dest` auf `port` zu uns?
    pub fn match_incoming(&self, dest: &Callsign, port: PortId) -> IncomingMatch<'_> {
        let Some(entry) = self.call_entry(&dest.call) else {
            return IncomingMatch::NotOurs;
        };
        let mut ssid_found = false;
        for p in &entry.profiles {
            if p.ssids.contains(&dest.ssid) {
                ssid_found = true;
                if p.has_port(port) {
                    return IncomingMatch::Ours { entry, profile: p };
                }
            }
        }
        if ssid_found {
            IncomingMatch::PortNotAllowed
        } else {
            IncomingMatch::SsidNotSet
        }
    }

    /// Ist `call` (mit oder ohne SSID) über eine Unterkonfiguration auf `port` freigegeben?
    pub fn call_allowed_on_port(&self, call: &str, port: PortId) -> bool {
        self.call_entry(call)
            .is_some_and(|e| e.profiles.iter().any(|p| p.has_port(port)))
    }

    /// Mail-Einstellungen von `call` (SSID und Groß/klein egal).
    pub fn mail_of(&self, call: &str) -> Option<&MailSettings> {
        self.call_entry(call).map(|c| &c.mail)
    }

    /// Wie [`Settings::mail_of`], veränderbar.
    pub fn mail_of_mut(&mut self, call: &str) -> Option<&mut MailSettings> {
        let base = base_call(call);
        if base.is_empty() {
            return None;
        }
        self.calls
            .iter_mut()
            .find(|c| c.call.trim().eq_ignore_ascii_case(&base))
            .map(|c| &mut c.mail)
    }

    /// Vorläufig: Mail-Einstellungen des Standard-Rufzeichens; ohne
    /// Rufzeichen die Voreinstellungen.
    pub fn default_call_mail(&self) -> &MailSettings {
        static EMPTY: std::sync::OnceLock<MailSettings> = std::sync::OnceLock::new();
        self.default_call()
            .and_then(|c| self.mail_of(c))
            .unwrap_or_else(|| EMPTY.get_or_init(MailSettings::default))
    }

    /// Rufzeichen, bei denen ein Mail-Zugang eingetragen ist (Host oder Funk).
    pub fn mail_calls(&self) -> Vec<&CallSettings> {
        self.calls
            .iter()
            .filter(|c| c.mail.any_configured())
            .collect()
    }

    /// Rufzeichen, an das beim Laden ein altes oberstes `[mail]` ging; bleibt
    /// gespeichert, bis die alten Mail-Zeilen zugeordnet sind.
    pub fn mail_migration_target(&self) -> Option<String> {
        self.pending_mail_owner
            .as_deref()
            .map(base_call)
            .filter(|c| !c.is_empty())
    }

    /// Unterkonfiguration von `call`, die auf `port` gilt: die
    /// Standard-Unterkonfiguration geht vor, sonst die mit der kleinsten
    /// Kennung.
    pub fn mail_profile_for_port(&self, call: &str, port: PortId) -> Result<ProfileId, String> {
        let on_port = |p: &&SsidProfile| p.has_port(port);
        self.call_entry(call)
            .and_then(|e| {
                e.profiles
                    .iter()
                    .filter(on_port)
                    .find(|p| p.id == self.station.default_profile)
                    .or_else(|| e.profiles.iter().filter(on_port).min_by_key(|p| p.id))
            })
            .map(|p| p.id)
            .ok_or_else(|| {
                let name = self
                    .ports
                    .iter()
                    .find(|p| p.id == port)
                    .map_or_else(|| port.0.to_string(), |p| p.name.clone());
                let call = self
                    .call_entry(call)
                    .map_or_else(|| call.trim().to_string(), |e| e.call.clone());
                format!(
                    "Rufzeichen {call} ist auf Port {name} keiner SSID-Unterkonfiguration zugeordnet (Optionen › Station › Rufzeichen)"
                )
            })
    }

    /// Ein einziges Rufzeichen einrichten, genau wie die Übernahme aus einer
    /// alten Station mit „Erreichbar unter: alle“ und den aktuellen Ports
    /// (für Tests und den Simulator).
    pub fn set_single_call(&mut self, call: &str, ssid: u8) {
        let call = base_call(call);
        let ports: Vec<u32> = self.ports.iter().map(|p| p.id.0).collect();
        let reach: BTreeSet<u8> = (0..=SSID_MAX).collect();
        self.calls = vec![CallSettings {
            call,
            profiles: legacy_profiles(ssid, &reach, &ports),
            ..CallSettings::default()
        }];
        self.station.default_profile = 1;
        let _ = self.adopt_pending_mail();
    }

    /// Für Engine-Tests, deren Ports nur in der Engine stehen: wie
    /// [`Settings::set_single_call`], alle Unterkonfigurationen zusätzlich auf `port`.
    #[cfg(test)]
    pub(crate) fn set_single_call_on(&mut self, call: &str, ssid: u8, port: PortId) {
        self.set_single_call(call, ssid);
        for p in &mut self.calls[0].profiles {
            if !p.ports.contains(&port.0) {
                p.ports.push(port.0);
            }
        }
    }

    /// Entfernt aus allen Unterkonfigurationen Port-Kennungen, die es in
    /// `ports` nicht gibt (z. B. nach dem Löschen eines Ports). Liefert, ob
    /// etwas entfernt wurde.
    pub fn drop_unknown_profile_ports(&mut self) -> bool {
        let port_ids: HashSet<u32> = self.ports.iter().map(|p| p.id.0).collect();
        let mut changed = false;
        for p in self.calls.iter_mut().flat_map(|c| c.profiles.iter_mut()) {
            let before = p.ports.len();
            p.ports.retain(|id| port_ids.contains(id));
            changed |= p.ports.len() != before;
        }
        changed
    }

    /// Übernimmt ein aufgehobenes altes `[mail]` (es gab beim Laden noch kein
    /// Rufzeichen) beim Standard-Rufzeichen, sobald eines existiert.
    /// Hat das Ziel schon eigene (nicht voreingestellte) Mail-Einstellungen,
    /// bleiben sie; das aufgehobene Mail entfällt dann mit einem Hinweis.
    pub fn adopt_pending_mail(&mut self) -> Option<String> {
        self.pending_mail.as_ref()?;
        let call = self.default_call().map(str::to_string)?;
        let m = self.pending_mail.take()?;
        let e = self.mail_of_mut(&call)?;
        if *e == MailSettings::default() {
            *e = m;
            None
        } else {
            Some(format!(
                "Altes Mail aus der Einstellungsdatei verworfen: {call} hat schon eigene Mail-Einstellungen"
            ))
        }
    }

    /// Repariert Rufzeichen und Unterkonfigurationen; je Reparatur ein Hinweis.
    pub(crate) fn sanitize_calls(&mut self) -> Vec<String> {
        let mut notes = Vec::new();
        // Von Hand bearbeitete Datei: ungültige oder doppelte Rufzeichen
        // entfallen (sonst ließe sich nichts mehr speichern).
        let mut seen_calls = HashSet::new();
        self.calls.retain_mut(|c| {
            let raw = c.call.trim().to_string();
            match Callsign::parse(&raw) {
                Ok(parsed) if !raw.contains('-') => {
                    if !seen_calls.insert(parsed.call.clone()) {
                        notes.push(format!(
                            "Rufzeichen {} doppelt, zweiter Eintrag entfernt",
                            parsed.call
                        ));
                        return false;
                    }
                    c.call = parsed.call;
                    true
                }
                _ => {
                    notes.push(format!("Rufzeichen „{raw}“ ungültig, Eintrag entfernt"));
                    false
                }
            }
        });
        let port_ids: HashSet<u32> = self.ports.iter().map(|p| p.id.0).collect();
        let mut used_ids = HashSet::new();
        let all_ids: HashSet<ProfileId> = self
            .calls
            .iter()
            .flat_map(|c| c.profiles.iter().map(|p| p.id))
            .collect();
        for c in &mut self.calls {
            if !c.website.is_empty() {
                if let Err(e) = crate::weburl::validate_url(&c.website) {
                    notes.push(format!(
                        "Webseite von {} ungültig ({e}), Eintrag geleert",
                        c.call
                    ));
                    c.website.clear();
                }
            }
            let call = c.call.clone();
            let mut taken = HashSet::new();
            c.profiles.retain_mut(|p| {
                let before = p.ssids.len();
                p.ssids.retain(|s| *s <= SSID_MAX);
                if p.ssids.len() != before {
                    notes.push(format!(
                        "Ungültige SSID (0 bis 15) aus Unterkonfiguration {} von {call} entfernt",
                        p.id
                    ));
                }
                let before = p.ssids.len();
                p.ssids.retain(|s| taken.insert(*s));
                if p.ssids.len() != before {
                    notes.push(format!(
                        "SSID mehrfach vergeben, aus Unterkonfiguration {} von {call} entfernt",
                        p.id
                    ));
                }
                let before = p.ports.len();
                p.ports.retain(|id| port_ids.contains(id));
                if p.ports.len() != before {
                    notes.push(format!(
                        "Nicht vorhandenen Port aus Unterkonfiguration {} von {call} entfernt",
                        p.id
                    ));
                }
                if p.ssids.is_empty() {
                    notes.push(format!(
                        "Unterkonfiguration {} von {call} ohne SSID entfernt",
                        p.id
                    ));
                    return false;
                }
                true
            });
            for p in &mut c.profiles {
                if !used_ids.insert(p.id) {
                    // Kleinste noch freie Kennung (überlaufsicher, auch bei Kennung MAX).
                    let Some(fresh) = (1..=ProfileId::MAX)
                        .find(|i| !all_ids.contains(i) && !used_ids.contains(i))
                    else {
                        // Nur mit 2^32 Unterkonfigurationen erreichbar.
                        continue;
                    };
                    notes.push(format!(
                        "Kennung {} der Unterkonfiguration von {call} doppelt, {fresh} verwendet",
                        p.id
                    ));
                    p.id = fresh;
                    used_ids.insert(fresh);
                }
            }
        }
        if self.profile(self.station.default_profile).is_none() {
            let first = self.default_profile().map(|(_, p)| p.id).unwrap_or(0);
            if first != 0 || self.station.default_profile != 0 {
                if first != 0 {
                    notes.push(format!(
                        "Standard-Unterkonfiguration {} fehlt, {first} verwendet",
                        self.station.default_profile
                    ));
                }
                self.station.default_profile = first;
            }
        }
        notes.extend(self.adopt_pending_mail());
        notes
    }
}

/// Prüft die eigenen Rufzeichen: gültig und eindeutig, ohne SSID; je
/// Unterkonfiguration mindestens eine SSID, SSIDs 0–15 und je Rufzeichen
/// nur einmal vergeben; Kennungen über alle Rufzeichen eindeutig.
pub fn validate_calls(calls: &[CallSettings]) -> Result<(), String> {
    let mut seen_calls = HashSet::new();
    let mut seen_ids = HashSet::new();
    for c in calls {
        let raw = c.call.trim();
        if raw.is_empty() {
            return Err("Rufzeichen fehlt".into());
        }
        if raw.contains('-') {
            return Err(format!("Rufzeichen „{raw}“ ohne SSID eintragen"));
        }
        let parsed =
            Callsign::parse(raw).map_err(|e| format!("Rufzeichen „{raw}“ ungültig: {e}"))?;
        if !seen_calls.insert(parsed.call.clone()) {
            return Err(format!("Rufzeichen {} doppelt eingetragen", parsed.call));
        }
        if !c.website.is_empty() {
            crate::weburl::validate_url(&c.website)
                .map_err(|e| format!("Webseite von {} ungültig: {e}", parsed.call))?;
        }
        let mut seen_ssids = HashSet::new();
        for p in &c.profiles {
            if !seen_ids.insert(p.id) {
                return Err(format!("Kennung {} der Unterkonfiguration doppelt", p.id));
            }
            if p.ssids.is_empty() {
                return Err(format!("Unterkonfiguration von {} ohne SSID", parsed.call));
            }
            for &s in &p.ssids {
                if s > SSID_MAX {
                    return Err(format!("SSID {s} ungültig (0 bis 15)"));
                }
                if !seen_ssids.insert(s) {
                    return Err(format!(
                        "SSID {s} bei {} in mehreren Unterkonfigurationen",
                        parsed.call
                    ));
                }
            }
        }
    }
    Ok(())
}

/// Unterkonfigurationen aus der alten Erreichbarkeit: 1 = {s ∈ reach | s ≥ ssid}
/// (Standard), 2 = {s ∈ reach | s < ssid}, nur wenn nicht leer; beide mit
/// allen Ports.
fn legacy_profiles(ssid: u8, reach: &BTreeSet<u8>, ports: &[u32]) -> Vec<SsidProfile> {
    let mk = |id, ssids: Vec<u8>| SsidProfile {
        id,
        label: String::new(),
        ssids,
        ports: ports.to_vec(),
    };
    let upper: Vec<u8> = reach.iter().copied().filter(|s| *s >= ssid).collect();
    let lower: Vec<u8> = reach.iter().copied().filter(|s| *s < ssid).collect();
    let mut out = vec![mk(1, upper)];
    if !lower.is_empty() {
        out.push(mk(2, lower));
    }
    out
}

/// Alte Felder in `[station]`, die zu `[[calls]]` gehören.
const LEGACY_STATION_KEYS: [&str; 8] = [
    "call", "ssid", "name", "locator", "qth", "email", "website", "note",
];

/// Übernimmt alte Einstellungen (ein Rufzeichen in `[station]`,
/// `incoming.reach`/`reach_ssids`) in `[[calls]]`. Greift nur, wenn
/// `station.call` gesetzt ist und `calls` fehlt. Liefert dann einen Hinweis.
/// Die alten Felder werden in jedem Fall entfernt.
pub(crate) fn migrate_legacy(v: &mut serde_json::Value) -> Option<String> {
    let station = v.get("station").and_then(|s| s.as_object()).cloned();
    let incoming = v.get("incoming").and_then(|s| s.as_object()).cloned();
    if let Some(st) = v.get_mut("station").and_then(|s| s.as_object_mut()) {
        for k in LEGACY_STATION_KEYS {
            st.remove(k);
        }
    }
    if let Some(inc) = v.get_mut("incoming").and_then(|s| s.as_object_mut()) {
        inc.remove("reach");
        inc.remove("reach_ssids");
    }
    let station = station?;
    let call = base_call(station.get("call").and_then(|c| c.as_str()).unwrap_or(""));
    if call.is_empty() || v.get("calls").is_some() {
        return None;
    }
    let text = |k: &str| {
        station
            .get(k)
            .and_then(|x| x.as_str())
            .unwrap_or("")
            .to_string()
    };
    let mut ssid = station.get("ssid").and_then(|s| s.as_u64()).unwrap_or(0);
    let mut extra = String::new();
    if ssid > u64::from(SSID_MAX) {
        extra = format!(" (SSID {ssid} ungültig, 0 verwendet)");
        ssid = 0;
    }
    let ssid = ssid as u8;
    let mode = incoming
        .as_ref()
        .and_then(|i| i.get("reach"))
        .and_then(|r| r.as_str())
        .unwrap_or("all");
    let mut reach: BTreeSet<u8> = BTreeSet::new();
    match mode {
        "own" => {
            reach.insert(ssid);
        }
        "list" => {
            reach.insert(ssid);
            let list = incoming
                .as_ref()
                .and_then(|i| i.get("reach_ssids"))
                .and_then(|r| r.as_array())
                .cloned()
                .unwrap_or_default();
            reach.extend(
                list.iter()
                    .filter_map(|x| x.as_u64())
                    .filter(|x| *x <= u64::from(SSID_MAX))
                    .map(|x| x as u8),
            );
        }
        _ => reach.extend(0..=SSID_MAX),
    }
    let ports: Vec<u32> = v
        .get("ports")
        .and_then(|p| p.as_array())
        .map(|a| {
            a.iter()
                .filter_map(|p| PortSettings::deserialize(p).ok())
                .map(|p| p.id.0)
                .collect()
        })
        .unwrap_or_default();
    let entry = CallSettings {
        call: call.clone(),
        name: text("name"),
        locator: text("locator"),
        qth: text("qth"),
        email: text("email"),
        website: text("website"),
        note: text("note"),
        no_log: false,
        profiles: legacy_profiles(ssid, &reach, &ports),
        mail: MailSettings::default(),
        winlink: WinlinkSettings::default(),
    };
    let pools: Vec<String> = entry
        .profiles
        .iter()
        .map(|p| format!("({})", p.pool_text()))
        .collect();
    let obj = v.as_object_mut()?;
    obj.insert("calls".into(), serde_json::json!([entry]));
    let st = obj
        .entry("station")
        .or_insert_with(|| serde_json::json!({}));
    if let Some(st) = st.as_object_mut() {
        st.insert("default_profile".into(), serde_json::json!(1));
    }
    Some(format!(
        "Rufzeichen {call} in die neue Form übernommen: Unterkonfigurationen {}{extra}",
        pools.join(" und ")
    ))
}

/// Hebt ein altes oberstes `[mail]` (Stand vor Mail je Rufzeichen) auf das
/// Rufzeichen `mail.call`, sonst auf das Standard-Rufzeichen. Gibt es noch kein
/// Rufzeichen, bleibt der Inhalt als `pending_mail` erhalten. Das alte Feld
/// `mail.call` entfällt. Liefert das Rufzeichen, wenn Inhalt
/// zugeordnet wurde; Hinweise kommen in `notes`.
/// Muss nach [`migrate_legacy`] laufen.
pub(crate) fn migrate_legacy_mail(
    v: &mut serde_json::Value,
    notes: &mut Vec<String>,
) -> Option<String> {
    let obj = v.as_object_mut()?;
    let mut mail = obj.remove("mail")?;
    let wanted = mail
        .as_object_mut()
        .and_then(|m| m.remove("call"))
        .and_then(|c| c.as_str().map(base_call))
        .unwrap_or_default();
    let content = MailSettings::deserialize(&mail);
    if let Err(e) = &content {
        notes.push(format!("Altes [mail] nicht lesbar, verworfen: {e}"));
    }
    let used = content.is_ok_and(|m| m != MailSettings::default());
    let default_profile = obj
        .get("station")
        .and_then(|s| s.get("default_profile"))
        .and_then(|d| d.as_u64())
        .unwrap_or(0);
    let calls = obj.get("calls").and_then(|c| c.as_array()).cloned();
    let Some(calls) = calls.filter(|c| !c.is_empty()) else {
        if used {
            obj.insert("pending_mail".into(), mail);
        }
        return None;
    };
    let name_of =
        |c: &serde_json::Value| base_call(c.get("call").and_then(|x| x.as_str()).unwrap_or(""));
    let target = calls
        .iter()
        .map(name_of)
        .find(|n| !wanted.is_empty() && *n == wanted)
        .or_else(|| {
            calls
                .iter()
                .find(|c| {
                    c.get("profiles")
                        .and_then(|p| p.as_array())
                        .is_some_and(|p| {
                            p.iter().any(|p| {
                                p.get("id").and_then(|i| i.as_u64()) == Some(default_profile)
                            })
                        })
                })
                .map(name_of)
        })
        .or_else(|| calls.first().map(name_of))?;
    if !used {
        return None;
    }
    let entry = obj
        .get_mut("calls")?
        .as_array_mut()?
        .iter_mut()
        .find(|c| name_of(c) == target)?;
    let entry = entry.as_object_mut()?;
    // Ein dort schon eingetragenes (nicht voreingestelltes) Mail geht vor.
    let existing = entry
        .get("mail")
        .and_then(|m| MailSettings::deserialize(m).ok());
    if existing.is_some_and(|m| m != MailSettings::default()) {
        notes.push(format!(
            "Altes [mail] verworfen: {target} hat schon eigene Mail-Einstellungen"
        ));
        return None;
    }
    entry.insert("mail".into(), mail);
    notes.push(format!(
        "Mail-Einstellungen dem Rufzeichen {target} zugeordnet"
    ));
    Some(target)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::{Settings, FILE_NAME};
    use hamterm_ax25::Callsign;
    use hamterm_transport::PortId;

    const PORTS: &str = "[[ports]]\nid = 1\nname = \"A\"\n[ports.kind]\ntype = \"axudp\"\n\
         remote_host = \"44.143.40.90\"\nremote_port = 10094\nlocal_port = 10094\n\
         [[ports]]\nid = 2\nname = \"B\"\n[ports.kind]\ntype = \"kiss_tcp\"\n";

    fn legacy(station: &str, incoming: &str) -> String {
        format!("[station]\n{station}\n[incoming]\n{incoming}\n{PORTS}")
    }

    #[test]
    fn drop_unknown_profile_ports_keeps_existing() {
        let (mut s, _) = Settings::from_toml(&format!(
            "[station]
call = \"OE2WAO\"
ssid = 0
{PORTS}"
        ))
        .unwrap();
        s.calls[0].profiles[0].ports = vec![2, 7, 1];
        assert!(s.drop_unknown_profile_ports());
        assert_eq!(s.calls[0].profiles[0].ports, vec![2, 1]);
        assert!(!s.drop_unknown_profile_ports());
    }

    #[test]
    fn migrates_ssid_above_zero_keeps_out_and_in() {
        let (s, notes) = Settings::from_toml(&format!(
            "[station]\ncall = \"OE2WAO\"\nssid = 1\nname = \"Mike\"\n{PORTS}"
        ))
        .unwrap();
        assert_eq!(s.calls.len(), 1);
        let c = &s.calls[0];
        assert_eq!((c.call.as_str(), c.name.as_str()), ("OE2WAO", "Mike"));
        assert_eq!(c.profiles[0].ssids, (1..=15).collect::<Vec<u8>>());
        assert_eq!(c.profiles[1].ssids, vec![0]);
        assert_eq!((c.profiles[0].id, c.profiles[1].id), (1, 2));
        assert!(c.profiles.iter().all(|p| p.ports == vec![1, 2]));
        assert_eq!(s.station.default_profile, c.profiles[0].id);
        assert!(!notes.is_empty());
    }

    #[test]
    fn migrates_ssid_zero_to_single_profile() {
        let (s, _) =
            Settings::from_toml(&legacy("call = \"oe2wao\"\nlocator = \"JN67MW\"", "")).unwrap();
        let c = &s.calls[0];
        assert_eq!(c.call, "OE2WAO");
        assert_eq!(c.locator, "JN67MW");
        assert_eq!(c.profiles.len(), 1);
        assert_eq!(c.profiles[0].ssids, (0..=15).collect::<Vec<u8>>());
    }

    #[test]
    fn migrates_reach_own_to_single_pool() {
        let (s, _) = Settings::from_toml(&legacy(
            "call = \"OE2WAO\"\nssid = 3",
            "reach = \"own\"\naccept = \"known\"",
        ))
        .unwrap();
        let c = &s.calls[0];
        assert_eq!(c.profiles.len(), 1);
        assert_eq!(c.profiles[0].ssids, vec![3]);
        assert_eq!(c.profiles[0].ports, vec![1, 2]);
        assert_eq!(s.incoming.accept, crate::settings::AcceptMode::Known);
    }

    #[test]
    fn migrates_reach_list_splits_below_own_ssid() {
        let (s, _) = Settings::from_toml(&legacy(
            "call = \"OE2WAO\"\nssid = 2",
            "reach = \"list\"\nreach_ssids = [0, 8, 16]",
        ))
        .unwrap();
        let c = &s.calls[0];
        assert_eq!(c.profiles.len(), 2);
        assert_eq!(c.profiles[0].ssids, vec![2, 8]);
        assert_eq!(c.profiles[1].ssids, vec![0]);
    }

    #[test]
    fn migration_without_call_leaves_calls_empty() {
        let (s, notes) = Settings::from_toml(&legacy("ssid = 4\nname = \"Mike\"", "")).unwrap();
        assert!(s.calls.is_empty());
        assert!(notes.is_empty(), "{notes:?}");
        let (s, notes) = Settings::from_toml(&legacy("call = \"  \"", "")).unwrap();
        assert!(s.calls.is_empty() && notes.is_empty());
    }

    #[test]
    fn migration_only_when_calls_missing() {
        let text = format!(
            "[station]\ncall = \"OE9XXX\"\n\n[[calls]]\ncall = \"OE2WAO\"\n\
             [[calls.profiles]]\nid = 7\nssids = [5]\nports = [1]\n{PORTS}"
        );
        let (s, notes) = Settings::from_toml(&text).unwrap();
        assert!(notes.is_empty(), "{notes:?}");
        assert_eq!(s.calls.len(), 1);
        assert_eq!(s.calls[0].call, "OE2WAO");
        assert_eq!(s.calls[0].profiles[0].id, 7);
    }

    #[test]
    fn saved_file_has_no_legacy_fields() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join(FILE_NAME),
            legacy(
                "call = \"OE2WAO\"\nssid = 1\nname = \"Mike\"",
                "reach = \"list\"\nreach_ssids = [8]",
            ),
        )
        .unwrap();
        let l = Settings::load(dir.path());
        assert!(l.load_note.as_deref().unwrap().contains("OE2WAO"));
        l.save(dir.path()).unwrap();
        let text = std::fs::read_to_string(dir.path().join(FILE_NAME)).unwrap();
        let station = text
            .split("[station]")
            .nth(1)
            .unwrap()
            .split("\n[")
            .next()
            .unwrap();
        assert!(!station.lines().any(|l| l.starts_with("ssid")), "{text}");
        assert!(!station.lines().any(|l| l.starts_with("call")), "{text}");
        assert!(!text.contains("reach"), "{text}");
        assert!(text.contains("[[calls]]"), "{text}");
        assert!(text.contains("default_profile = 1"), "{text}");
        let again = Settings::load(dir.path());
        assert_eq!(again.load_note, None);
        assert_eq!(
            again,
            Settings {
                load_note: None,
                ..l
            }
        );
    }

    #[test]
    fn pool_text_and_label() {
        let p = SsidProfile {
            id: 1,
            label: "HAMNET".into(),
            ssids: vec![7, 0, 1, 2, 3, 4],
            ports: vec![],
        };
        assert_eq!(p.pool_text(), "0–4, 7");
        assert_eq!(p.lowest(), Some(0));
        let e = CallSettings {
            call: "OE2WAO".into(),
            ..Default::default()
        };
        assert_eq!(profile_label(&e, &p), "OE2WAO (0–4, 7) · HAMNET");
        let q = SsidProfile {
            ssids: vec![3, 1, 9, 10],
            ..Default::default()
        };
        assert_eq!(q.pool_text(), "1, 3, 9–10");
        assert_eq!(profile_label(&e, &q), "OE2WAO (1, 3, 9–10)");
        assert_eq!(SsidProfile::default().lowest(), None);
    }

    fn two_calls() -> Settings {
        let calls = vec![
            CallSettings {
                call: "OE2WAO".into(),
                name: "Mike".into(),
                profiles: vec![
                    SsidProfile {
                        id: 1,
                        label: "HAMNET".into(),
                        ssids: vec![0, 1, 2, 3, 4],
                        ports: vec![1],
                    },
                    SsidProfile {
                        id: 2,
                        label: "Funk".into(),
                        ssids: vec![5, 6],
                        ports: vec![2],
                    },
                ],
                ..Default::default()
            },
            CallSettings {
                call: "OE2XKL".into(),
                profiles: vec![SsidProfile {
                    id: 3,
                    ssids: vec![0],
                    ports: vec![1],
                    ..Default::default()
                }],
                ..Default::default()
            },
        ];
        let mut s = Settings {
            calls,
            ..Default::default()
        };
        s.station.default_profile = 1;
        s
    }

    #[test]
    fn lookups() {
        let s = two_calls();
        assert_eq!(s.call_entry("oe2wao-3").unwrap().name, "Mike");
        assert_eq!(s.call_entry("OE2XKL").unwrap().call, "OE2XKL");
        assert!(s.call_entry("OE1ABC").is_none());
        assert!(s.call_entry("").is_none());
        let (c, p) = s.profile(3).unwrap();
        assert_eq!((c.call.as_str(), p.id), ("OE2XKL", 3));
        assert!(s.profile(9).is_none());
        assert_eq!(s.default_profile().unwrap().1.id, 1);
        assert_eq!(s.default_call(), Some("OE2WAO"));
        let mut t = two_calls();
        t.station.default_profile = 3;
        assert_eq!(t.default_call(), Some("OE2XKL"));
        t.station.default_profile = 42;
        assert_eq!(t.default_profile().unwrap().1.id, 1, "erste als Ersatz");
        assert!(Settings::default().default_profile().is_none());
        assert_eq!(Settings::default().default_call(), None);
        assert!(s.call_allowed_on_port("OE2WAO", PortId(2)));
        assert!(s.call_allowed_on_port("oe2xkl-5", PortId(1)));
        assert!(!s.call_allowed_on_port("OE2XKL", PortId(2)));
        assert!(!s.call_allowed_on_port("OE1ABC", PortId(1)));
        let p = s.profile(1).unwrap().1;
        assert!(p.has_port(PortId(1)) && !p.has_port(PortId(2)));
    }

    #[test]
    fn match_incoming_cases() {
        let s = two_calls();
        let c = |t: &str| Callsign::parse(t).unwrap();
        match s.match_incoming(&c("OE2WAO-3"), PortId(1)) {
            IncomingMatch::Ours { entry, profile } => {
                assert_eq!((entry.call.as_str(), profile.id), ("OE2WAO", 1));
            }
            m => panic!("{m:?}"),
        }
        match s.match_incoming(&c("OE2WAO-6"), PortId(2)) {
            IncomingMatch::Ours { profile, .. } => assert_eq!(profile.id, 2),
            m => panic!("{m:?}"),
        }
        assert!(matches!(
            s.match_incoming(&c("OE2WAO-9"), PortId(1)),
            IncomingMatch::SsidNotSet
        ));
        assert!(matches!(
            s.match_incoming(&c("OE2WAO-5"), PortId(1)),
            IncomingMatch::PortNotAllowed
        ));
        assert!(matches!(
            s.match_incoming(&c("OE2XKL"), PortId(2)),
            IncomingMatch::PortNotAllowed
        ));
        assert!(matches!(
            s.match_incoming(&c("OE2XKL"), PortId(1)),
            IncomingMatch::Ours { .. }
        ));
        assert!(matches!(
            s.match_incoming(&c("OE1ABC"), PortId(1)),
            IncomingMatch::NotOurs
        ));
    }

    #[test]
    fn validate_calls_rejects() {
        assert!(validate_calls(&two_calls().calls).is_ok());
        assert!(validate_calls(&[]).is_ok());
        let mut d = two_calls().calls;
        d[1].call = "oe2wao".into();
        assert!(validate_calls(&d).unwrap_err().contains("OE2WAO"));
        let mut e = two_calls().calls;
        e[1].profiles[0].ssids.clear();
        assert!(validate_calls(&e).is_err());
        let mut f = two_calls().calls;
        f[0].profiles[1].ssids.push(4);
        assert!(validate_calls(&f).unwrap_err().contains('4'));
        let mut g = two_calls().calls;
        g[1].call = "OE2XKL-1".into();
        assert!(validate_calls(&g).is_err());
        let mut h = two_calls().calls;
        h[1].call = "".into();
        assert!(validate_calls(&h).is_err());
        let mut i = two_calls().calls;
        i[1].call = "TOOLONG1".into();
        assert!(validate_calls(&i).is_err());
        let mut j = two_calls().calls;
        j[1].profiles[0].ssids = vec![16];
        assert!(validate_calls(&j).is_err());
        let mut k = two_calls().calls;
        k[1].profiles[0].id = 1;
        assert!(validate_calls(&k).is_err(), "Kennung doppelt");
        let mut l = two_calls().calls;
        l[0].website = "javascript:alert(1)".into();
        assert!(validate_calls(&l).is_err());
    }

    #[test]
    fn same_ssid_in_two_calls_is_fine() {
        let mut c = two_calls().calls;
        c[1].profiles[0].ssids = vec![0, 1, 2];
        assert!(validate_calls(&c).is_ok());
    }

    #[test]
    fn sanitize_repairs_profiles() {
        let mut s = two_calls();
        s.ports = Settings::from_toml(PORTS).unwrap().0.ports;
        assert!(s.sanitize().is_empty(), "gültig bleibt unverändert");

        // Port, den es nicht gibt, fällt weg.
        let mut a = s.clone();
        a.calls[0].profiles[0].ports.push(9);
        assert_eq!(a.sanitize().len(), 1);
        assert_eq!(a.calls[0].profiles[0].ports, vec![1]);

        // SSID > 15 fällt aus dem Pool.
        let mut b = s.clone();
        b.calls[0].profiles[1].ssids.push(20);
        assert_eq!(b.sanitize().len(), 1);
        assert_eq!(b.calls[0].profiles[1].ssids, vec![5, 6]);

        // Leerer Pool: Profil entfernt.
        let mut c = s.clone();
        c.calls[0].profiles[1].ssids = vec![16];
        let notes = c.sanitize();
        assert!(!notes.is_empty());
        assert_eq!(c.calls[0].profiles.len(), 1);

        // Kennung u32::MAX doppelt: kein Überlauf, kleinste freie Kennung.
        let mut m = s.clone();
        m.calls[0].profiles[0].id = u32::MAX;
        m.calls[1].profiles[0].id = u32::MAX;
        assert_eq!(m.sanitize().len(), 1);
        let ids: Vec<u32> = m
            .calls
            .iter()
            .flat_map(|c| c.profiles.iter().map(|p| p.id))
            .collect();
        assert_eq!(
            ids.len(),
            ids.iter().collect::<HashSet<_>>().len(),
            "{ids:?}"
        );
        assert!(ids.contains(&u32::MAX));

        // Doppelte Kennung bekommt eine neue.
        let mut d = s.clone();
        d.calls[1].profiles[0].id = 1;
        assert_eq!(d.sanitize().len(), 1);
        let ids: Vec<u32> = d
            .calls
            .iter()
            .flat_map(|c| c.profiles.iter().map(|p| p.id))
            .collect();
        assert_eq!(ids, vec![1, 2, 3]);

        // Ungültige Standard-Unterkonfiguration: erste.
        let mut e = s.clone();
        e.station.default_profile = 42;
        assert_eq!(e.sanitize().len(), 1);
        assert_eq!(e.station.default_profile, 1);

        // Ungültige Webseite eines Rufzeichens wird geleert.
        let mut h = s.clone();
        h.calls[1].website = "javascript:alert(1)".into();
        assert_eq!(h.sanitize().len(), 1);
        assert_eq!(h.calls[1].website, "");

        // SSID in zwei Unterkonfigurationen desselben Rufzeichens: bleibt in der ersten.
        let mut j = s.clone();
        j.calls[0].profiles[1].ssids = vec![4, 5];
        assert_eq!(j.sanitize().len(), 1);
        assert_eq!(j.calls[0].profiles[1].ssids, vec![5]);

        // Ungültiges und doppeltes Rufzeichen entfallen; Kleinschreibung wird groß.
        let mut k = s.clone();
        k.calls[1].call = "oe2xkl".into();
        k.calls.push(CallSettings {
            call: "OE2WAO-1".into(),
            ..Default::default()
        });
        k.calls.push(CallSettings {
            call: "oe2wao".into(),
            ..Default::default()
        });
        assert_eq!(k.sanitize().len(), 2);
        assert_eq!(k.calls.len(), 2);
        assert_eq!(k.calls[1].call, "OE2XKL");
        assert!(validate_calls(&k.calls).is_ok());

        // Ohne Rufzeichen bleibt alles leer und ohne Hinweis.
        let mut i = Settings::default();
        assert!(i.sanitize().is_empty());
        assert_eq!(i.station.default_profile, 0);
    }

    #[test]
    fn mail_of_and_calls() {
        let mut s = two_calls();
        assert!(s.mail_of("OE1ABC").is_none() && s.mail_of("").is_none());
        assert!(s.mail_calls().is_empty());
        s.mail_of_mut("oe2xkl-3").unwrap().host = "h".into();
        assert_eq!(s.mail_of("OE2XKL").unwrap().host, "h");
        assert_eq!(s.default_call_mail().host, "");
        let c: Vec<&str> = s.mail_calls().iter().map(|c| c.call.as_str()).collect();
        assert_eq!(c, vec!["OE2XKL"]);
    }

    #[test]
    fn mail_profile_for_port_prefers_default() {
        let mut s = two_calls();
        // Profil 1 (Standard) und 2 gelten beide auf Port 1: Standard geht vor.
        s.calls[0].profiles[1].ports = vec![1, 2];
        assert_eq!(s.mail_profile_for_port("OE2WAO", PortId(1)), Ok(1));
        // Nicht der Standard auf dem Port: kleinste Kennung.
        s.station.default_profile = 3;
        assert_eq!(s.mail_profile_for_port("OE2WAO", PortId(1)), Ok(1));
        assert_eq!(s.mail_profile_for_port("OE2WAO", PortId(2)), Ok(2));
        s.calls[0].profiles[0].id = 8;
        s.station.default_profile = 8;
        s.calls[0].profiles[1].id = 5;
        assert_eq!(
            s.mail_profile_for_port("OE2WAO", PortId(1)),
            Ok(8),
            "Standard"
        );
        s.station.default_profile = 3;
        assert_eq!(
            s.mail_profile_for_port("OE2WAO", PortId(1)),
            Ok(5),
            "kleinste"
        );
    }

    #[test]
    fn set_single_call_matches_migration() {
        for (ssid, station) in [
            (1u8, "call = \"OE2WAO\"\nssid = 1"),
            (0, "call = \"OE2WAO\""),
        ] {
            let (migrated, _) = Settings::from_toml(&legacy(station, "")).unwrap();
            let mut s = Settings {
                ports: migrated.ports.clone(),
                ..Default::default()
            };
            s.set_single_call("OE2WAO", ssid);
            assert_eq!(s, migrated, "SSID {ssid}");
        }
        let mut s = Settings::default();
        s.set_single_call("oe2wao-1", 2);
        assert_eq!(s.calls[0].call, "OE2WAO");
        assert_eq!(s.calls[0].profiles[1].ssids, vec![0, 1]);
    }

    const TWO_CALLS_TOML: &str = "[station]
default_profile = 1
         [[calls]]
call = \"OE2WAO\"
[[calls.profiles]]
id = 1
ssids = [0]
ports = [1]
         [[calls]]
call = \"OE2XKL\"
[[calls.profiles]]
id = 2
ssids = [0]
ports = [1, 2]
";

    #[test]
    fn migrates_top_level_mail_to_mail_call() {
        let text = format!(
            "{TWO_CALLS_TOML}{PORTS}[mail]
call = \"OE2XKL\"
host = \"x\"
interval_min = 30
"
        );
        let (s, notes) = Settings::from_toml(&text).unwrap();
        assert_eq!(s.mail_of("OE2XKL").unwrap().host, "x");
        assert_eq!(s.mail_of("OE2XKL").unwrap().interval_min, 30);
        assert_eq!(s.mail_of("OE2WAO").unwrap(), &MailSettings::default());
        assert!(notes.iter().any(|n| n.contains("OE2XKL")), "{notes:?}");
        assert_eq!(s.mail_migration_target(), Some("OE2XKL".to_string()));
        assert_eq!(s.mail_calls().len(), 1);
        // Gespeichert gibt es kein oberstes [mail] mehr.
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join(FILE_NAME), &text).unwrap();
        let (l, migrated) = Settings::load_migrating(dir.path());
        assert!(migrated);
        l.save(dir.path()).unwrap();
        let saved = std::fs::read_to_string(dir.path().join(FILE_NAME)).unwrap();
        assert!(!saved.lines().any(|l| l.trim() == "[mail]"), "{saved}");
        let (again, migrated) = Settings::load_migrating(dir.path());
        assert!(!migrated);
        assert_eq!(again.mail_of("OE2XKL").unwrap().host, "x");
        // Das Ziel bleibt gespeichert, bis die Mail-Zeilen zugeordnet sind.
        assert_eq!(again.mail_migration_target(), Some("OE2XKL".to_string()));
    }

    #[test]
    fn migrates_mail_to_default_when_call_missing() {
        for mail in [
            "host = \"x\"",
            "call = \"\"
host = \"x\"",
            "call = \"OE1ABC\"
host = \"x\"",
        ] {
            let text = format!(
                "{TWO_CALLS_TOML}{PORTS}[mail]
{mail}
"
            );
            let (s, _) = Settings::from_toml(&text).unwrap();
            assert_eq!(s.mail_of("OE2WAO").unwrap().host, "x", "{mail}");
            assert_eq!(s.mail_of("OE2XKL").unwrap().host, "", "{mail}");
            assert_eq!(s.mail_migration_target(), Some("OE2WAO".to_string()));
        }
    }

    #[test]
    fn default_only_top_level_mail_is_dropped_silently() {
        let text = format!(
            "{TWO_CALLS_TOML}{PORTS}[mail]
call = \"OE2WAO\"
"
        );
        let (s, notes) = Settings::from_toml(&text).unwrap();
        assert!(notes.is_empty(), "{notes:?}");
        assert_eq!(s.mail_migration_target(), None);
        assert!(s.mail_calls().is_empty());
    }

    #[test]
    fn migrates_mail_kept_without_any_call() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join(FILE_NAME),
            format!(
                "{PORTS}[mail]
host = \"x\"
user = \"u\"
[mail.radio]
box_call = \"OE2XZR-8\"
"
            ),
        )
        .unwrap();
        let (s, _) = Settings::load_migrating(dir.path());
        assert!(s.calls.is_empty());
        s.save(dir.path()).unwrap();
        // Neustart ohne Rufzeichen: nichts geht verloren.
        let mut s = Settings::load(dir.path());
        s.set_single_call("OE2WAO", 0);
        let m = s.mail_of("OE2WAO").unwrap();
        assert_eq!((m.host.as_str(), m.user.as_str()), ("x", "u"));
        assert_eq!(m.radio.box_call, "OE2XZR-8");
        // Auch über den Speichern-Weg (sanitize) mit nachträglich ergänzten Rufzeichen.
        let mut t = Settings::load(dir.path());
        t.calls.push(CallSettings {
            call: "OE2XKL".into(),
            ..Default::default()
        });
        t.sanitize();
        assert_eq!(t.mail_of("OE2XKL").unwrap().host, "x");
        assert!(t.sanitize().is_empty());
        t.save(dir.path()).unwrap();
        let t = Settings::load(dir.path());
        assert_eq!(t.mail_of("OE2XKL").unwrap().host, "x");
    }

    #[test]
    fn legacy_v07_file_migrates_station_and_mail() {
        let text = format!(
            "[station]
call = \"OE2WAO\"
[mail]
host = \"box\"
tcp_enabled = true
{PORTS}"
        );
        let (s, _) = Settings::from_toml(&text).unwrap();
        assert_eq!(s.calls.len(), 1);
        let m = s.mail_of("OE2WAO").unwrap();
        assert_eq!(m.host, "box");
        assert!(m.tcp_enabled);
        assert_eq!(s.mail_migration_target(), Some("OE2WAO".to_string()));
    }

    #[test]
    fn mail_profile_for_port_per_call() {
        let s = two_calls();
        assert_eq!(s.mail_profile_for_port("OE2XKL", PortId(1)), Ok(3));
        assert_eq!(s.mail_profile_for_port("OE2WAO", PortId(1)), Ok(1));
        let e = s.mail_profile_for_port("OE2XKL", PortId(2)).unwrap_err();
        assert_eq!(
            e,
            "Rufzeichen OE2XKL ist auf Port 2 keiner SSID-Unterkonfiguration zugeordnet (Optionen › Station › Rufzeichen)"
        );
        assert!(s.mail_profile_for_port("OE1ABC", PortId(1)).is_err());
    }

    #[test]
    fn pending_mail_never_overwrites_own_mail() {
        let mut s = two_calls();
        s.pending_mail = Some(MailSettings {
            host: "alt".into(),
            ..Default::default()
        });
        s.calls[0].mail.host = "neu".into();
        let notes = s.sanitize();
        assert_eq!(s.calls[0].mail.host, "neu");
        assert!(s.pending_mail.is_none());
        assert!(notes.iter().any(|n| n.contains("verworfen")), "{notes:?}");
    }

    #[test]
    fn legacy_mail_notes_when_dropped() {
        let text = format!(
            "{TWO_CALLS_TOML}{PORTS}[mail]
call = \"OE2WAO\"
host = \"x\"
"
        )
        .replace(
            "[[calls]]
call = \"OE2WAO\"
",
            "[[calls]]
call = \"OE2WAO\"
[calls.mail]
host = \"mein\"
",
        );
        let (s, notes) = Settings::from_toml(&text).unwrap();
        assert_eq!(s.mail_of("OE2WAO").unwrap().host, "mein");
        assert!(notes.iter().any(|n| n.contains("verworfen")), "{notes:?}");
    }
}
