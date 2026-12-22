<script lang="ts" module>
  import { writable } from "svelte/store";
  import type { CallImportReport as Report } from "../../lib/api";

  /**
   * Ergebnis des letzten Imports. Liegt außerhalb der Komponente: Nach dem
   * Neuladen der Einstellungen tauscht die Station-Seite die Instanz aus
   * (erstes Rufzeichen → Liste), das Ergebnis soll trotzdem stehen bleiben,
   * bis der Nutzer es schließt, einen neuen Import beginnt oder die Seite verlässt.
   */
  export const importReport = writable<Report | null>(null);
</script>

<script lang="ts">
  // Rufzeichen importieren: Datei wählen, Passwort, Vorschau, Importieren/Ersetzen.
  import { t, fill, lang } from "../../lib/i18n";
  import { open } from "@tauri-apps/plugin-dialog";
  import { reloadAfterRestore, settings, showNotice } from "../../lib/stores";
  import { refreshMailOverview } from "../../lib/mail";
  import { errText, engineText } from "../../lib/engineText";
  import { dateStyle, fmtDate } from "../../lib/datetime";
  import {
    importCall,
    previewCallImport,
    type CallImportPreview,
    type CallImportReport,
  } from "../../lib/api";

  /**
   * `unsaved`: ungespeicherte Änderungen im offenen Formular (Import gesperrt); `onports` öffnet das Formular;
   * `onimported` meldet einen erfolgreichen Import (das offene Formular ist dann veraltet).
   */
  let {
    unsaved,
    onports,
    onimported = () => {},
  }: { unsaved: boolean; onports: (call: string) => void; onimported?: () => void } = $props();

  const EXT = "hamterm-call";
  let pfad = $state("");
  let pw = $state("");
  let vorschau = $state<CallImportPreview | null>(null);
  let fehler = $state("");
  let busy = $state(false);
  const msg = errText;

  async function waehlen(): Promise<void> {
    fehler = "";
    importReport.set(null);
    try {
      const p = await open({ filters: [{ name: $t("cm_file"), extensions: [EXT] }] });
      if (typeof p !== "string") return;
      pfad = p;
      pw = "";
      vorschau = null;
    } catch (e) {
      fehler = msg(e);
    }
  }

  async function pruefen(): Promise<void> {
    fehler = "";
    busy = true;
    try {
      vorschau = await previewCallImport(pfad, pw);
    } catch (e) {
      vorschau = null;
      fehler = msg(e);
    } finally {
      busy = false;
    }
  }

  async function uebernehmen(): Promise<void> {
    fehler = "";
    busy = true;
    try {
      const b = await importCall(pfad, pw);
      importReport.set(b);
      showNotice("cm_imported", { call: b.call, safety: b.safety });
      pfad = "";
      pw = "";
      vorschau = null;
      onimported();
      try {
        await reloadAfterRestore();
      } catch (e) {
        fehler = msg(e);
      }
      refreshMailOverview();
    } catch (e) {
      fehler = msg(e);
    } finally {
      busy = false;
    }
  }

  function zahlen(c: CallImportPreview["incoming"]): string {
    return [
      c.station_key ? $t("cm_part_key") : $t("cm_part_nokey"),
      fill($t("cm_part_logins"), { n: String(c.logins) }),
      fill($t("cm_part_contacts"), { n: String(c.contacts) }),
      fill($t("cm_part_log"), { n: String(c.log) }),
      fill($t("cm_part_mails"), { n: String(c.mails) }),
      fill($t("cm_part_boards"), { n: String(c.boards) }),
    ].join(", ");
  }

  /** Erstellungszeit der Datei (ISO-8601) im eingestellten Datumsformat; unlesbar: wie geliefert. */
  function datum(iso: string): string {
    const ms = Date.parse(iso);
    return Number.isNaN(ms) ? iso : fmtDate(ms, dateStyle($settings?.ui.date_format, $lang));
  }
  function abbrechen(): void {
    pfad = "";
    pw = "";
    vorschau = null;
    fehler = "";
  }
</script>

<div class="call-move" data-call-import>
  <p class="muted">{$t("cm_import_sub")}</p>
  <div class="actions">
    <button type="button" class="btn sm" data-cm-import disabled={unsaved || busy} onclick={waehlen}>{$t("cm_import")}</button>
    {#if unsaved}<small data-cm-unsaved>{$t("cm_import_unsaved")}</small>{/if}
  </div>
  {#if pfad && !vorschau}
    <div class="form-grid">
      <label class="field" for="cm-ipw"
        ><span>{$t("cm_import_pw")}</span><input id="cm-ipw" type="password" autocomplete="off" bind:value={pw} disabled={busy} /></label
      >
    </div>
    <div class="actions">
      <button type="button" class="btn sm primary" data-cm-check disabled={busy || pw === ""} onclick={pruefen}>{$t("cm_import_check")}</button>
      <button type="button" class="btn sm" onclick={abbrechen}>{$t("cm_cancel")}</button>
    </div>
  {/if}
  {#if vorschau}
    <p data-cm-preview>
      {fill($t("cm_preview"), { call: vorschau.call, created: datum(vorschau.created), version: vorschau.app_version, parts: zahlen(vorschau.incoming) })}
    </p>
    {#if vorschau.existing}
      <p class="form-error" role="alert" data-cm-replace-warn>
        {fill($t("cm_replace_warn"), {
          call: vorschau.call,
          mails: String(vorschau.existing.mails),
          log: String(vorschau.existing.log),
          logins: String(vorschau.existing.logins),
          key: vorschau.existing.station_key ? $t("cm_replace_key") : "",
        })}
      </p>
    {/if}
    <div class="actions">
      <button type="button" class={vorschau.existing ? "btn sm danger" : "btn sm primary"} data-cm-do disabled={busy || unsaved} onclick={uebernehmen}
        >{vorschau.existing ? $t("cm_replace") : $t("cm_do_import")}</button
      >
      <button type="button" class="btn sm" onclick={abbrechen}>{$t("cm_cancel")}</button>
    </div>
  {/if}
  {#if fehler}<p class="form-error" role="alert" data-cm-error>{fehler}</p>{/if}
  {#if $importReport}
    {@const bericht = $importReport}
    <div role="status" data-cm-result>
      <p>{fill($t("cm_imported"), { call: bericht.call, safety: bericht.safety })}</p>
      {#each bericht.notes as n}<p class="note">{engineText(n, $t)}</p>{/each}
      {#if bericht.needs_ports}
        <p class="note">{$t("cm_needs_ports")}</p>
      {/if}
      <div class="actions">
        {#if bericht.needs_ports}
          <button type="button" class="btn sm" data-cm-ports onclick={() => onports(bericht.call)}>{$t("cm_assign_ports")}</button>
        {/if}
        <button type="button" class="btn sm" data-cm-result-close onclick={() => importReport.set(null)}>{$t("close")}</button>
      </div>
    </div>
  {/if}
</div>
