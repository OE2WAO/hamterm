// Eigene Bulletins: Liste der Engine, Entwurf des Formulars, freie Kennungen.
import { derived, writable } from "svelte/store";
import { aprsOwnBulletins, type BulletinSpec, type BulletinWay, type OwnBulletin, type OwnBulletinKind } from "./api";

/** Eigene Bulletins; das Ereignis `AprsBulletins` hält sie aktuell. */
export const ownBulletins = writable<OwnBulletin[]>([]);
/** Nach einem Neustart angehalten: wartet auf Zustimmung. */
export const heldBulletins = derived(ownBulletins, (l) => l.filter((b) => b.state === "held"));

export interface BulletinDraft extends BulletinSpec {
  /** Laufendes Bulletin, dessen Text geändert wird. */
  edit: number | null;
}
/** Offenes Formular; außerhalb der Ansicht, damit ein Wechsel den Text nicht verliert. */
export const bulletinDraft = writable<BulletinDraft | null>(null);

export async function loadOwnBulletins(): Promise<void> {
  try {
    ownBulletins.set(await aprsOwnBulletins());
  } catch (e) {
    console.warn("aprs_bulletins fehlgeschlagen", e);
  }
}

export const idsOf = (kind: OwnBulletinKind): string[] => [...(kind === "announce" ? "ABCDEFGHIJKLMNOPQRSTUVWXYZ" : "0123456789")];
export const addressOf = (kind: OwnBulletinKind, group: string, id: string): string => `BLN${id}${kind === "group" ? group : ""}`;

/** Adressen laufender und angehaltener Bulletins, ohne die von `except`. */
export function takenAddresses(list: OwnBulletin[], except: number | null): Set<string> {
  return new Set(list.filter((b) => b.state !== "done" && b.id !== except).flatMap((b) => b.lines.map((l) => l.addr)));
}

/** Erste freie Kennung; ist keine frei, die erste. */
export function nextFreeId(kind: OwnBulletinKind, group: string, taken: Set<string>): string {
  const ids = idsOf(kind);
  return ids.find((i) => !taken.has(addressOf(kind, group, i))) ?? ids[0]!;
}

export const defaultRepeat = (kind: OwnBulletinKind): "min20" | "hourly" => (kind === "announce" ? "hourly" : "min20");

export function newDraft(list: OwnBulletin[], way: BulletinWay): BulletinDraft {
  return {
    content: { kind: "general", group: "", first: nextFreeId("general", "", takenAddresses(list, null)), text: "", exercise: false },
    repeat: "min20",
    way,
    edit: null,
  };
}

/** Restzeit in höchstens zwei Einheiten, z. B. `3 h 40 min`. */
export function restText(ms: number): string {
  const min = Math.max(0, Math.round(ms / 60_000));
  const [d, h, m] = [Math.floor(min / 1440), Math.floor(min / 60) % 24, min % 60];
  const parts = d ? [[d, "d"], [h, "h"]] : [[h, "h"], [m, "min"]];
  return parts.filter(([n]) => n).map(([n, u]) => `${n} ${u}`).join(" ") || "0 min";
}
