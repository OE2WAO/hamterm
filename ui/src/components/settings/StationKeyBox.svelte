<script lang="ts">
  // Stationsschlüssel eines eigenen Rufzeichens: Fingerabdruck, Export, Import, Wechsel.
  import { errText } from "../../lib/engineText";
  import SwitchRow from "./SwitchRow.svelte";
  import { t, fill, lang } from "../../lib/i18n";
  import { settings } from "../../lib/stores";
  import { MIN_FILE_PW } from "../../lib/ownCalls";
  import { open, save } from "@tauri-apps/plugin-dialog";
  import { dateStyle, fmtDate } from "../../lib/datetime";
  import {
    exportStationKey,
    importStationKey,
    rotateStationKey,
    stationKeyFileProtected,
    stationKeyInfo,
    type StationKeyInfo,
  } from "../../lib/api";

  /** Gespeichertes Grundrufzeichen; leer = noch keins gespeichert. */
  let { call }: { call: string } = $props();

  const KEY_EXT = "hamterm-key";
  const MIN_PW = MIN_FILE_PW;
  let schluessel = $state<StationKeyInfo | null>(null);
  /** Export mit Passwort schützen (Standard aus: Datei selbst sicher verwahren). */
  let kschutz = $state(false);
  let kpw = $state("");
  let kpw2 = $state("");
  let kfehler = $state("");
  let kstatus = $state("");
  let kbusy = $state(false);
  const kmsg = errText;

  async function schluesselLaden(c: string): Promise<void> {
    if (!c) {
      schluessel = null;
      return;
    }
    try {
      const info = await stationKeyInfo(c);
      if (c !== call) return;
      schluessel = info;
      kfehler = "";
    } catch (e) {
      if (c !== call) return;
      schluessel = null;
      kfehler = kmsg(e);
    }
  }

  // Bei jedem (gespeicherten) Rufzeichen neu laden.
  $effect(() => {
    const c = call;
    kstatus = "";
    void schluesselLaden(c);
  });

  async function schluesselAktion(f: () => Promise<string | null>): Promise<void> {
    kfehler = "";
    kstatus = "";
    kbusy = true;
    try {
      const fertig = await f();
      if (fertig) kstatus = fertig;
    } catch (e) {
      kfehler = kmsg(e);
    } finally {
      kbusy = false;
    }
  }

  function exportieren(): Promise<void> {
    kstatus = "";
    if (kschutz && [...kpw].length < MIN_PW) {
      kfehler = $t("st_key_err_short");
      return Promise.resolve();
    }
    if (kschutz && kpw !== kpw2) {
      kfehler = $t("st_key_err_mismatch");
      return Promise.resolve();
    }
    const c = call;
    return schluesselAktion(async () => {
      const pfad = await save({ defaultPath: `${c}.${KEY_EXT}`, filters: [{ name: $t("st_key_file"), extensions: [KEY_EXT] }] });
      if (!pfad) return null;
      await exportStationKey(c, pfad, kschutz ? kpw : null);
      kpw = "";
      kpw2 = "";
      return $t("st_key_exported");
    });
  }

  function importieren(): Promise<void> {
    kstatus = "";
    const c = call;
    return schluesselAktion(async () => {
      const pfad = await open({ filters: [{ name: $t("st_key_file"), extensions: [KEY_EXT] }] });
      if (typeof pfad !== "string") return null;
      // Geschützte Datei ohne Passwort: Feld zeigen und darum bitten.
      const geschuetzt = await stationKeyFileProtected(pfad);
      if (geschuetzt && kpw === "") {
        kschutz = true;
        throw new Error($t("st_key_err_pw_file"));
      }
      // Ein vorhandener Schlüssel wird ersetzt: Gegenstellen melden dann „strittig“.
      if (schluessel && !window.confirm($t("st_key_import_confirm"))) return null;
      schluessel = await importStationKey(c, pfad, geschuetzt ? kpw : null);
      kpw = "";
      kpw2 = "";
      return $t("st_key_imported");
    });
  }

  function neuErzeugen(): Promise<void> {
    if (!window.confirm($t("st_key_rotate_confirm"))) return Promise.resolve();
    const c = call;
    return schluesselAktion(async () => {
      schluessel = await rotateStationKey(c);
      return $t("st_key_rotated");
    });
  }
</script>

<section class="key-box" aria-labelledby="k-h" data-station-key>
  <h3 id="k-h">{$t("st_key")}</h3>
  <p>{$t("st_key_sub")}</p>
  {#if !call}
    <p class="note">{$t("st_key_no_call")}</p>
  {:else}
    {#if schluessel}
      <p>
        {$t("st_key_fp")}: <span class="mono" data-key-fp>{schluessel.fingerprint}</span>
        <small>{fill($t("st_key_created"), { date: fmtDate(schluessel.created_ms, dateStyle($settings?.ui.date_format, $lang)) })}</small>
      </p>
    {/if}
    <SwitchRow
      id="k-protect"
      title={$t("st_key_protect")}
      sub={$t(kschutz ? "st_key_protect_on" : "st_key_protect_off")}
      checked={kschutz}
      disabled={kbusy}
      onchange={(v) => (kschutz = v)}
    />
    {#if kschutz}<div class="form-grid">
        <label class="field" for="k-pw"
          ><span>{$t("st_key_pw")}</span><input
            id="k-pw"
            type="password"
            autocomplete="new-password"
            minlength={MIN_PW}
            bind:value={kpw}
            disabled={kbusy}
          /><small>{$t("st_key_pw_hint")}</small></label
        >
        <label class="field" for="k-pw2"
          ><span>{$t("st_key_pw2")}</span><input
            id="k-pw2"
            type="password"
            autocomplete="new-password"
            bind:value={kpw2}
            disabled={kbusy}
          /></label
        >
      </div>{/if}
    {#if kfehler}<p class="form-error" role="alert" data-key-error>{kfehler}</p>{/if}
    <div class="actions">
      <button type="button" class="btn sm" id="k-export" disabled={kbusy} onclick={exportieren}>{$t("st_key_export")}</button>
      <button type="button" class="btn sm" id="k-import" disabled={kbusy} onclick={importieren}>{$t("st_key_import")}</button>
      <button type="button" class="btn sm" id="k-rotate" disabled={kbusy} onclick={neuErzeugen}>{$t("st_key_rotate")}</button>
      {#if kstatus}<span class="chip acc" role="status">{kstatus}</span>{/if}
    </div>
  {/if}
</section>
