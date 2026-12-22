<script lang="ts">
  import { errText } from "../../lib/engineText";
  import { open } from "@tauri-apps/plugin-dialog";
  import SwitchRow from "./SwitchRow.svelte";
  import { t, fill } from "../../lib/i18n";
  import { changeSettings, settings } from "../../lib/stores";
  import { defaultDownloadDir, type TransferSettings } from "../../lib/api";

  const STANDARD: TransferSettings = { download_dir: "", autobin_receive: true };
  let tr = $derived<TransferSettings>({ ...STANDARD, ...($settings?.transfer ?? {}) });
  let standardPfad = $state("");
  let fehler = $state("");

  $effect(() => {
    defaultDownloadDir()
      .then((p) => (standardPfad = p))
      .catch(() => (standardPfad = ""));
  });

  function aendern(f: (x: TransferSettings) => TransferSettings): void {
    void changeSettings((s) => ({ ...s, transfer: f({ ...STANDARD, ...(s.transfer ?? {}) }) }));
  }

  /** Absolut: `C:\…`, `C:/…`, `\\server\…` bzw. `/…` (Linux). */
  function absolut(p: string): boolean {
    return /^([A-Za-z]:[\\/]|[\\/])/.test(p);
  }

  function ordnerSetzen(v: string): void {
    const d = v.trim();
    if (d && !absolut(d)) {
      // Relativ hinge vom Arbeitsordner ab; die Engine nähme den Standard.
      fehler = $t("tr_dir_relative");
      return;
    }
    fehler = "";
    if (d !== tr.download_dir) aendern((x) => ({ ...x, download_dir: d }));
  }

  async function auswaehlen(): Promise<void> {
    fehler = "";
    try {
      const p = await open({ directory: true, multiple: false, defaultPath: tr.download_dir || standardPfad || undefined });
      if (typeof p === "string") ordnerSetzen(p);
    } catch (e) {
      fehler = errText(e);
    }
  }
</script>

<div class="panel-h">
  <h2 class="page-h">{$t("set_transfer")}</h2>
  <p>{$t("tr_desc")}</p>
</div>

{#if $settings}
  <div class="form-grid">
    <label class="field"
      ><span>{$t("tr_dir")}</span>
      <div style="display:flex;gap:8px;align-items:center">
        <input
          type="text"
          id="tr-dir"
          class="mono"
          style="flex:1;min-width:0"
          autocomplete="off"
          spellcheck="false"
          placeholder={standardPfad}
          value={tr.download_dir}
          onchange={(e) => ordnerSetzen(e.currentTarget.value)}
        />
        <button type="button" class="btn sm" data-testid="tr-choose" onclick={() => void auswaehlen()}>{$t("tr_dir_choose")}</button>
        {#if tr.download_dir}
          <button type="button" class="btn ghost sm" data-testid="tr-reset" onclick={() => ordnerSetzen("")}>{$t("tr_dir_reset")}</button>
        {/if}
      </div>
      <small data-testid="tr-default">{fill($t("tr_dir_default"), { path: standardPfad })}</small></label
    >
  </div>
  {#if fehler}<div class="banner-err" role="alert">{fehler}</div>{/if}
  <div class="card" style="margin-top:14px">
    <SwitchRow
      id="tr-autobin"
      title={$t("tr_autobin")}
      sub={$t("tr_autobin_sub")}
      checked={tr.autobin_receive}
      onchange={(v) => aendern((x) => ({ ...x, autobin_receive: v }))}
    />
  </div>
{/if}
