// Eigene Rufzeichen mit SSID-Unterkonfigurationen: Abfragen wie in Rust
// (`hamterm_app::own_calls`).
import type { CallSettings, MailSettings, Settings, SsidProfile } from "./api";

/** Grundrufzeichen ohne SSID, getrimmt, Großbuchstaben. */
export function baseCall(call: string): string {
  return call.trim().split("-")[0].trim().toUpperCase();
}

/** Eintrag zu `call` (Groß/klein egal, SSID wird ignoriert). */
export function callEntry(s: Settings | null | undefined, call: string): CallSettings | undefined {
  const b = baseCall(call);
  if (!b) return undefined;
  return (s?.calls ?? []).find((c) => c.call.trim().toUpperCase() === b);
}

/** Standard-Unterkonfiguration; fehlt sie, die erste vorhandene. */
export function defaultProfile(
  s: Settings | null | undefined,
): { entry: CallSettings; profile: SsidProfile } | undefined {
  const calls = s?.calls ?? [];
  const want = s?.station?.default_profile;
  let first: { entry: CallSettings; profile: SsidProfile } | undefined;
  for (const entry of calls) {
    for (const profile of entry.profiles) {
      if (profile.id === want) return { entry, profile };
      first ??= { entry, profile };
    }
  }
  return first;
}

/** Standard-Rufzeichen (Eintrag): das der Standard-Unterkonfiguration, sonst das erste. */
export function defaultEntry(s: Settings | null | undefined): CallSettings | undefined {
  return defaultProfile(s)?.entry ?? s?.calls?.[0];
}

/** Standard-Rufzeichen ohne SSID; leer = keins eingerichtet. */
export function defaultCall(s: Settings | null | undefined): string {
  return defaultEntry(s)?.call.trim() ?? "";
}

/** Niedrigste SSID eines Pools. */
export function lowestSsid(p: SsidProfile): number | undefined {
  return p.ssids.length ? Math.min(...p.ssids) : undefined;
}

/** Vorläufig (bis die Mail je Rufzeichen arbeitet): das Rufzeichen der Mail ist das Standard-Rufzeichen. */
export function mailCall(s: Settings | null | undefined): string {
  return defaultCall(s);
}

/** Mail-Einstellungen von `call` (`undefined`: Rufzeichen unbekannt oder ohne Angabe, z. B. ältere Tests). */
export function mailOf(s: Settings | null | undefined, call: string): MailSettings | undefined {
  return callEntry(s, call)?.mail;
}

/** Für `call` ist ein Mail-Zugang eingetragen (TCP-Host oder Box-Rufzeichen des Funkwegs; wie `any_configured` im Backend). */
export function mailConfigured(s: Settings | null | undefined, call: string): boolean {
  const m = mailOf(s, call);
  return !!m && (m.host.trim() !== "" || (m.radio?.box_call ?? "").trim() !== "");
}

type Entry = { entry: CallSettings; profile: SsidProfile };

/** Kurzform eines SSID-Pools: Läufe mit Bindestrich, sonst Komma („0–4, 7“). */
export function poolText(ssids: number[]): string {
  const set = [...new Set(ssids)].sort((a, b) => a - b);
  const parts: string[] = [];
  for (let i = 0; i < set.length; ) {
    const start = set[i];
    let end = start;
    i++;
    while (i < set.length && set[i] === end + 1) {
      end = set[i];
      i++;
    }
    parts.push(end === start ? `${start}` : `${start}–${end}`);
  }
  return parts.join(", ");
}

/** Anzeige einer Unterkonfiguration: „OE2WAO (0–4)“ bzw. „OE2WAO (0–4) · HAMNET“. */
export function profileLabel(c: CallSettings, p: SsidProfile): string {
  const base = `${c.call.trim()} (${poolText(p.ssids)})`;
  const label = p.label.trim();
  return label ? `${base} · ${label}` : base;
}

/** Alle Unterkonfigurationen: Eintrag des Standard-Rufzeichens zuerst, dann wie gespeichert. */
export function allProfiles(s: Settings | null | undefined): Entry[] {
  const calls = s?.calls ?? [];
  const def = defaultEntry(s);
  const ordered = def ? [def, ...calls.filter((c) => c !== def)] : calls;
  return ordered.flatMap((entry) => entry.profiles.map((profile) => ({ entry, profile })));
}

