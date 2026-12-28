<script lang="ts">
  import { kindKey } from "../../lib/portStatus";
  // OPTIONEN → APRS: Hauptschalter, eigene Station, Bake, Ports, Aufbewahren.
  import { onMount } from "svelte";
  import SwitchRow from "./SwitchRow.svelte";
  import { errText } from "../../lib/engineText";
  import { fill, t } from "../../lib/i18n";
  import { aprsNetRelogin, aprsPasscodeCheck, renderTextPreview, revealStationSecret, setStationSecret, type AprsSettings, type Settings } from "../../lib/api";
  import {
    APRS_COMMENT_MAX,
    APRS_INTERVALS,
    APRS_KEEP_HOURS,
    APRS_PATHS,
    COMMON_SYMBOLS,
    aprsDefaults,
    aprsOwnCall,
    aprsPickPosition,
    netStatusText,
    beaconPreview,
    commentValid,
    parseLatLon,
    pathHops,
    pathValid,
    symbolName,
    symbolOf,
  } from "../../lib/aprs";
  import AprsSymbol from "../aprs/AprsSymbol.svelte";
  import { allProfiles, baseCall, lowestSsid, profileById, profileLabel } from "../../lib/ownCalls";
  import { aprsNet, changeSettings, loadAprsNet, settings, view } from "../../lib/stores";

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
    void loadAprsNet();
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
  /** Tooltip im Symbol-Dialog: Name (englisch wie in aprsmap) und Kürzel. */
  const symTitle = (sym: string) => {
    const n = symbolName(symbolOf(sym));
    return n ? `${n} ${sym}` : sym;
  };
  let symTable = $derived(aprs.symbol.charAt(0));
  let overlayChar = $derived(symTable === "/" || symTable === "\\" ? "" : symTable);

  function chooseSymbol(sym: string): void {
    if (sym !== aprs.symbol) void change((a) => ({ ...a, symbol: sym }));
  }

  const SYMBOL_TABLES: ["/" | "\\", string][] = [
    ["/", "aps_sym_primary"],
    ["\\", "aps_sym_alternate"],
  ];
  const CODES = Array.from({ length: 94 }, (_, i) => String.fromCharCode(33 + i));
  let symOpen = $state(false);
  let selTable = $state<"/" | "\\">("/");
  let selCode = $state("-");
  let overlay = $state("");
  let overlayError = $state(false);

  /** Notfallsymbol: andere Programme schlagen damit Alarm. Nicht versehentlich wählen lassen. */
  const EMERGENCY_SYMBOL = "\\!";
  let pickedSymbol = $derived((selTable === "\\" && overlay ? overlay : selTable) + selCode);

  function openSymbols(): void {
    selTable = symTable === "/" ? "/" : "\\";
    selCode = aprs.symbol.charAt(1) || "-";
    overlay = overlayChar;
    overlayError = false;
    symOpen = true;
  }

  function overlayChanged(el: HTMLInputElement): void {
    const v = el.value.trim().toUpperCase();
    el.value = v;
    overlayError = !/^[0-9A-Z]?$/.test(v);
    if (!overlayError) overlay = v;
  }

  function applySymbol(): void {
    if (overlayError) return;
    chooseSymbol(pickedSymbol);
    symOpen = false;
  }

  function dialogKey(e: KeyboardEvent): void {
    if (e.key === "Escape") {
      e.preventDefault();
      e.stopPropagation();
      symOpen = false;
    }
  }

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

  // ---- NET (APRS-IS) ----
  let netStatus = $derived(netStatusText($aprsNet, $t, fill));
  let netError = $state(false);

  function netServers(f: (l: AprsSettings["net_servers"]) => AprsSettings["net_servers"]): void {
    void change((a) => ({ ...a, net_servers: f(a.net_servers) }));
  }
  function netSwitch(i: number, on: boolean): void {
    netServers((l) => l.map((x, k) => (k === i ? { ...x, enabled: on } : x)));
  }
  function netMove(i: number, d: -1 | 1): void {
    netServers((l) => {
      const j = i + d;
      if (j < 0 || j >= l.length) return l;
      const n = l.slice();
      [n[i], n[j]] = [n[j], n[i]];
      return n;
    });
  }
  function netRemove(i: number): void {
    netServers((l) => l.filter((_, k) => k !== i));
  }
  function netAddrChanged(i: number, el: HTMLInputElement): void {
    const v = el.value.trim();
    if (v === aprs.net_servers[i]?.addr) return;
    netServers((l) => l.map((x, k) => (k === i ? { ...x, addr: v } : x)));
  }
  let netNewEl: HTMLInputElement | undefined = $state();
  function netAdd(el: HTMLInputElement): void {
    const v = el.value.trim();
    if (!v) return;
    el.value = "";
    netServers((l) => [...l, { addr: v, enabled: true }]);
  }
  function netRadiusChanged(el: HTMLInputElement): void {
    const v = el.value.trim();
    const n = Number(v);
    netError = v === "" || !Number.isInteger(n) || n < 1 || n > 2000;
    if (netError) return;
    if (n !== aprs.net_radius_km) void change((a) => ({ ...a, net_radius_km: n }));
  }

  // ---- Ports ----
  let ports = $derived($settings?.ports ?? []);
  function togglePort(key: "rx_ports" | "tx_ports", id: number, on: boolean): void {
    void change((a) => {
      const rest = a[key].filter((x) => x !== id);
      return { ...a, [key]: on ? [...rest, id] : rest };
    });
  }
  /** Externe Modems können weder einzelne Frames empfangen noch senden. */
  const isModem = (p: (typeof ports)[number]): boolean => p.kind.type === "external_modem";
  let unassigned = $derived(
    ports.filter((p) => !isModem(p) && aprs.tx_ports.includes(p.id) && !(chosen?.profile.ports ?? []).includes(p.id)),
  );
  let modemSelected = $derived(ports.filter((p) => isModem(p) && (aprs.rx_ports.includes(p.id) || aprs.tx_ports.includes(p.id))));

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
          <button type="button" id="aprs-sym-all" title={$t("aps_sym_all")} onclick={openSymbols}>…</button>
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

  <section class="msec">
    <h3 class="sec-h">{$t("aps_net")}</h3>
    <SwitchRow id="aprs-net-on" title={$t("aps_net_switch")} sub={$t("aps_net_switch_sub")} checked={aprs.net_enabled} onchange={(v) => void change((a) => ({ ...a, net_enabled: v }))} />
    <p class="mhint netstatus" data-net-status class:ok={$aprsNet.state === "connected" && $aprsNet.verified} class:warn={$aprsNet.state === "waiting" || $aprsNet.state === "missing" || ($aprsNet.state === "connected" && !$aprsNet.verified)}>{netStatus}</p>
    <div class="field netlist">
      <span>{$t("aps_net_servers")}</span>
      {#each aprs.net_servers as s, i (i)}
        <div class="srv" class:off={!s.enabled}>
          <span class="ord">{i + 1}</span>
          <label class="switch" title={$t("aps_net_server_switch")}
            ><input type="checkbox" data-net-switch={i} aria-label={$t("aps_net_server_switch")} checked={s.enabled} onchange={(e) => netSwitch(i, e.currentTarget.checked)} /><span></span></label
          >
          <input class="url mono" type="text" spellcheck="false" autocomplete="off" data-net-addr={i} aria-label={$t("aps_net_server")} value={s.addr} onchange={(e) => netAddrChanged(i, e.currentTarget)} />
          <span class="ops">
            <button type="button" class="btn ghost sm" data-net-up={i} title={$t("aps_net_server_up")} aria-label={$t("aps_net_server_up")} disabled={i === 0} onclick={() => netMove(i, -1)}>↑</button>
            <button type="button" class="btn ghost sm" data-net-down={i} title={$t("aps_net_server_down")} aria-label={$t("aps_net_server_down")} disabled={i === aprs.net_servers.length - 1} onclick={() => netMove(i, 1)}>↓</button>
            <button type="button" class="btn ghost sm" data-net-remove={i} title={$t("aps_net_server_remove")} aria-label={$t("aps_net_server_remove")} onclick={() => netRemove(i)}>✕</button>
          </span>
        </div>
      {/each}
      <div class="newsrc">
        <input id="aprs-net-new" class="mono" type="text" spellcheck="false" autocomplete="off" aria-label={$t("aps_net_server_add")} placeholder={$t("aps_net_server_new")} bind:this={netNewEl} onchange={(e) => netAdd(e.currentTarget)} />
        <button type="button" class="btn" data-net-add onclick={() => netNewEl && netAdd(netNewEl)}>{$t("aps_net_add_btn")}</button>
      </div>
      <small>{$t("aps_net_server_hint")}</small>
    </div>
    <div class="form-grid">
      <label class="field"
        ><span>{$t("aps_net_radius")}</span><input id="aprs-net-radius" type="number" min="1" max="2000" step="1" value={aprs.net_radius_km} onchange={(e) => netRadiusChanged(e.currentTarget)} />{#if netError}<small class="bad" data-error="aprs-net-radius"
            >{$t("aps_net_radius_hint")}</small
          >{:else}<small>{$t("aps_net_radius_hint")}</small>{/if}</label
      >
      <label class="field"
        ><span>{$t("aps_net_filter")}</span><input
          id="aprs-net-filter"
          type="text"
          class="mono"
          spellcheck="false"
          autocomplete="off"
          placeholder="-t/t"
          maxlength="200"
          value={aprs.net_filter}
          onchange={(e) => void change((a) => ({ ...a, net_filter: e.currentTarget.value.trim() }))}
        /><small>{$t("aps_net_filter_hint")}</small></label
      >
    </div>
    <SwitchRow id="aprs-net-beacon" title={$t("aps_net_beacon")} sub={$t("aps_net_beacon_sub")} checked={aprs.net_beacon} onchange={(v) => void change((a) => ({ ...a, net_beacon: v }))} />
  </section>

  <section class="msec">
    <h3 class="sec-h">{$t("aps_ports")}</h3>
    {#if ports.length === 0}
      <p class="mhint">{$t("aps_no_ports")}</p>
    {:else}
      <table class="ports">
        <thead><tr><th>{$t("aps_col_port")}</th><th>{$t("aps_col_kind")}</th><th>{$t("aps_col_rx")}</th><th>{$t("aps_col_tx")}</th></tr></thead>
        <tbody>
          {#each ports as p (p.id)}
            <tr data-port-row={p.id}>
              <td>{p.name}</td>
              <td>{$t(`po_kind_${kindKey(p.kind.type)}`)}</td>
              <td><input type="checkbox" id={`aprs-rx-${p.id}`} disabled={isModem(p) && !aprs.rx_ports.includes(p.id)} aria-label={`${$t("aps_col_rx")} ${p.name}`} checked={aprs.rx_ports.includes(p.id)} onchange={(e) => togglePort("rx_ports", p.id, e.currentTarget.checked)} /></td>
              <td><input type="checkbox" id={`aprs-tx-${p.id}`} disabled={isModem(p) && !aprs.tx_ports.includes(p.id)} aria-label={`${$t("aps_col_tx")} ${p.name}`} checked={aprs.tx_ports.includes(p.id)} onchange={(e) => togglePort("tx_ports", p.id, e.currentTarget.checked)} /></td>
            </tr>
          {/each}
        </tbody>
      </table>
      {#each modemSelected as p (p.id)}
        <p class="mhint warn" data-hint="aprs-port-modem">{fill($t("aps_port_modem"), { port: p.name })}</p>
      {/each}
      {#each unassigned as p (p.id)}
        <p class="mhint warn" data-hint="aprs-port-unassigned">{fill($t("aps_port_unassigned"), { port: p.name, call: ownCall || "–" })}</p>
      {/each}
    {/if}
  </section>

  <section class="msec">
    <h3 class="sec-h">{$t("aps_keep")}</h3>
    <div class="form-grid">
      <label class="field"
        ><span>{$t("aps_keep_label")}</span><select id="aprs-keep" value={String(aprs.keep_hours)} onchange={(e) => void change((a) => ({ ...a, keep_hours: Number(e.currentTarget.value) }))}
          >{#each APRS_KEEP_HOURS as h (h)}<option value={String(h)}>{h === 168 ? $t("aps_keep_7d") : fill($t("aps_keep_h"), { n: String(h) })}</option>{/each}</select
        ><small>{$t("aps_keep_hint")}</small></label
      >
    </div>
  </section>

  {#if symOpen}
    <!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
    <div class="modal" role="dialog" aria-modal="true" aria-labelledby="aprs-sym-title" tabindex="-1" data-testid="aprs-sym-dialog" onkeydown={dialogKey}>
      <div class="dialog symdialog">
        <header><h2 id="aprs-sym-title">{$t("aps_sym_title")}</h2></header>
        {#each SYMBOL_TABLES as [table, label] (table)}
          <div class="symtable">
            <h3 class="sec-h">{$t(label)}</h3>
            <div class="symgrid">
              {#each CODES as code (code)}
                <button
                  type="button"
                  data-sym={table + code}
                  title={symTitle(table + code)}
                  aria-pressed={selTable === table && selCode === code}
                  onclick={() => {
                    selTable = table;
                    selCode = code;
                  }}><AprsSymbol sym={symbolOf(table + code)} size={22} /></button
                >
              {/each}
            </div>
          </div>
        {/each}
        <label class="field"
          ><span>{$t("aps_overlay")}</span><input id="aprs-overlay" type="text" class="mono overlay" maxlength="1" spellcheck="false" autocomplete="off" disabled={selTable !== "\\"} value={overlay} onchange={(e) => overlayChanged(e.currentTarget)} />{#if overlayError}<small
              class="bad">{$t("aps_overlay_bad")}</small
            >{:else}<small>{$t("aps_overlay_hint")}</small>{/if}</label
        >
        {#if pickedSymbol === EMERGENCY_SYMBOL}<p class="form-error lines" role="alert" data-hint="aprs-emergency-pick">{$t("aps_sym_emergency")}</p>{/if}
        <footer class="actions end">
          <button type="button" class="btn ghost" onclick={() => (symOpen = false)}>{$t("cancel")}</button>
          <button type="button" id="aprs-sym-ok" class="btn primary" disabled={overlayError} onclick={applySymbol}>{$t(pickedSymbol === EMERGENCY_SYMBOL ? "aps_apply_anyway" : "aps_apply")}</button>
        </footer>
      </div>
    </div>
  {/if}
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
  .netstatus{margin:8px 0}
  .netstatus.ok{color:var(--ok)}
  .netstatus.warn{color:var(--warn)}
  .netlist{max-width:820px; margin:8px 0 12px}
  .srv{display:grid; grid-template-columns:22px 40px minmax(0,1fr) auto; gap:8px; align-items:center; padding:5px 0; border-top:1px dashed var(--line-soft)}
  .srv.off .url, .srv.off .ord{opacity:.45}
  .ord{color:var(--faint); font-family:var(--font-mono); font-size:12px}
  .ops{display:flex; gap:4px}
  .newsrc{display:flex; gap:6px; margin-top:8px}
  .newsrc input{flex:1; min-width:0}
  .symgrid{display:flex; gap:4px; flex-wrap:wrap; margin-top:4px}
  .symgrid button{width:32px; height:32px; border:1px solid var(--line); border-radius:7px; background:var(--surface-2); color:var(--fg); font-size:15px; cursor:pointer; padding:0}
  .symgrid button[aria-pressed="true"]{border-color:var(--accent); background:var(--accent-soft)}
  .preview{padding:6px 8px; background:var(--surface-2); border-radius:7px; overflow-wrap:anywhere; font-size:12.5px}
  .callout{margin-top:12px; padding:10px 12px; border:1px dashed var(--accent); border-radius:8px; background:var(--accent-soft); color:var(--fg)}
  .ports{width:100%; max-width:820px; border-collapse:collapse; font-size:12.5px}
  .ports th{text-align:left; color:var(--faint); font-weight:500; font-size:11px; text-transform:uppercase; letter-spacing:.06em; padding:4px 6px}
  .ports td{padding:6px; border-top:1px solid var(--line-soft)}
  .symdialog{width:min(760px, 100%)}
  .symtable .symgrid button{width:30px; height:30px; font-size:13px; font-family:var(--font-mono)}
  .overlay{width:4em}
  .actions.end{justify-content:flex-end}
</style>
