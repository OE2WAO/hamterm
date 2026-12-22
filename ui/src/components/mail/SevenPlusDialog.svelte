<script lang="ts">
  // „Datei als 7plus senden“: Datei wählen, Empfänger (Prüfung wie in Rust),
  // Zeilen je Teil unter „Erweitert“; je Teil eine Mail in den Postausgang.
  import { errText } from "../../lib/engineText";
  import { untrack } from "svelte";
  import { open } from "@tauri-apps/plugin-dialog";
  import Icon from "../Icon.svelte";
  import { t, fill } from "../../lib/i18n";
  import { sevenplusPlan, sevenplusSend, type SevenPlusPlan, type SevenPlusQueued } from "../../lib/api";
  import { formatBytes } from "../../lib/format";
  import { activeMailCall, recipientValid } from "../../lib/mail";

  let { onclose, onqueued }: { onclose: () => void; onqueued?: (r: SevenPlusQueued) => void } = $props();
  /** Rufzeichen beim Öffnen festhalten: ein späterer Wechsel in der Mail-Ansicht ändert nichts. */
  const call = activeMailCall();

  /** Standard-Zeilen je Teil (wie in Rust); ohne Änderung wird nichts übergeben. */
  const STANDARD_ZEILEN = 138;
  const MAX_ZEILEN = 512;
  /** Größte 7plus-Datei: 255 Teile × 512 Zeilen × 62 Byte. */
  const MAX_7PLUS = 255 * 512 * 62;
  /** Ab so vielen Teilen muss das Einreihen bestätigt werden. */
  const VIELE_TEILE = 20;

  let pfad = $state("");
  let plan = $state<SevenPlusPlan | null>(null);
  let planLaeuft = $state(false);
  let to = $state("");
  let zeilen = $state<number | null>(STANDARD_ZEILEN);
  let haken = $state(false);
  let fehler = $state("");
  let laeuft = $state(false);

  /** Zeilen je Teil für Rust: `undefined` = Standard (auch bei leerer/unsinniger Eingabe). */
  let zeilenArg = $derived.by(() => {
    const n = Number(zeilen);
    if (zeilen === null || !Number.isFinite(n) || n < 1) return undefined;
    const z = Math.min(MAX_ZEILEN, Math.round(n));
    return z === STANDARD_ZEILEN ? undefined : z;
  });
  let adresseOk = $derived(recipientValid(to));
  let viele = $derived(!!plan && !plan.too_big && plan.parts > VIELE_TEILE);
  let bereit = $derived(!!plan && !plan.too_big && !planLaeuft && adresseOk && (!viele || haken) && !laeuft);

  const msg = errText;

  // Plan bei Dateiwahl und bei geänderten Zeilen je Teil (jüngste Anfrage gilt).
  let planNr = 0;
  $effect(() => {
    const p = pfad;
    const l = zeilenArg;
    if (!p) return;
    untrack(() => void planen(p, l));
  });

  async function planen(p: string, l: number | undefined): Promise<void> {
    const nr = ++planNr;
    planLaeuft = true;
    fehler = "";
    try {
      const r = await sevenplusPlan(p, l);
      if (nr !== planNr) return;
      if (!plan || plan.parts !== r.parts) haken = false;
      plan = r;
    } catch (e) {
      if (nr !== planNr) return;
      plan = null;
      fehler = msg(e);
    } finally {
      if (nr === planNr) planLaeuft = false;
    }
  }

  async function waehlen(): Promise<void> {
    fehler = "";
    try {
      const p = await open({ multiple: false, directory: false });
      if (typeof p !== "string") return;
      plan = null;
      pfad = p;
    } catch (e) {
      fehler = msg(e);
    }
  }

  async function absenden(e: Event): Promise<void> {
    e.preventDefault();
    if (!bereit) return;
    laeuft = true;
    fehler = "";
    try {
      const r = await sevenplusSend(call, pfad, to.trim(), zeilenArg);
      onqueued?.(r);
      onclose();
    } catch (err) {
      fehler = msg(err);
    } finally {
      laeuft = false;
    }
  }

  function fokus(el: HTMLElement): void {
    el.focus({ preventScroll: true });
  }

  function taste(e: KeyboardEvent): void {
    if (e.key === "Escape") {
      e.stopPropagation();
      onclose();
    } else if (e.key === "Tab") {
      // Fokusfalle: Tab bleibt im Dialog.
      const el = [...(e.currentTarget as HTMLElement).querySelectorAll<HTMLElement>("button, input, select, textarea, summary")].filter(
        (x) => !(x as HTMLButtonElement).disabled,
      );
      if (el.length === 0) return;
      const erstes = el[0];
      const letztes = el[el.length - 1];
      const a = document.activeElement as HTMLElement | null;
      if (e.shiftKey && (a === erstes || !a || !el.includes(a))) {
        e.preventDefault();
        letztes.focus();
      } else if (!e.shiftKey && (a === letztes || !a || !el.includes(a))) {
        e.preventDefault();
        erstes.focus();
      }
    }
  }
