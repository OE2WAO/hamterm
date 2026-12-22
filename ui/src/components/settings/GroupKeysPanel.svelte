<script lang="ts">
  import { errText } from "../../lib/engineText";
  import { onMount } from "svelte";
  import { open, save } from "@tauri-apps/plugin-dialog";
  import { t, fill } from "../../lib/i18n";
  import {
    createGroupKey,
    deleteGroupKey,
    exportGroupKey,
    groupKeyQr,
    groupKeys,
    groupKeyText,
    importGroupKeyFile,
    importGroupKeyText,
    type GroupKeyEntry,
  } from "../../lib/api";

  const EXT = "hamterm-group";
  let liste = $state<GroupKeyEntry[]>([]);
  let name = $state("");
  let text = $state("");
  let fehler = $state("");
  let status = $state("");
  let busy = $state(false);
  // QR-Code je Kennung: nur das SVG, das unser Backend erzeugt hat (qrcode-Crate,
  // reine Rechtecke). Es wird als Bild (data:-URL) angezeigt, nie als HTML
  // eingefügt: Skripte in einem Bild laufen nicht.
  let qrId = $state<string | null>(null);
  let qrSrc = $state("");
  const msg = errText;

  async function laden(): Promise<void> {
    try {
      liste = await groupKeys();
    } catch (e) {
      fehler = msg(e);
    }
  }

  onMount(() => {
    void laden();
  });

  async function aktion(f: () => Promise<string | null>): Promise<void> {
    fehler = "";
    status = "";
    busy = true;
    try {
      const fertig = await f();
      if (fertig) status = fertig;
    } catch (e) {
      fehler = msg(e);
    } finally {
      busy = false;
    }
  }

  function anlegen(): Promise<void> {
    if (!name.trim()) {
      fehler = $t("gk_err_name");
      status = "";
      return Promise.resolve();
    }
    return aktion(async () => {
      await createGroupKey(name);
      name = "";
      await laden();
      return $t("gk_created");
    });
  }

  function textEinlesen(): Promise<void> {
    if (!text.trim()) {
      fehler = $t("gk_err_text");
      status = "";
      return Promise.resolve();
    }
    return aktion(async () => {
      await importGroupKeyText(text);
      text = "";
      await laden();
      return $t("gk_imported");
    });
  }

  function dateiEinlesen(): Promise<void> {
    return aktion(async () => {
      const pfad = await open({ filters: [{ name: $t("gk_file"), extensions: [EXT] }] });
      if (typeof pfad !== "string") return null;
      await importGroupKeyFile(pfad);
      await laden();
      return $t("gk_imported");
    });
  }

  function speichern(g: GroupKeyEntry): Promise<void> {
    return aktion(async () => {
      const pfad = await save({ defaultPath: g.file_name, filters: [{ name: $t("gk_file"), extensions: [EXT] }] });
      if (!pfad) return null;
      await exportGroupKey(g.id, pfad);
      return $t("gk_saved");
    });
  }

  async function qrUmschalten(g: GroupKeyEntry): Promise<void> {
    if (qrId === g.id) {
      qrId = null;
      qrSrc = "";
      return;
    }
    await aktion(async () => {
      const svg = await groupKeyQr(g.id);
      qrSrc = `data:image/svg+xml;charset=utf-8,${encodeURIComponent(svg)}`;
      qrId = g.id;
      return null;
    });
  }

  async function inZwischenablage(s: string): Promise<void> {
    try {
      await navigator.clipboard.writeText(s);
      return;
    } catch {
      /* Fallback unten */
    }
    const ta = document.createElement("textarea");
    ta.value = s;
    ta.setAttribute("readonly", "");
    ta.style.position = "fixed";
    ta.style.opacity = "0";
    document.body.appendChild(ta);
    ta.select();
    try {
      if (!document.execCommand("copy")) throw new Error("copy");
    } finally {
      ta.value = "";
      document.body.removeChild(ta);
    }
  }

  function kopieren(g: GroupKeyEntry): Promise<void> {
    return aktion(async () => {
      await inZwischenablage(await groupKeyText(g.id));
      return $t("gk_copied");
    });
  }

  function loeschen(g: GroupKeyEntry): Promise<void> {
    if (!window.confirm(fill($t("gk_delete_confirm"), { name: g.name }))) return Promise.resolve();
    return aktion(async () => {
      await deleteGroupKey(g.id);
      if (qrId === g.id) {
        qrId = null;
        qrSrc = "";
      }
      await laden();
      return $t("gk_deleted");
    });
  }