/** Eigene Grundrufzeichen wie in `allProfiles` (Standard zuerst, dann wie gespeichert), ohne leere und doppelte. */
export function ownCallList(s: Settings | null | undefined): string[] {
  const calls = s?.calls ?? [];
  const def = defaultEntry(s);
  const out: string[] = [];
  for (const entry of def ? [def, ...calls.filter((c) => c !== def)] : calls) {
    const c = baseCall(entry.call);
    if (c && !out.includes(c)) out.push(c);
  }
  return out;
}

/** Unterkonfigurationen, die auf dem Port freigegeben sind. */
export function profilesOnPort(s: Settings | null | undefined, port: number): Entry[] {
  return allProfiles(s).filter((x) => x.profile.ports.includes(port));
}

/** Unterkonfiguration mit der Kennung `id`. */
export function profileById(s: Settings | null | undefined, id: number): Entry | undefined {
  return allProfiles(s).find((x) => x.profile.id === id);
}

/** Unterkonfiguration zu einem lokalen Rufzeichen („OE2WAO-3“): die mit der SSID im Pool. */
export function profileForLocal(s: Settings | null | undefined, local: string): number | null {
  const entry = callEntry(s, local);
  if (!entry) return null;
  const t = local.trim();
  const dash = t.indexOf("-");
  const ssid = dash < 0 ? 0 : Number(t.slice(dash + 1));
  if (!Number.isInteger(ssid)) return null;
  return entry.profiles.find((p) => p.ssids.includes(ssid))?.id ?? null;
}

/** Nächste freie Kennung: größte vorhandene + 1, mindestens 1. */
export function nextProfileId(s: Settings | null | undefined): number {
  return Math.max(0, ...allProfiles(s).map((x) => x.profile.id)) + 1;
}

/** SSIDs, die in anderen Unterkonfigurationen desselben Rufzeichens belegt sind. */
export function takenSsids(c: CallSettings, exceptProfile: number): Set<number> {
  const out = new Set<number>();
  for (const p of c.profiles) if (p.id !== exceptProfile) for (const n of p.ssids) out.add(n);
  return out;
}

/** Port einer Unterkonfiguration zu- oder abweisen (neues Objekt). */
export function setPortAssigned(s: Settings, profileId: number, port: number, on: boolean): Settings {
  return {
    ...s,
    calls: s.calls.map((c) => ({
      ...c,
      profiles: c.profiles.map((p) => {
        if (p.id !== profileId) return p;
        const rest = p.ports.filter((x) => x !== port);
        return { ...p, ports: on ? [...rest, port] : rest };
      }),
    })),
  };
}

/** Alle nicht anderweitig belegten SSIDs 0–15. */
export function selectAllSsids(c: CallSettings, profileId: number): number[] {
  const taken = takenSsids(c, profileId);
  return Array.from({ length: 16 }, (_, i) => i).filter((n) => !taken.has(n));
}

/** Kennungen aller Ports (ein- oder ausgeschaltet). */
export function selectAllPorts(s: Settings): number[] {
  return s.ports.map((p) => p.id);
}

/** Ein Rufzeichen ist löschbar, wenn es nicht das Standard-Rufzeichen ist. */
export function canDeleteCall(s: Settings, call: string): boolean {
  const e = callEntry(s, call);
  return !!e && e !== defaultEntry(s);
}

/** Eine Unterkonfiguration ist löschbar, wenn sie nicht der Standard ist und nicht die letzte ihres Rufzeichens. */
export function canDeleteProfile(s: Settings, id: number): boolean {
  const x = profileById(s, id);
  return !!x && x.profile.id !== defaultProfile(s)?.profile.id && x.entry.profiles.length > 1;
}

/** Neuen Port beim Standard-Rufzeichen (Standard-Unterkonfiguration) freigeben (neues Objekt). */
export function addPortToDefault(s: Settings, port: number): Settings {
  const id = defaultProfile(s)?.profile.id;
  return id === undefined ? s : setPortAssigned(s, id, port, true);
}

/** Rufzeichen für ausgehende Verbindungen: niedrigste SSID, 0 ohne Zusatz. */
export function outgoingCall(c: CallSettings, p: SsidProfile): string {
  const n = lowestSsid(p) ?? 0;
  const b = c.call.trim();
  return n === 0 ? b : `${b}-${n}`;
}

/** Mindestlänge für Passwörter von Schlüssel- und Rufzeichen-Dateien (wie `keys::check_password`). */
export const MIN_FILE_PW = 8;
