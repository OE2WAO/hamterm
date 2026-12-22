<script lang="ts" module>
  /** Mindestabstand (ms) zwischen zwei Ladevorgängen während des Empfangs. */
  export const RELOAD_MS = 2000;

  /** Stand einer Karte über Neuaufbau hinweg (Tabwechsel, gekürzter Verlauf). */
  interface Stand {
    src: string | null;
    gut: string | null;
    zuletzt: number;
    fertig: boolean;
  }
  /** Zuletzt benutzte Karten (Kennung des Eintrags), älteste zuerst. */
  const STAENDE_MAX = 8;
  const staende = new Map<number, Stand>();

  function merken(uid: number, st: Stand): void {
    staende.delete(uid);
    staende.set(uid, st);
    while (staende.size > STAENDE_MAX) staende.delete(staende.keys().next().value as number);
  }
</script>

<script lang="ts">
  import { errText } from "../lib/engineText";
  import { onDestroy, untrack } from "svelte";
  import { partialImage, revealFile, type TransferInfo } from "../lib/api";
  import { fill, t } from "../lib/i18n";
  import { lastError } from "../lib/stores";
  import { percent } from "../lib/transfer";

  let { uid, info }: { uid: number; info: TransferInfo } = $props();

  // Angezeigtes Bild und das zuletzt erfolgreich geladene (Rückfall bei Fehler).
  // Kennung beim Anlegen festhalten: der Stand gehört immer zu diesem Eintrag.
  const meine = untrack(() => uid);
  const alt = staende.get(meine);
  let src: string | null = $state(alt?.src ?? null);
  let gut: string | null = alt?.gut ?? null;
  let zuletzt = alt?.zuletzt ?? -Infinity;
  let timer: ReturnType<typeof setTimeout> | undefined;
  let seq = 0;
  let angezeigt = 0;
  let fertigGeladen = alt?.fertig ?? false;

  let pct = $derived(percent(info));
  // Klick: fertige Datei bzw. unvollständiges Bild im Ordner zeigen.
  let ziel = $derived(info.state === "done" ? info.path : (info.incomplete ?? null));

  function laden(path: string): void {
    const n = ++seq;
    zuletzt = Date.now();
    partialImage(path)
      .then((url) => {
        // Spätere Antwort nie von einer früheren überschreiben lassen.
        if (n > angezeigt) {
          angezeigt = n;
          src = url;
        }
      })
      .catch(() => {});
  }

  function stoppen(): void {
    clearTimeout(timer);
    timer = undefined;
  }

  // Während des Empfangs höchstens alle `RELOAD_MS` laden (letzter Stand
  // kommt nach), am Ende einmal aus der fertigen Datei.
  $effect(() => {
    const st = info.state;
    const done = info.done;
    const path = info.path;
    untrack(() => {
      if (st === "done") {
        stoppen();
        if (!fertigGeladen && path) {
          fertigGeladen = true;
          laden(path);
        }
        return;
      }
      if (st !== "running" && st !== "waiting") return stoppen();
      if (done <= 0 || !path) return;
      const warte = zuletzt + RELOAD_MS - Date.now();
      if (warte <= 0) laden(path);
      else if (timer === undefined)
        timer = setTimeout(() => {
          timer = undefined;
          if (info.state === "running" && info.path) laden(info.path);
        }, warte);
    });
  });

  onDestroy(() => {
    stoppen();
    merken(meine, { src: gut, gut, zuletzt, fertig: fertigGeladen });
  });

  function geladen(): void {
    gut = src;
  }

  function fehler(): void {
    src = gut;
  }

  function oeffnen(ev: Event): void {
    ev.stopPropagation();
    if (ziel) revealFile(ziel).catch((err) => lastError.set(errText(err)));
  }
</script>

<button
  type="button"
  class="img-card"
  class:off={info.state === "failed" || info.state === "aborted"}
  data-testid="image-card"
  title={ziel ? $t("img_card_open") : info.name}
  aria-label={fill($t("img_card_label"), { name: info.name, percent: String(pct) })}
  onclick={oeffnen}
>
  <span class="ic-pic">
    {#if src}
      <img {src} alt={info.name} onload={geladen} onerror={fehler} />
    {:else}
      <span class="ic-wait">{$t("img_card_wait")}</span>
    {/if}
  </span>
  <span class="ic-foot">
    <span class="ic-name">{info.name}</span>
    <span class="ic-pct">{pct} %</span>
  </span>
  <span class="ic-track" aria-hidden="true"><span class="ic-fill" style:width="{pct}%"></span></span>
</button>

<style>
  .img-card {
    align-self: flex-start;
    display: flex;
    flex-direction: column;
    gap: 6px;
    width: min(320px, 100%);
    padding: 8px;
    border-radius: 12px;
    border: 1px solid var(--line-soft);
    background: var(--surface-2);
    color: var(--fg);
    font: 12px/1.35 var(--font-ui);
    text-align: left;
    cursor: pointer;
  }
  .img-card:hover {
    border-color: var(--accent-line);
  }
  .img-card.off {
    opacity: 0.8;
  }
  .ic-pic {
    display: grid;
    place-items: center;
    min-height: 120px;
    border-radius: 8px;
    background: var(--surface-3);
    overflow: hidden;
  }
  .ic-pic img {
    display: block;
    max-width: 100%;
    max-height: 240px;
    object-fit: contain;
  }
  .ic-wait {
    color: var(--faint);
  }
  .ic-foot {
    display: flex;
    gap: 8px;
    align-items: baseline;
    min-width: 0;
  }
  .ic-name {
    flex: 1;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .ic-pct {
    color: var(--muted);
    font-family: var(--font-mono);
    font-size: 11px;
  }
  .ic-track {
    height: 3px;
    border-radius: 2px;
    background: var(--line);
    overflow: hidden;
  }
  .ic-fill {
    display: block;
    height: 100%;
    background: var(--accent);
  }
</style>
