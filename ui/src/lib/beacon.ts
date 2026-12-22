// Bake in MONITOR: Stand der Wiederholung (aus der Engine), Grenzen und Vorgaben wie im Backend.
import { writable } from "svelte/store";
import type { BeaconSettings, BeaconStatus } from "./api";

/** Laufende Wiederholung (`null` = aus) und Grund, falls die letzte Aussendung entfiel. */
export const beacon = writable<{ status: BeaconStatus | null; error: string }>({ status: null, error: "" });

/** Wie `BEACON_INTERVAL_MIN`/`MAX` und `BEACON_MAX_BYTES` im Backend. */
export const BEACON_MIN_MIN = 10;
export const BEACON_MAX_MIN = 1440;
export const BEACON_MAX_BYTES = 256;

/** Wie `BeaconSettings::default()`; gilt auch für ältere Einstellungen ohne Abschnitt. */
export const BEACON_DEFAULT: BeaconSettings = {
  open: false,
  port: 0,
  profile: 0,
  ssid: 0,
  dest: "BEACON",
  via: "",
  text: "%mycall% %myname% %myqth% %mylocator%",
  interval_min: 30,
};

/** Digipeater aus der Eingabe (Leerzeichen oder Komma, ein vorangestelltes „V“/„VIA“ wird überlesen). */
export function beaconVia(s: string): string[] {
  const l = s.toUpperCase().split(/[\s,]+/).filter(Boolean);
  return l[0] === "V" || l[0] === "VIA" ? l.slice(1) : l;
}

/** Länge auf der Strecke; ohne UTF-8 ein Byte je Zeichen (genau prüft die Engine). */
export function beaconBytes(text: string, utf8: boolean): number {
  return utf8 ? new TextEncoder().encode(text).length : [...text].length;
}
