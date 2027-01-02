<script lang="ts">
  // OPTIONEN → APRS: Hauptschalter, eigene Station, Bake.
  import { onMount } from "svelte";
  import SwitchRow from "./SwitchRow.svelte";
  import { errText } from "../../lib/engineText";
  import { fill, t } from "../../lib/i18n";
  import { aprsNetRelogin, aprsPasscodeCheck, renderTextPreview, revealStationSecret, setStationSecret, type AprsSettings, type Settings } from "../../lib/api";
  import {
    APRS_COMMENT_MAX,
    APRS_INTERVALS,
    APRS_PATHS,
    COMMON_SYMBOLS,
    aprsDefaults,
    aprsOwnCall,
    aprsPickPosition,
    beaconPreview,
    commentValid,
    parseLatLon,
    pathHops,
    pathValid,
    symbolOf,
  } from "../../lib/aprs";
  import AprsSymbol from "../aprs/AprsSymbol.svelte";
  import AprsSymbolDialog from "../aprs/AprsSymbolDialog.svelte";
  import { allProfiles, baseCall, lowestSsid, profileById, profileLabel } from "../../lib/ownCalls";
  import { changeSettings, settings, view } from "../../lib/stores";

  let aprs = $derived($settings?.aprs ?? aprsDefaults());
  let profiles = $derived(allProfiles($settings));
  let chosen = $derived(profileById($settings, aprs.profile));
  let base = $derived(chosen ? baseCall(chosen.entry.call) : "");
  let ownCall = $derived(aprsOwnCall($settings));
  let ssids = $derived([...(chosen?.profile.ssids ?? [])].sort((x, y) => x - y));

  /** Fehler des Speicherns (Backend prüft) und der Felder. */
  let error = $state("");
  let posError = $state(false);
  let commentError = $state(false);
  let pathError = $state("");

  function change(f: (a: AprsSettings) => AprsSettings): Promise<boolean> {
    error = "";
    return changeSettings((s: Settings) => ({ ...s, aprs: f(s.aprs ?? aprsDefaults()) }), { onError: (e) => (error = e) });
  }

  // ---- Rufzeichen und SSID ----
  async function chooseProfile(id: number): Promise<void> {
    const p = profileById($settings, id)?.profile;
    if (!p) return;
    const ssid = p.ssids.includes(aprs.ssid) ? aprs.ssid : (lowestSsid(p) ?? 0);
    // Der Passcode gilt dem Grundrufzeichen: nur bei dessen Wechsel neu prüfen (nach dem Speichern).
    if ((await change((a) => ({ ...a, profile: id, ssid }))) && base !== checkedBase) void refreshPasscode();
  }

  function chooseSsid(n: number): void {
    void change((a) => ({ ...a, ssid: n }));
  }

  // ---- Passcode (Schlüsselspeicher, Art "aprs", Schlüssel = Grundrufzeichen) ----
  /** `null` = keiner gespeichert, `undefined` = noch nicht geprüft. */
  let pcState = $state<boolean | null | undefined>(undefined);
  let pcError = $state("");
  let pcBusy = $state(false);
  /** Gespeicherter Passcode im Klartext (Anzeige im Feld). */
  let pcValue = $state("");

  /** Grundrufzeichen der letzten Prüfung. */
  let checkedBase: string | null = null;

  async function refreshPasscode(): Promise<void> {
    checkedBase = base;
    try {
      pcState = await aprsPasscodeCheck();
      pcValue = base ? ((await revealStationSecret(base, "aprs")) ?? "") : "";
      pcError = "";
    } catch (e) {
      pcState = undefined;
      pcValue = "";
      pcError = errText(e);
    }
  }

  async function storePasscode(value: string | null): Promise<void> {
    if (!base || pcBusy) return;
    pcBusy = true;
    pcError = "";
    try {
      await setStationSecret(base, "aprs", value);
      await refreshPasscode();
      // NET meldet sich mit dem neuen Passcode neu an.
      await aprsNetRelogin().catch(() => {});
    } catch (e) {
      pcError = errText(e);
    } finally {
      pcBusy = false;
    }
  }

  /** Der Passcode lebt im Schlüsselspeicher und steht im Klartext im Feld; leer entfernt ihn. */
  function passcodeChanged(el: HTMLInputElement): void {
    const v = el.value.trim();
    el.value = v;
    if (v !== pcValue) void storePasscode(v || null);
  }

  onMount(() => {
    void refreshPasscode();
  });

  // ---- Position ----
  const round5 = (v: number) => Math.round(v * 1e5) / 1e5;
  let posText = $derived(aprs.lat !== null && aprs.lon !== null ? `${round5(aprs.lat)}, ${round5(aprs.lon)}` : "");

  function positionChanged(el: HTMLInputElement): void {
    const v = el.value.trim();
    if (!v) {
      posError = false;
      if (aprs.lat !== null || aprs.lon !== null) void change((a) => ({ ...a, lat: null, lon: null }));
      return;
    }
    const p = parseLatLon(v);
    posError = p === null;
    if (!p) return;
    const lat = round5(p.lat);
    const lon = round5(p.lon);
    el.value = `${lat}, ${lon}`;
    if (lat !== aprs.lat || lon !== aprs.lon) void change((a) => ({ ...a, lat, lon }));
  }

  function pickOnMap(): void {
    aprsPickPosition.set(true);
    view.set("aprs");
  }

  // ---- Kommentar ----
  let commentLen = $state<number | null>(null);
  let shownLen = $derived(commentLen ?? [...aprs.comment].length);

  function commentChanged(el: HTMLInputElement): void {
    const v = el.value;
    commentLen = [...v].length;
    commentError = !commentValid(v);
    if (commentError) return;
    commentLen = null;
    if (v !== aprs.comment) void change((a) => ({ ...a, comment: v }));
  }

  // ---- Symbol ----
  const SYMBOL_NAMES = ["house", "car", "walker", "truck", "bike", "digi", "wx", "boat"];
  let symTable = $derived(aprs.symbol.charAt(0));
  let overlayChar = $derived(symTable === "/" || symTable === "\\" ? "" : symTable);

  function chooseSymbol(sym: string): void {
    if (sym !== aprs.symbol) void change((a) => ({ ...a, symbol: sym }));
  }

  let symOpen = $state(false);
  /** Notfallsymbol: andere Programme schlagen damit Alarm. Nicht versehentlich wählen lassen. */
  const EMERGENCY_SYMBOL = "\\!";

  // ---- Pfad ----
  let pathNorm = $derived(pathHops(aprs.path).join(","));
  let customWanted = $state(false);
  let customPath = $derived(customWanted || !(APRS_PATHS as readonly string[]).includes(pathNorm));

  function pathChosen(v: string): void {
    pathError = "";
    if (v === "custom") {
      customWanted = true;
      return;
    }
    customWanted = false;
    if (v !== pathNorm) void change((a) => ({ ...a, path: v }));
  }

  function customChanged(el: HTMLInputElement): void {
    const v = pathHops(el.value).join(",");
    if (!pathValid(el.value)) {
      pathError = fill($t("aps_path_bad"), { path: el.value.trim() });
      return;
    }
    pathError = "";
    el.value = v;
    if (v !== pathNorm) void change((a) => ({ ...a, path: v }));
  }

  // Kommentar mit ersetzten Platzhaltern (%myname% … aus STATION des Rufzeichens), wie gesendet.
  let commentShown = $state("");
  $effect(() => {
    const c = aprs.comment;
    const call = ownCall;
    commentShown = c;
    if (!c.includes("%")) return;
    renderTextPreview(c, false, call || undefined)
      .then((r) => {
        // Wie die Engine: Umlaute umschreiben, Zeilenwechsel als Leerzeichen, | und ~ fallen weg.
        const um: Record<string, string> = { ä: "ae", ö: "oe", ü: "ue", Ä: "Ae", Ö: "Oe", Ü: "Ue", ß: "ss" };
        const txt = [...r.text].map((ch) => um[ch] ?? (/[\r\n\t]/.test(ch) ? " " : /[|~]/.test(ch) ? "" : ch)).join("");
        if (aprs.comment === c) commentShown = txt;
      })
      .catch(() => {});
  });
  let preview = $derived(beaconPreview(ownCall || "N0CALL", { ...aprs, comment: [...commentShown].slice(0, APRS_COMMENT_MAX).join("") }));

  let intervals = $derived(
    (APRS_INTERVALS as readonly number[]).includes(aprs.interval_min) ? [...APRS_INTERVALS] : [...APRS_INTERVALS, aprs.interval_min].sort((x, y) => x - y),
  );
