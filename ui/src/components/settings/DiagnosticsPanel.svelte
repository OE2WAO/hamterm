<script lang="ts">
  import { errText } from "../../lib/engineText";
  import { save } from "@tauri-apps/plugin-dialog";
  import SwitchRow from "./SwitchRow.svelte";
  import { t } from "../../lib/i18n";
  import { capturing, changeSettings, settings, showNotice } from "../../lib/stores";
  import { createDiagnostics, openDataFolder, startCapture, stopCapture, type DiagnosticsSettings } from "../../lib/api";

  const STUFEN: { v: DiagnosticsSettings["log_level"]; label: string }[] = [
    { v: "error", label: "dg_level_error" },
    { v: "warn", label: "dg_level_warn" },
    { v: "info", label: "dg_level_info" },
    { v: "debug", label: "dg_level_debug" },
  ];
  const DIR_KEY = "hamterm.diagnosticsDir";

  let captures = $state(false);
  let busy = $state(false);
  let capBusy = $state(false);
  let fehler = $state("");

  const msg = errText;

  function heute(): string {
    const d = new Date();
    const p = (n: number) => String(n).padStart(2, "0");
    return `${d.getFullYear()}-${p(d.getMonth() + 1)}-${p(d.getDate())}`;
  }
  function lesenDir(): string {
    try {
      return localStorage.getItem(DIR_KEY) ?? "";
    } catch {
      return "";
    }
  }
  function merkenDir(pfad: string): void {
    const i = Math.max(pfad.lastIndexOf("/"), pfad.lastIndexOf("\\"));
    if (i <= 0) return;
    try {
      localStorage.setItem(DIR_KEY, pfad.slice(0, i));
    } catch {
      /* ohne Speicher geht es auch */
    }
  }

  function stufe(v: DiagnosticsSettings["log_level"]): void {
    void changeSettings((s) => ({ ...s, diagnostics: { ...s.diagnostics, log_level: v } }));
  }

  async function mitschnitt(): Promise<void> {
    if (capBusy) return;
    capBusy = true;
    try {
      if ($capturing) {
        await stopCapture();
        capturing.set(false);
        showNotice("notice_capture_stopped");
      } else {
        const pfad = await startCapture();
        capturing.set(true);
        showNotice("notice_capture_started", { path: pfad });
      }
    } catch (e) {
      showNotice("notice_capture_failed", { error: msg(e) });
    } finally {
      capBusy = false;
    }
  }

  function ordner(): void {
    openDataFolder("logs").catch((e) => (fehler = msg(e)));
  }

  async function paket(): Promise<void> {
    fehler = "";
    busy = true;
    try {
      const dir = lesenDir();
      const name = `hamterm-diagnose-${heute()}.zip`;
      const pfad = await save({
        defaultPath: dir ? `${dir}/${name}` : name,
        filters: [{ name: "ZIP", extensions: ["zip"] }],
      });
      if (!pfad) return;
      await createDiagnostics(pfad, captures);
      merkenDir(pfad);
      showNotice("dg_created", { path: pfad });
    } catch (e) {
      fehler = msg(e);
    } finally {
      busy = false;
    }
  }
</script>

<div class="panel-h">
  <h2 class="page-h">{$t("set_diagnostics")}</h2>
  <p>{$t("dg_desc")}</p>
</div>

{#if $settings}
  <div class="card">
    <h3>{$t("dg_log")}</h3>
    <div class="field">
      <label for="dg-level">{$t("dg_level")}</label>
      <select id="dg-level" value={$settings.diagnostics.log_level} onchange={(e) => stufe(e.currentTarget.value as DiagnosticsSettings["log_level"])}>
        {#each STUFEN as s (s.v)}
          <option value={s.v}>{$t(s.label)}</option>
        {/each}
      </select>
    </div>
    <p class="note">{$t("dg_level_hint")}</p>
    <div>
      <button type="button" class="btn" data-dg-folder onclick={ordner}>{$t("dg_open_logs")}</button>
    </div>
  </div>

  <div class="card">
    <h3>{$t("dg_capture")}</h3>
    <p>{$t("dg_capture_desc")}</p>
    <div>
      <button type="button" class="btn" class:primary={$capturing} data-dg-capture disabled={capBusy} aria-pressed={$capturing} onclick={mitschnitt}
        >{$capturing ? $t("dg_capture_stop") : $t("dg_capture_start")}</button
      >
    </div>
  </div>

  <div class="card">
    <h3>{$t("dg_package")}</h3>
    <p>{$t("dg_package_desc")}</p>
    <SwitchRow
      id="dg-captures"
      title={$t("dg_include_captures")}
      sub={$t("dg_include_captures_sub")}
      checked={captures}
      disabled={busy}
      onchange={(v) => (captures = v)}
    />
    {#if fehler}<p class="form-error" role="alert">{fehler}</p>{/if}
    <div>
      <button type="button" class="btn primary" data-dg-package disabled={busy} onclick={paket}>{$t("dg_package_btn")}</button>
    </div>
  </div>
{/if}
