<script lang="ts">
  // Formular „Objekt setzen“: Vorlage, Position über die Karte, Vorschau aus der Engine, Senden.
  import "./aprsOwn.css";
  import { aprsObjectPreview, aprsObjectSend, type ObjectPreview } from "../../lib/api";
  import { aprsOwnCall, aprsStations, parseLatLon, symbolName, symbolOf, type Position } from "../../lib/aprs";
  import { cleanName, freeName, nameOwner, objectDraft, ownNameTaken, ownObjects, placeDraft, raisesAlarm, TEMPLATES, type ObjectDraft, type Template } from "../../lib/aprsObjects";
  import { errText } from "../../lib/engineText";
  import { fill, t } from "../../lib/i18n";
  import { settings } from "../../lib/stores";
  import { fmtCoord, units } from "../../lib/units";
  import AprsSymbol from "./AprsSymbol.svelte";
  import AprsSymbolDialog from "./AprsSymbolDialog.svelte";

  let { draft, own, rfUsable, netUsable }: { draft: ObjectDraft; own: Position | null; rfUsable: boolean; netUsable: boolean } = $props();

  const REPEATS = ["once", "min10", "min30", "always"] as const;
  const WAYS = ["rf", "net", "both"] as const;
  const KINDS = ["object", "item"] as const;

  let c = $derived(draft.content);
  let ownCall = $derived(aprsOwnCall($settings));
  let preview = $state<ObjectPreview | null>(null);
  let problem = $state("");
  let error = $state("");
  let posError = $state(false);
  let busy = $state(false);
  let symOpen = $state(false);

  const change = (d: Partial<ObjectDraft>): void => objectDraft.set({ ...draft, ...d });
  const content = (d: Partial<ObjectDraft["content"]>): void => change({ content: { ...c, ...d } });

  const taken = (name: string): boolean => ownNameTaken($ownObjects, name, draft.edit) || nameOwner($aprsStations, name, ownCall) !== null;

  function choose(v: Template): void {
    if (draft.edit !== null) {
      content({ symbol: v.symbol });
      return;
    }
    change({
      content: { ...c, symbol: v.symbol, kind: v.fixed ? "item" : "object", name: draft.auto || !c.name ? freeName($t(`aprs_obj_n_${v.id}`), taken) : c.name },
      repeat: v.fixed ? "always" : "min10",
    });
  }

  function setName(el: HTMLInputElement): void {
    const name = cleanName(el.value);
    el.value = name;
    change({ content: { ...c, name }, auto: name === "" });
  }

  function setPos(el: HTMLInputElement): void {
    const p = parseLatLon(el.value);
    posError = p === null && el.value.trim() !== "";
    if (!posError) content({ pos: p });
  }
  // Klick in die Karte ersetzt eine unlesbare Eingabe.
  $effect(() => {
    if (c.pos) posError = false;
  });

  // Eine ältere, später eintreffende Antwort überschreibt keine neuere.
  let seq = 0;
  $effect(() => {
    const mine = ++seq;
    aprsObjectPreview({ ...c }).then(
      (p) => {
        if (mine !== seq) return;
        preview = p;
        problem = "";
      },
      (e) => {
        if (mine !== seq) return;
        preview = null;
        problem = String(e);
      },
    );
  });

  let clash = $derived.by(() => {
    if (!c.name) return "";
    if (ownNameTaken($ownObjects, c.name, draft.edit)) return $t("aprs_obj_clash_own");
    const by = nameOwner($aprsStations, c.name, ownCall);
    return by ? fill($t("aprs_obj_clash"), { name: c.name, call: by }) : "";
  });
  let alarm = $derived(raisesAlarm(c.symbol, c.text));
  let other = $derived(c.symbol !== "" && !TEMPLATES.some((v) => v.symbol === c.symbol));
  let wayOk = $derived((draft.way === "net" || rfUsable) && (draft.way === "rf" || netUsable));
  const wayHint = (w: (typeof WAYS)[number]): string =>
    w !== "net" && !rfUsable ? $t("aprs_route_rf_hint") : w !== "rf" && !netUsable ? $t("aprs_route_net_off") : "";

  async function send(): Promise<void> {
    if (busy) return;
    busy = true;
    error = "";
    const { edit, auto: _, ...spec } = draft;
    try {
      await aprsObjectSend(spec, edit);
      objectDraft.set(null);
    } catch (e) {
      error = errText(e);
    } finally {
      busy = false;
    }
  }
</script>

