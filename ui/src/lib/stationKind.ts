// Gemeinsame Darstellung der Stationstypen.
import type { StationKind } from "./api";

export const KIND_ICON: Record<StationKind, string> = { User: "user", Mailbox: "mail", Digi: "net" };

/** CSS-Klasse für die Typfarbe (`k-user`, `k-mailbox`, `k-digi`). */
export const kindClass = (k: StationKind): string => `k-${k.toLowerCase()}`;
