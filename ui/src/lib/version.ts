// Programmversion aus dem Build (Tauri); außerhalb von Tauri (Tests, Browser) "–".
import { getVersion } from "@tauri-apps/api/app";
import { writable } from "svelte/store";

export const NO_VERSION = "–";
export const appVersion = writable<string>(NO_VERSION);

let geladen = false;
export async function loadVersion(): Promise<void> {
  if (geladen) return;
  try {
    const v = await getVersion();
    if (v) {
      appVersion.set(v);
      geladen = true;
    }
  } catch {
    // keine Tauri-Umgebung: Platzhalter bleibt
  }
}
