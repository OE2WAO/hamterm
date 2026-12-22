// Notfallfunktionen (Inhaltsschutz): eingeschaltet und Rechtshinweis bestätigt.
import type { Settings } from "./api";

/** Dieselbe Regel wie `Settings::emergency_on` im Backend. */
export function emergencyOn(s: Settings | null | undefined): boolean {
  const e = s?.advanced?.emergency;
  return e?.enabled === true && e.legal_ack_at != null;
}
