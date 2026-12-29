// Eigene Objekte und Items: Liste der Engine, Entwurf des Formulars, Vorlagen.
import { derived, writable } from "svelte/store";
import { aprsOwnObjects, type AprsPosition, type AprsStation, type BulletinWay, type ObjectSpec, type OwnObject } from "./api";
import { baseCall } from "./ownCalls";

/** Eigene Objekte; das Ereignis `AprsObjects` hält sie aktuell. */
export const ownObjects = writable<OwnObject[]>([]);
/** Nach einem Neustart angehalten: wartet auf Zustimmung. */
export const heldObjects = derived(ownObjects, (l) => l.filter((o) => o.state === "held"));

export interface ObjectDraft extends ObjectSpec {
  /** Eigenes Objekt, das geändert oder verschoben wird. */
  edit: number | null;
  /** Name stammt aus einer Vorlage: Die nächste darf ihn ersetzen. */
  auto: boolean;
}
/** Offenes Formular; außerhalb der Ansicht, damit ein Wechsel nichts verliert. */
export const objectDraft = writable<ObjectDraft | null>(null);

export async function loadOwnObjects(): Promise<void> {
  try {
    ownObjects.set(await aprsOwnObjects());
  } catch (e) {
    console.warn("aprs_objects fehlgeschlagen", e);
  }
}

/** Vorlagen; Bezeichnung `aprs_obj_t_<id>`, Name `aprs_obj_n_<id>`. `fixed`: Dauerhaftes, als Item bis auf Widerruf. */
export const TEMPLATES = [
  { id: "lead", symbol: "/o", fixed: false },
  { id: "meet", symbol: "\\?", fixed: false },
  { id: "danger", symbol: "\\'", fixed: false },
  { id: "aid", symbol: "/A", fixed: false },
  { id: "shelter", symbol: "/H", fixed: false },
  { id: "water", symbol: "/w", fixed: false },
  { id: "relay", symbol: "/r", fixed: true },
  { id: "club", symbol: "/-", fixed: true },
] as const;
export type Template = (typeof TEMPLATES)[number];

/** Zeichen, die im Paket Name und Zustand trennen, entfallen (wie `clean_name`). */
export const cleanName = (s: string): string =>
  s
    .toUpperCase()
    .replace(/Ä/g, "AE")
    .replace(/Ö/g, "OE")
    .replace(/Ü/g, "UE")
    .replace(/[^ -~]|[!_*]/g, "")
    .slice(0, 9);

/** `base`, bei belegtem Namen mit Zähler; höchstens 9 Zeichen. */
export function freeName(base: string, taken: (name: string) => boolean): string {
  if (!taken(base)) return base;
  for (let i = 2; i < 100; i++) {
    const n = base.slice(0, 9 - String(i).length) + i;
    if (!taken(n)) return n;
  }
  return base;
}

/** Name eines laufenden, angehaltenen oder gerade gelöschten eigenen Objekts (außer `except`). */
export const ownNameTaken = (list: OwnObject[], name: string, except: number | null): boolean =>
  list.some((o) => o.name === name && o.id !== except && o.state !== "done");

/** Andere Station, die `name` als Objekt oder Rufzeichen verwendet (wie `aprs_object_foreign`). */
export function nameOwner(stations: Map<string, AprsStation>, name: string, ownCall: string): string | null {
  for (const s of [stations.get(`obj:${name}`), stations.get(name)]) {
    if (!s) continue;
    const by = s.kind.type === "Station" ? s.name : s.kind.from;
    if (baseCall(by) !== baseCall(ownCall)) return by;
  }
  return null;
}

/** Notfallsymbol oder Kennung im Text: andere Programme schlagen damit Alarm. */
export const raisesAlarm = (symbol: string, text: string): boolean => symbol === "\\!" || /!(EMERGENCY|EM|TESTALARM)!/i.test(text);

export const newObjectDraft = (way: BulletinWay): ObjectDraft => ({
  content: { kind: "object", name: "", symbol: "", pos: null, text: "", exercise: false },
  repeat: "min10",
  way,
  edit: null,
  auto: true,
});

export const placeDraft = (pos: AprsPosition): void => objectDraft.update((d) => d && { ...d, content: { ...d.content, pos } });
