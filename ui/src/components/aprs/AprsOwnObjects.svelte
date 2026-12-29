<script lang="ts">
  // „Deine Objekte“ über der Stationsliste: laufende, angehaltene und beendete eigene Objekte.
  import "./aprsOwn.css";
  import { aprsObjectAction, type AprsPosition, type OwnObject } from "../../lib/api";
  import { symbolOf } from "../../lib/aprs";
  import { restText } from "../../lib/aprsOwnBulletins";
  import { heldObjects, newObjectDraft, objectDraft, ownObjects } from "../../lib/aprsObjects";
  import { dateStyle, fmtDate, fmtTime } from "../../lib/datetime";
  import { errText } from "../../lib/engineText";
  import { fill, lang, t } from "../../lib/i18n";
  import { clock, settings } from "../../lib/stores";
  import AprsSymbol from "./AprsSymbol.svelte";

  let { rfUsable, onshow }: { rfUsable: boolean; onshow: (p: AprsPosition) => void } = $props();

  let open = $state(true);
  let error = $state("");
  let stil = $derived(dateStyle($settings?.ui.date_format, $lang));
  const when = (ms: number): string => {
    const d = fmtDate(ms, stil);
    return d === fmtDate($clock, stil) ? fmtTime(ms, stil) : `${d} ${fmtTime(ms, stil)}`;
  };

  /** Fällig, aber nichts ging hinaus (auch wenn APRS gar nicht senden kann). */
  const stuck = (o: OwnObject): boolean => (o.state === "running" || o.state === "ending") && (o.waiting || o.next_ms < $clock - 15_000);
  const failed = (o: OwnObject): boolean => o.state === "done" && o.last_ms === null;
  /** Bei anderen Stationen kann es stehen: Beenden löscht es dort. */
  const onAir = (o: OwnObject): boolean => o.last_ms !== null && o.state !== "ending";

  function status(o: OwnObject): string {
    if (o.state === "held") return $t("aprs_own_held");
    if (failed(o)) return $t("aprs_own_failed");
    if (o.state === "done") return fill($t(o.spec.repeat === "once" ? "aprs_own_sent" : "aprs_own_ended"), { time: when(o.last_ms!) });
    if (o.state === "ending") return `${fill($t("aprs_obj_ending"), { n: String(o.kills) })}${stuck(o) ? ` · ${$t("aprs_own_waiting")}` : ""}`;
    if (stuck(o)) return $t("aprs_own_waiting");
    if (o.last_ms === null) return $t("aprs_own_sending");
    const time = when(o.next_ms);
    return o.until_ms === null ? fill($t("aprs_obj_next_always"), { time }) : fill($t("aprs_own_next"), { time, rest: restText(o.until_ms - $clock) });
  }

  function way(o: OwnObject): string {
    const [rf, net] = [$t("aprs_route_rf"), $t("aprs_route_net")];
    if (o.spec.way !== "both") return o.spec.way === "rf" ? rf : net;
    // Ging die letzte Aussendung nur über einen Weg hinaus, soll man das sehen.
    if (o.last_ms !== null && o.sent_rf !== o.sent_net) return fill($t("aprs_own_only"), { way: o.sent_rf ? rf : net });
    return `${rf} + ${net}`;
  }

  async function act(ids: number[], action: "now" | "resume" | "end"): Promise<void> {
    error = "";
    for (const id of ids) {
      try {
        await aprsObjectAction(id, action);
      } catch (e) {
        error = errText(e);
      }
    }
  }

  /** Ändern bzw. Beendetes neu setzen (gleicher Name, es löst das alte ab). */
  const edit = (o: OwnObject): void => objectDraft.set({ ...o.spec, content: { ...o.spec.content, name: o.name }, edit: o.state === "done" ? null : o.id, auto: false });
</script>

<div class="aprs-own">
  <div class="new"><button type="button" data-testid="aprs-obj-new" onclick={() => objectDraft.set(newObjectDraft(rfUsable ? "rf" : "net"))}>+ {$t("aprs_obj_new")}</button></div>
  {#if $heldObjects.length}
    <div class="ask" role="alert" data-testid="obj-held">
      <b>{$t("aprs_obj_ask")}</b>
      <div>{$t("aprs_obj_ask_sub")}</div>
      <div class="acts">
        <button type="button" class="p" data-testid="obj-resume" onclick={() => act($heldObjects.map((o) => o.id), "resume")}>{$t("aprs_own_resume")}</button>
        <button type="button" data-testid="obj-end-held" onclick={() => act($heldObjects.map((o) => o.id), "end")}>{$t("aprs_own_end")}</button>
      </div>
    </div>
  {/if}
  {#if error}<div class="err" role="alert">{error}</div>{/if}
  {#if $ownObjects.length}
    <button type="button" class="head" aria-expanded={open} onclick={() => (open = !open)}>{$t("aprs_obj_title")}<span>{$ownObjects.length}</span></button>
    {#if open}<div class="cards" data-testid="aprs-obj-own">
        {#each $ownObjects as o (o.id)}
          <article data-id={o.id} class:done={o.state === "done"}>
            <button type="button" class="name" title={$t("aprs_on_map")} onclick={() => o.spec.content.pos && onshow(o.spec.content.pos)}><AprsSymbol sym={symbolOf(o.spec.content.symbol)} size={20} /><b>{o.name}</b></button>
            {#if o.text}<div class="tx">{o.text}</div>{/if}
            <div class="st" class:warn={stuck(o)} class:bad={failed(o)}>{status(o)} · {way(o)}</div>
            <div class="acts">
              {#if o.state !== "ending"}<button type="button" data-act="edit" onclick={() => edit(o)}>{$t(o.state === "done" ? "aprs_own_again" : "aprs_obj_edit")}</button>{/if}
              {#if o.state === "running"}<button type="button" data-act="now" onclick={() => act([o.id], "now")}>{$t("aprs_own_now")}</button>{/if}
              <button type="button" data-act="end" title={onAir(o) ? $t("aprs_obj_end_hint") : ""} onclick={() => act([o.id], "end")}>{$t(o.state === "done" && onAir(o) ? "aprs_obj_delete" : o.state === "done" || o.state === "ending" ? "aprs_own_remove" : "aprs_own_end")}</button>
            </div>
          </article>
        {/each}
      </div>{/if}
  {/if}
</div>

<style>
  .aprs-own {
    flex: 0 1 auto;
    display: flex;
    flex-direction: column;
    min-height: 0;
    max-height: 45%;
    overflow: auto;
  }
  .new {
    padding: 7px 12px;
    border-bottom: 1px solid var(--line-soft);
  }
  .new button {
    width: 100%;
    border: 1px solid var(--line);
    background: var(--surface);
    color: var(--fg);
    border-radius: 8px;
    padding: 4px 12px;
    font-weight: 600;
    font-size: 13px;
    cursor: pointer;
  }
  .head {
    display: flex;
    justify-content: space-between;
    border: 0;
    border-bottom: 1px solid var(--line-soft);
    background: var(--surface-2);
    color: var(--fg);
    padding: 6px 12px;
    font-size: 13px;
    font-weight: 600;
    text-align: left;
    cursor: pointer;
  }
  .head span {
    font-weight: 400;
    color: var(--muted);
  }
  .name {
    display: flex;
    align-items: center;
    gap: 7px;
    border: 0;
    background: none;
    color: var(--fg);
    padding: 0;
    font: 600 13px var(--font-mono);
    cursor: pointer;
  }
  .tx {
    margin-top: 3px;
    font-size: 13px;
    overflow-wrap: anywhere;
  }
</style>
