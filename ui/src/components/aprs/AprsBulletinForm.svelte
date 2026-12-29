<script lang="ts">
  // Formular „Neues Bulletin“: Eingabe, Vorschau aus der Engine (genau das, was hinausgeht), Senden.
  import "./aprsOwn.css";
  import { aprsBulletinPreview, aprsBulletinSend, type BulletinOutLine, type OwnBulletinKind } from "../../lib/api";
  import {
    addressOf,
    bulletinDraft,
    defaultRepeat,
    idsOf,
    nextFreeId,
    ownBulletins,
    takenAddresses,
    type BulletinDraft,
  } from "../../lib/aprsOwnBulletins";
  import { errText } from "../../lib/engineText";
  import { fill, t } from "../../lib/i18n";

  let { draft, rfUsable, netUsable }: { draft: BulletinDraft; rfUsable: boolean; netUsable: boolean } = $props();

  const KINDS = ["general", "announce", "group"] as const;
  const REPEATS = ["once", "min20", "hourly"] as const;
  const WAYS = ["rf", "net", "both"] as const;

  let c = $derived(draft.content);
  let taken = $derived(takenAddresses($ownBulletins, draft.edit));
  let lines = $state<BulletinOutLine[]>([]);
  let problem = $state("empty");
  let error = $state("");
  let busy = $state(false);

  const change = (d: Partial<BulletinDraft>): void => bulletinDraft.set({ ...draft, ...d });
  const content = (d: Partial<BulletinDraft["content"]>): void => change({ content: { ...c, ...d } });

  function setKind(kind: OwnBulletinKind): void {
    if (kind === c.kind) return;
    change({ content: { ...c, kind, first: nextFreeId(kind, c.group, taken) }, repeat: defaultRepeat(kind) });
  }

  function setGroup(el: HTMLInputElement): void {
    const group = el.value.toUpperCase().replace(/[^A-Z0-9-]/g, "");
    el.value = group;
    content({ group, first: taken.has(addressOf(c.kind, group, c.first)) ? nextFreeId(c.kind, group, taken) : c.first });
  }

  // Eine ältere, später eintreffende Antwort überschreibt keine neuere.
  let seq = 0;
  $effect(() => {
    const mine = ++seq;
    aprsBulletinPreview({ ...c }).then(
      (l) => {
        if (mine !== seq) return;
        lines = l;
        problem = "";
      },
      (e) => {
        if (mine !== seq) return;
        lines = [];
        problem = String(e);
      },
    );
  });

  let clash = $derived(lines.find((l) => taken.has(l.addr))?.addr ?? "");
  let wayOk = $derived((draft.way === "net" || rfUsable) && (draft.way === "rf" || netUsable));
  const wayHint = (w: (typeof WAYS)[number]): string =>
    w !== "net" && !rfUsable ? $t("aprs_route_rf_hint") : w !== "rf" && !netUsable ? $t("aprs_route_net_off") : "";

  async function send(): Promise<void> {
    if (busy) return;
    busy = true;
    error = "";
    const { edit, ...spec } = draft;
    try {
      await aprsBulletinSend(spec, edit);
      bulletinDraft.set(null);
    } catch (e) {
      error = errText(e);
    } finally {
      busy = false;
    }
  }
</script>

<div class="aprs-form" data-slot="aprs-bulletin-form">
  <h3>{$t(draft.edit === null ? "aprs_own_new" : "aprs_own_edit_title")}</h3>
  <div class="scroll">
    <div>
      <div class="lbl">{$t("aprs_own_kind")}</div>
      <div class="chips" role="group" aria-label={$t("aprs_own_kind")}>
        {#each KINDS as k (k)}<button type="button" data-kind={k} aria-pressed={c.kind === k} disabled={draft.edit !== null} onclick={() => setKind(k)}
            >{$t(`aprs_own_kind_${k}`)}</button
          >{/each}
      </div>
    </div>
    <div class="two">
      {#if c.kind === "group"}
        <label>{$t("aprs_own_group")}<input id="bln-group" type="text" maxlength="5" autocomplete="off" value={c.group} disabled={draft.edit !== null} oninput={(e) => setGroup(e.currentTarget)} /></label>
      {/if}
      <label
        >{$t("aprs_own_id")}<select id="bln-id" value={c.first} disabled={draft.edit !== null} onchange={(e) => content({ first: e.currentTarget.value })}>
          {#each idsOf(c.kind) as i (i)}<option value={i} disabled={taken.has(addressOf(c.kind, c.group, i))}>{i}</option>{/each}
        </select></label
      >
    </div>
    <label
      >{$t("aprs_own_text")}
      <!-- svelte-ignore a11y_autofocus -->
      <textarea id="bln-text" rows="4" maxlength="670" autofocus value={c.text} oninput={(e) => content({ text: e.currentTarget.value })}></textarea></label
    >
    <label class="check"><input id="bln-exercise" type="checkbox" checked={c.exercise} onchange={(e) => content({ exercise: e.currentTarget.checked })} /><span>{$t("aprs_own_exercise")}</span></label>
    <div>
      <div class="lbl">{$t("aprs_own_preview")}</div>
      <div class="preview" data-testid="bln-preview" aria-live="polite">
        {#each lines as l (l.addr)}<div><b>{l.addr}</b> {l.text}</div>{:else}<span class="hint">{$t(problem === "too_long" ? "aprs_own_too_long" : problem === "group" ? "aprs_own_group_missing" : "aprs_own_empty")}</span>{/each}
      </div>
      {#if clash}<div class="bad" role="alert">{fill($t("aprs_own_clash"), { addr: clash })}</div>{/if}
      <div class="hint">{lines.length > 1 ? fill($t("aprs_own_split"), { n: String(lines.length) }) : $t("aprs_own_limit")}</div>
    </div>
    <label
      >{$t("aprs_own_repeat")}<select id="bln-repeat" value={draft.repeat} onchange={(e) => change({ repeat: e.currentTarget.value as BulletinDraft["repeat"] })}>
        {#each REPEATS as r (r)}<option value={r}>{$t(`aprs_own_repeat_${r}`)}</option>{/each}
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
  </div>
  {#if error}<div class="bad err" role="alert">{error}</div>{/if}
  <div class="acts">
    <!-- Immer sichtbar, auch bei kleinem Fenster. -->
    <div class="hint note">{$t("aprs_own_note")}</div>
    <button type="button" class="p" data-testid="bln-send" disabled={busy || !lines.length || !!clash || !wayOk} onclick={send}>{$t("aprs_own_send")}</button>
    <button type="button" data-testid="bln-cancel" onclick={() => bulletinDraft.set(null)}>{$t("cancel")}</button>
  </div>
</div>