</script>

<div class="panel-h">
  <h2 class="page-h">{$t("set_aprs")}</h2>
  <p>{$t("aps_desc")}</p>
</div>

{#if $settings}
  {#if error}<p class="form-error sticky" role="alert" data-error="aprs">{error}</p>{/if}
  <section class="msec">
    <SwitchRow id="aprs-on" title={$t("aps_switch")} sub={$t("aps_switch_sub")} checked={aprs.enabled} onchange={(v) => void change((a) => ({ ...a, enabled: v }))} />
  </section>

  <section class="msec">
    <h3 class="sec-h">{$t("aps_station")}</h3>
    <div class="form-grid">
      <label class="field"
        ><span>{$t("aps_call")}</span><select id="aprs-profile" value={chosen ? String(aprs.profile) : ""} onchange={(e) => void chooseProfile(Number(e.currentTarget.value))}
          >{#if !chosen}<option value="" disabled>{$t("aps_call_none")}</option>{/if}{#each profiles as p (p.profile.id)}<option value={String(p.profile.id)}>{profileLabel(p.entry, p.profile)}</option>{/each}</select
        ></label
      >
      <label class="field"
        ><span>{$t("aps_ssid")}</span><select id="aprs-ssid" disabled={!chosen} value={String(aprs.ssid)} onchange={(e) => void chooseSsid(Number(e.currentTarget.value))}
          >{#each ssids as n (n)}<option value={String(n)}>{n === 0 ? $t("aps_ssid_none") : `-${n}`}</option>{/each}</select
        ><small>{$t("aps_ssid_hint")}</small></label
      >
      <div class="field">
        <span>{$t("aps_passcode")}</span>
        <div class="row">
          <input
            id="aprs-passcode"
            type="text"
            inputmode="numeric"
            class="mono"
            autocomplete="off"
            spellcheck="false"
            aria-label={$t("aps_passcode")}
            disabled={!base || pcBusy}
            value={pcValue}
            onchange={(e) => passcodeChanged(e.currentTarget)}
          />
          {#if pcState !== null && pcState !== undefined}<button type="button" id="aprs-passcode-remove" class="btn ghost" disabled={pcBusy} onclick={() => void storePasscode(null)}
              >{$t("lg_remove")}</button
            >{/if}
        </div>
        <small data-passcode-state class:ok={pcState === true} class:bad={pcState === false}
          >{#if !base}{$t("aps_pc_no_call")}{:else if pcState === true}{fill($t("aps_pc_ok"), { call: base })}{:else if pcState === false}{fill($t("aps_pc_bad"), { call: base })}{:else}{$t(
              "aps_pc_missing",
            )}{/if}</small
        >
        {#if pcError}<p class="form-error" role="alert">{pcError}</p>{/if}
      </div>
      <div class="field">
        <span>{$t("aps_position")}</span>
        <div class="row">
          <input id="aprs-pos" type="text" class="mono" spellcheck="false" autocomplete="off" aria-label={$t("aps_position")} value={posText} onchange={(e) => positionChanged(e.currentTarget)} />
          <button type="button" id="aprs-pick" class="btn" onclick={pickOnMap}>{$t("aps_pick")}</button>
        </div>
        {#if posError}<small class="bad" data-error="aprs-pos">{$t("aps_pos_bad")}</small>{:else}<small>{$t("aps_pos_hint")}</small>{/if}
      </div>
      <label class="field"
        ><span>{$t("aps_comment")}</span><input
          id="aprs-comment"
          type="text"
          spellcheck="false"
          autocomplete="off"
          value={aprs.comment}
          oninput={(e) => (commentLen = [...e.currentTarget.value].length)}
          onchange={(e) => commentChanged(e.currentTarget)}
        />{#if commentError}<small class="bad" data-error="aprs-comment">{fill($t("aps_comment_bad"), { max: String(APRS_COMMENT_MAX) })}</small>{:else}<small class:bad={shownLen > APRS_COMMENT_MAX}
            >{fill($t("aps_comment_count"), { n: String(shownLen), max: String(APRS_COMMENT_MAX) })}</small
          >{/if}{#if /!(EMERGENCY|EM|TESTALARM)!/i.test(aprs.comment)}<small class="bad" role="alert" data-hint="aprs-emergency-comment">{$t("aps_comment_emergency")}</small>{/if}</label
      >
      <div class="field full">
        <span>{$t("aps_symbol")}</span>
        <div class="symgrid">
          {#each COMMON_SYMBOLS as sym, i (sym)}
            <button type="button" data-sym={sym} aria-pressed={aprs.symbol === sym} title={`${$t(`aps_sym_${SYMBOL_NAMES[i]}`)} ${sym}`} onclick={() => chooseSymbol(sym)}><AprsSymbol sym={symbolOf(sym)} size={24} /></button>
          {/each}
          <button type="button" id="aprs-sym-all" title={$t("aps_sym_all")} onclick={() => (symOpen = true)}>…</button>
        </div>
        <small
          >{fill($t("aps_symbol_info"), {
            sym: overlayChar ? `\\${aprs.symbol.charAt(1)}` : aprs.symbol,
            overlay: overlayChar || $t("aps_overlay_none"),
          })}</small
        >
        {#if aprs.symbol === EMERGENCY_SYMBOL}<small class="bad lines" role="alert" data-hint="aprs-emergency-symbol">{$t("aps_sym_emergency")}</small>{/if}
      </div>
    </div>
  </section>

  <section class="msec">
    <h3 class="sec-h">{$t("aps_beacon")}</h3>
    <div class="form-grid">
      <label class="field"
        ><span>{$t("aps_interval")}</span><select id="aprs-interval" value={String(aprs.interval_min)} onchange={(e) => void change((a) => ({ ...a, interval_min: Number(e.currentTarget.value) }))}
          >{#each intervals as n (n)}<option value={String(n)}>{fill($t("aps_interval_opt"), { n: String(n) })}</option>{/each}</select
        ><small>{$t("aps_interval_hint")}</small></label
      >
      <div class="field">
        <span>{$t("aps_path")}</span>
        <select id="aprs-path" aria-label={$t("aps_path")} value={customPath ? "custom" : pathNorm} onchange={(e) => pathChosen(e.currentTarget.value)}>
          {#each APRS_PATHS as p (p)}<option value={p}>{p || $t("aps_path_none")}</option>{/each}
          <option value="custom">{$t("aps_path_custom")}</option>
        </select>
        {#if customPath}
          <input id="aprs-path-custom" type="text" class="mono" style="text-transform:uppercase" spellcheck="false" autocomplete="off" aria-label={$t("aps_path_custom")} value={pathNorm} onchange={(e) => customChanged(e.currentTarget)} />
        {/if}
        {#if pathError}<small class="bad" data-error="aprs-path">{pathError}</small>{:else}<small>{$t("aps_path_hint")}</small>{/if}
      </div>
      <div class="field full">
        <span>{$t("aps_preview")}</span>
        {#if preview}<div class="preview mono" data-testid="aprs-preview">{preview}</div>{:else}<div class="preview" data-testid="aprs-preview-none">{$t("aps_preview_none")}</div>{/if}
      </div>
    </div>
    <p class="mhint callout">{$t("aps_beacon_note")}</p>
    <SwitchRow id="aprs-answer-queries" title={$t("aps_queries")} sub={$t("aps_queries_sub")} checked={aprs.answer_queries} onchange={(v) => void change((a) => ({ ...a, answer_queries: v }))} />
    <SwitchRow id="aprs-emergency" title={$t("aps_emergency")} sub={$t("aps_emergency_sub")} checked={aprs.emergency_alert} onchange={(v) => void change((a) => ({ ...a, emergency_alert: v }))} />
  </section>

  {#if symOpen}<AprsSymbolDialog symbol={aprs.symbol} onapply={chooseSymbol} onclose={() => (symOpen = false)} />{/if}
{/if}

<style>
  .msec{margin-bottom:22px}
  /* Fehler des Speicherns bleibt beim Scrollen sichtbar. */
  .sticky{position:sticky; top:0; z-index:5; margin-bottom:12px; background:color-mix(in srgb, var(--err) 9%, var(--surface))}
  .sec-h{margin:0 0 8px; font-size:15px}
  .row{display:flex; gap:6px; align-items:center}
  .row input{flex:1; min-width:0}
  small.ok{color:var(--ok)}
  small.bad{color:var(--err)}
  /* Zeilenumbruch aus dem Text übernehmen. */
  .lines{white-space:pre-line}
  .symgrid{display:flex; gap:4px; flex-wrap:wrap; margin-top:4px}
  .symgrid button{width:32px; height:32px; border:1px solid var(--line); border-radius:7px; background:var(--surface-2); color:var(--fg); font-size:15px; cursor:pointer; padding:0}
  .symgrid button[aria-pressed="true"]{border-color:var(--accent); background:var(--accent-soft)}
  .preview{padding:6px 8px; background:var(--surface-2); border-radius:7px; overflow-wrap:anywhere; font-size:12.5px}
  .callout{margin-top:12px; padding:10px 12px; border:1px dashed var(--accent); border-radius:8px; background:var(--accent-soft); color:var(--fg)}
</style>