</script>

<!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
<div class="modal" role="dialog" aria-modal="true" aria-labelledby="sp-titel" tabindex="-1" data-testid="sp-dialog" onkeydown={taste} onmousedown={(e) => e.target === e.currentTarget && onclose()}>
  <form class="dialog xfer-dialog" aria-labelledby="sp-titel" onsubmit={absenden} novalidate autocomplete="off">
    <header>
      <span style="color:var(--accent)"><Icon name="clip" /></span>
      <h2 id="sp-titel">{$t("mail_7p_title")}</h2>
      <button type="button" class="icon-btn" aria-label={$t("close")} onclick={onclose}><Icon name="x" /></button>
    </header>

    <div class="field">
      <span>{$t("mail_7p_file")}</span>
      <div class="xf-file">
        <button type="button" class="btn sm" data-testid="sp-choose" onclick={() => void waehlen()} use:fokus>{$t("xfer_choose")}</button>
        {#if plan}
          <span class="xf-name mono" title={pfad}>{plan.name}</span><span class="xf-size">{formatBytes(plan.size)}</span>
        {:else}
          <span class="xf-none" title={pfad || undefined}>{$t("xfer_no_file")}</span>
        {/if}
      </div>
    </div>

    <label class="field"
      ><span>{$t("mail_to")}</span><input id="sp-to" type="text" class="mono" spellcheck="false" placeholder={$t("mail_to_ph")} bind:value={to} />{#if to.trim() && !adresseOk}<small
          class="banner-err"
          data-testid="sp-to-error">{$t("mail_7p_err_to")}</small
        >{/if}</label
    >

    <details class="adv">
      <summary>{$t("mail_7p_advanced")}</summary>
      <label class="field" style="margin-top:10px"
        ><span>{$t("mail_7p_lines")}</span><input id="sp-lines" type="number" class="mono" min="1" max={MAX_ZEILEN} step="1" bind:value={zeilen} /><small
          >{$t("mail_7p_lines_sub")}</small
        ></label
      >
    </details>

    {#if plan && !plan.too_big}
      <div class="ssid-hint auto" data-testid="sp-preview"><Icon name="info" small /><span>{fill($t("mail_7p_preview"), { parts: String(plan.parts) })}</span></div>
      {#if viele}
        <label class="xf-opt"><input type="checkbox" data-testid="sp-confirm" bind:checked={haken} /><span>{fill($t("mail_7p_many"), { parts: String(plan.parts) })}</span></label>
      {/if}
    {/if}
    {#if plan?.too_big}<div class="banner-err" data-testid="sp-too-big">{fill($t("mail_7p_too_big"), { max: formatBytes(MAX_7PLUS) })}</div>{/if}
    <div class="ssid-hint" data-testid="sp-8bit"><Icon name="info" small /><span>{$t("mail_7p_8bit")}</span></div>
    {#if fehler}<div class="banner-err" role="alert">{fehler}</div>{/if}

    <div style="display:flex;gap:8px;justify-content:flex-end">
      <button type="button" class="btn ghost" onclick={onclose}>{$t("cancel")}</button>
      <button type="submit" class="btn primary" data-testid="sp-send" disabled={!bereit}>
        <Icon name="send" small /><span>{$t("mail_7p_queue")}</span>
      </button>
    </div>
  </form>
</div>
