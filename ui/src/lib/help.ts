// Hilfe-Knopf: welche Seite des Handbuchs zu welcher Ansicht gehört. Die Zuordnung steht in
// `helpPages.json`; die Prüfungen des Handbuchs lesen dieselbe Datei (keine toten Ziele).

import { openUrl, type KissInit, type PortKindType } from "./api";
import { errText } from "./engineText";
import pages from "./helpPages.json";
import type { Lang } from "./i18n";
import { lastError, type SettingsPanel, type View } from "./stores";

export const HANDBOOK_URL = "https://oe2wao.github.io/hamterm/";

const VIEWS: Record<Exclude<View, "settings">, string> = pages.views;
const SETTINGS: Record<SettingsPanel, string> = pages.settings;
const PORTS: Record<PortKindType, string> = pages.ports;

/** Sprachen mit eigener Fassung des Handbuchs. */
const HANDBOOK_LANGS: readonly Lang[] = ["de", "en", "it"];

/** Seite in der Sprache der Oberfläche (leer: Startseite); ohne eigene Fassung die englische. */
export function helpUrl(page: string, lang: Lang): string {
  const [path, anchor] = page.split("#");
  const file = path === "" || path.endsWith("/") ? path : `${path}.html`;
  return `${HANDBOOK_URL}${HANDBOOK_LANGS.includes(lang) ? lang : "en"}/${file}${anchor ? `#${anchor}` : ""}`;
}

/** Seite zur offenen Ansicht (`trace`: im MONITOR ist ein TRACE-Tab offen). */
export function viewPage(view: View, panel: SettingsPanel, trace: boolean): string {
  if (view === "settings") return SETTINGS[panel];
  return view === "monitor" && trace ? pages.trace : VIEWS[view];
}

/** Seite zur Port-Art im Port-Formular; Kenwood-Geräte haben eine eigene. */
export function portPage(kind: PortKindType, init?: KissInit): string {
  return kind === "kiss_serial" && (init === "kenwood" || init === "kenwood_tn") ? pages.kenwood : PORTS[kind];
}

export const dialogPages = pages.dialogs;

export function openHelp(page: string, lang: Lang): void {
  openUrl(helpUrl(page, lang)).catch((e) => lastError.set(errText(e)));
}