<div class="aprs-form" data-slot="aprs-object-form">
  <h3>{$t(draft.edit === null ? "aprs_obj_new" : "aprs_obj_edit_title")}</h3>
  <div class="scroll">
    <div>
      <div class="lbl">{$t("aprs_obj_what")}</div>
      <div class="tpl" role="group" aria-label={$t("aprs_obj_what")}>
        {#each TEMPLATES as v (v.id)}<button type="button" data-tpl={v.id} aria-pressed={c.symbol === v.symbol} onclick={() => choose(v)}
            ><AprsSymbol sym={symbolOf(v.symbol)} size={22} /><span>{$t(`aprs_obj_t_${v.id}`)}</span></button
          >{/each}
        <button type="button" class="wide" data-testid="obj-symbol" aria-pressed={other} onclick={() => (symOpen = true)}
          >{#if other}<AprsSymbol sym={symbolOf(c.symbol)} size={22} />{/if}<span>{$t("aprs_obj_symbol")}{#if other}: {symbolName(symbolOf(c.symbol)) ?? c.symbol}{/if}</span></button
        >
      </div>
    </div>
    <label>{$t("aprs_obj_name")}<input id="obj-name" type="text" maxlength="9" autocomplete="off" spellcheck="false" value={c.name} disabled={draft.edit !== null} oninput={(e) => setName(e.currentTarget)} /></label>
    {#if clash}<div class="bad" role="alert" data-testid="obj-clash">{clash}</div>{/if}
    <div>
      <label>{$t("aprs_position")}<input id="obj-pos" type="text" autocomplete="off" spellcheck="false" placeholder={$t("aprs_obj_pos_ph")} value={c.pos ? fmtCoord(c.pos, $units.coord) : ""} onchange={(e) => setPos(e.currentTarget)} /></label>
      {#if posError}<div class="bad" role="alert">{$t("aprs_obj_pos_bad")}</div>{/if}
      {#if own}<button type="button" class="link" data-testid="obj-own-pos" onclick={() => placeDraft(own)}>{$t("aprs_obj_own_pos")}</button>{/if}
    </div>
    <label>{$t("aprs_own_text")}<input id="obj-text" type="text" maxlength="60" autocomplete="off" value={c.text} oninput={(e) => content({ text: e.currentTarget.value })} /></label>
    <label class="check"><input id="obj-exercise" type="checkbox" checked={c.exercise} onchange={(e) => content({ exercise: e.currentTarget.checked })} /><span>{$t("aprs_obj_exercise")}</span></label>
    <div>
      <div class="lbl">{$t("aprs_own_preview")}</div>
      <div class="preview" data-testid="obj-preview" aria-live="polite">{#if preview}{preview.info}{:else}<span class="hint">{$t(`aprs_obj_p_${problem || "name"}`)}</span>{/if}</div>
      {#if preview?.cut}<div class="bad" role="status">{$t("aprs_obj_cut")}</div>{/if}
      <div class="hint">{$t("aprs_obj_limit")}</div>
    </div>
    {#if alarm}<div class="bad" role="alert" data-testid="obj-alarm">{$t("aprs_obj_alarm")}</div>{/if}
    <label
      >{$t("aprs_own_repeat")}<select id="obj-repeat" value={draft.repeat} onchange={(e) => change({ repeat: e.currentTarget.value as ObjectDraft["repeat"] })}>
        {#each REPEATS as r (r)}<option value={r}>{$t(r === "once" ? "aprs_own_repeat_once" : `aprs_obj_repeat_${r}`)}</option>{/each}
      </select></label
    >
    <div>
      <div class="lbl">{$t("aprs_route_label")}</div>
      <div class="chips" role="group" aria-label={$t("aprs_route_label")}>
        {#each WAYS as w (w)}<button type="button" data-way={w} aria-pressed={draft.way === w} disabled={!!wayHint(w)} title={wayHint(w)} onclick={() => change({ way: w })}
            >{$t(w === "both" ? "aprs_own_way_both" : `aprs_route_${w}`)}</button
          >{/each}
      </div>
      {#if !wayOk}<div class="bad">{wayHint(draft.way)}</div>{/if}
    </div>
    <div>
      <div class="lbl">{$t("aprs_own_kind")}</div>
      <div class="chips" role="group" aria-label={$t("aprs_own_kind")}>
        {#each KINDS as k (k)}<button type="button" data-kind={k} aria-pressed={c.kind === k} disabled={draft.edit !== null} onclick={() => content({ kind: k })}>{$t(`aprs_obj_kind_${k}`)}</button>{/each}
      </div>
    </div>
  </div>
  {#if error}<div class="bad err" role="alert">{error}</div>{/if}
  <div class="acts">
    <!-- Immer sichtbar, auch bei kleinem Fenster. -->
    <div class="hint note">{$t("aprs_obj_note")}</div>
    <button type="button" class="p" data-testid="obj-send" disabled={busy || !preview || !!clash || posError || !wayOk} onclick={send}>{$t(alarm ? "aprs_obj_send_anyway" : "aprs_own_send")}</button>
    <button type="button" data-testid="obj-cancel" onclick={() => objectDraft.set(null)}>{$t("cancel")}</button>
  </div>
</div>
{#if symOpen}<AprsSymbolDialog symbol={c.symbol || "/-"} emergencyHint="aprs_obj_alarm" onapply={(symbol) => content({ symbol })} onclose={() => (symOpen = false)} />{/if}

<style>
  .tpl {
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(120px, 1fr));
    gap: 5px;
  }
  .tpl button {
    display: flex;
    align-items: center;
    gap: 7px;
    min-width: 0;
    min-height: 32px;
    border: 1px solid var(--line);
    background: var(--surface-2);
    color: var(--fg);
    border-radius: 8px;
    padding: 3px 8px;
    font-size: 12.5px;
    text-align: left;
    cursor: pointer;
  }
  .tpl .wide {
    grid-column: 1 / -1;
  }
  .tpl button[aria-pressed="true"] {
    background: var(--accent-soft);
    border-color: var(--accent);
    color: var(--accent);
  }
  .tpl span {
    min-width: 0;
    overflow-wrap: anywhere;
  }
  .link {
    border: 0;
    background: none;
    padding: 4px 0 0;
    color: var(--accent);
    font-size: 12px;
    cursor: pointer;
  }
</style>