</script>

<h3 class="sub-h">{$t("gk_title")}</h3>
<div class="card" data-testid="gk-panel">
  <p class="gk-sub">{$t("gk_sub")}</p>
  {#if liste.length === 0}
    <p class="note" data-testid="gk-empty">{$t("gk_empty")}</p>
  {:else}
    <ul class="gk-list">
      {#each liste as g (g.id)}
        <li data-gk-id={g.id}>
          <div class="gk-head">
            <strong data-gk-name>{g.name}</strong>
            <small>{$t("gk_id")} <span class="mono">{g.id}</span></small>
            {#if g.readable === false}<span class="chip warn" data-testid="gk-unreadable">{$t("gk_unreadable")}</span>{/if}
          </div>
          <div class="row-actions">
            <button type="button" class="btn sm" data-act="save" disabled={busy || g.readable === false} onclick={() => speichern(g)}>{$t("gk_save")}</button>
            <button type="button" class="btn sm" data-act="qr" disabled={busy || g.readable === false} onclick={() => qrUmschalten(g)}>{qrId === g.id ? $t("gk_qr_hide") : $t("gk_qr")}</button>
            <button type="button" class="btn sm" data-act="copy" disabled={busy || g.readable === false} onclick={() => kopieren(g)}>{$t("gk_copy")}</button>
            <button type="button" class="btn sm" data-act="delete" disabled={busy} onclick={() => loeschen(g)}>{$t("gk_delete")}</button>
          </div>
          {#if qrId === g.id && qrSrc}
            <img class="gk-qr" data-testid="gk-qr" src={qrSrc} alt={$t("gk_qr_alt")} width="240" height="240" />
          {/if}
        </li>
      {/each}
    </ul>
  {/if}

  <div class="gk-new">
    <label
      ><span>{$t("gk_name")}</span><input id="gk-name" type="text" maxlength="64" placeholder={$t("gk_name_ph")} bind:value={name} onkeydown={(e) => e.key === "Enter" && void anlegen()} /></label
    >
    <button type="button" class="btn" id="gk-create" disabled={busy} onclick={anlegen}>{$t("gk_create")}</button>
  </div>

  <div class="gk-new">
    <label
      ><span>{$t("gk_import_text")}</span><input id="gk-text" type="text" autocomplete="off" spellcheck="false" placeholder={$t("gk_import_ph")} bind:value={text} onkeydown={(e) => e.key === "Enter" && void textEinlesen()} /></label
    >
    <button type="button" class="btn" id="gk-import-text" disabled={busy} onclick={textEinlesen}>{$t("gk_import_text")}</button>
    <button type="button" class="btn" id="gk-import-file" disabled={busy} onclick={dateiEinlesen}>{$t("gk_import_file")}</button>
  </div>

  {#if fehler}<p class="form-error" role="alert" data-testid="gk-error">{fehler}</p>{/if}
  {#if status}<span class="chip acc" role="status" data-testid="gk-status">{status}</span>{/if}
</div>

<style>
  .sub-h { margin: 18px 0 8px; font-size: 14px; }
  .gk-sub { margin: 0 0 10px; color: var(--muted); font-size: 12.5px; }
  .gk-list { list-style: none; margin: 0 0 12px; padding: 0; display: grid; gap: 10px; }
  .gk-head { display: flex; gap: 10px; align-items: baseline; flex-wrap: wrap; }
  .row-actions { display: flex; gap: 6px; flex-wrap: wrap; margin-top: 6px; }
  .gk-qr { display: block; margin-top: 8px; background: #fff; padding: 4px; border-radius: 6px; max-width: 100%; height: auto; }
  .gk-new { display: flex; gap: 8px; align-items: flex-end; flex-wrap: wrap; margin-top: 10px; }
  .gk-new label { display: grid; gap: 4px; flex: 1 1 220px; }
</style>
