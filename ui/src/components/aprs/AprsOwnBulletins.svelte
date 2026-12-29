<script lang="ts">
  // „Deine Bulletins“: laufende, angehaltene und beendete eigene Aussendungen, immer ganz oben.
  import { aprsBulletinAction, type OwnBulletin } from "../../lib/api";
  import { bulletinDraft, heldBulletins, nextFreeId, ownBulletins, restText, takenAddresses } from "../../lib/aprsOwnBulletins";
  import { dateStyle, fmtDate, fmtTime } from "../../lib/datetime";
  import { errText } from "../../lib/engineText";
  import { fill, lang, t } from "../../lib/i18n";
  import { clock, settings } from "../../lib/stores";

  let error = $state("");
  let stil = $derived(dateStyle($settings?.ui.date_format, $lang));
  const when = (ms: number): string => {
    const d = fmtDate(ms, stil);
    return d === fmtDate($clock, stil) ? fmtTime(ms, stil) : `${d} ${fmtTime(ms, stil)}`;
  };

  /** Fällig, aber nichts ging hinaus (auch wenn APRS gar nicht senden kann). */
  const stuck = (b: OwnBulletin): boolean => b.state === "running" && (b.waiting || b.next_ms < $clock - 15_000);
  const failed = (b: OwnBulletin): boolean => b.state === "done" && b.last_ms === null;

  function status(b: OwnBulletin): string {
    if (b.state === "held") return $t("aprs_own_held");
    if (failed(b)) return $t("aprs_own_failed");
    if (b.state === "done") return fill($t(b.spec.repeat === "once" ? "aprs_own_sent" : "aprs_own_ended"), { time: when(b.last_ms!) });
    if (stuck(b)) return $t("aprs_own_waiting");
    if (b.last_ms === null) return $t("aprs_own_sending");
    return fill($t("aprs_own_next"), { time: when(b.next_ms), rest: restText(b.until_ms - $clock) });
  }

  function way(b: OwnBulletin): string {
    const [rf, net] = [$t("aprs_route_rf"), $t("aprs_route_net")];
    if (b.spec.way !== "both") return b.spec.way === "rf" ? rf : net;
    // Ging die letzte Aussendung nur über einen Weg hinaus, soll man das sehen.
    if (b.last_ms !== null && b.sent_rf !== b.sent_net) return fill($t("aprs_own_only"), { way: b.sent_rf ? rf : net });
    return `${rf} + ${net}`;
  }

  async function act(ids: number[], action: "now" | "resume" | "end"): Promise<void> {
    error = "";
    for (const id of ids) {
      try {
        await aprsBulletinAction(id, action);
      } catch (e) {
        error = errText(e);
      }
    }
  }

  /** Text ändern (gleiche Kennung) bzw. Beendetes als neues Bulletin vorbereiten. */
  function edit(b: OwnBulletin): void {
    const { content, repeat, way } = b.spec;
    const taken = takenAddresses($ownBulletins, b.id);
    const first = b.state === "done" && b.lines.some((l) => taken.has(l.addr)) ? nextFreeId(content.kind, content.group, taken) : content.first;
    bulletinDraft.set({ content: { ...content, first }, repeat, way, edit: b.state === "done" ? null : b.id });
  }
</script>

{#if $heldBulletins.length}
  <div class="ask" role="alert" data-testid="bln-held">
    <b>{$t("aprs_own_ask")}</b>
    <div>{$t("aprs_own_ask_sub")}</div>
    <div class="acts">
      <button type="button" class="p" data-testid="bln-resume" onclick={() => act($heldBulletins.map((b) => b.id), "resume")}>{$t("aprs_own_resume")}</button>
      <button type="button" data-testid="bln-end-held" onclick={() => act($heldBulletins.map((b) => b.id), "end")}>{$t("aprs_own_end")}</button>
    </div>
  </div>
{/if}
{#if error}<div class="err" role="alert">{error}</div>{/if}
{#if $ownBulletins.length}
  <section data-testid="aprs-bln-own">
    <h3>{$t("aprs_own_title")}<span>{$ownBulletins.length}</span></h3>
    {#each $ownBulletins as b (b.id)}
      <article data-id={b.id} class:done={b.state === "done"}>
        {#each b.lines as l (l.addr)}<div class="ln"><i>{l.addr}</i><span>{l.text}</span></div>{/each}
        <div class="st" class:warn={stuck(b)} class:bad={failed(b)}>{status(b)} · {way(b)}</div>
        <div class="acts">
          <button type="button" data-act="edit" onclick={() => edit(b)}>{$t(b.state === "done" ? "aprs_own_again" : "aprs_own_edit")}</button>
          {#if b.state === "running"}<button type="button" data-act="now" onclick={() => act([b.id], "now")}>{$t("aprs_own_now")}</button>{/if}
          <button type="button" data-act="end" onclick={() => act([b.id], "end")}>{$t(b.state === "done" ? "aprs_own_remove" : "aprs_own_end")}</button>
        </div>
      </article>
    {/each}
  </section>
{/if}

<style>
  .ask {
    padding: 10px 12px;
    border-bottom: 1px solid var(--line);
    background: var(--accent-soft);
    font-size: 13px;
  }
  h3 {
    display: flex;
    justify-content: space-between;
    margin: 0;
    padding: 6px 12px;
    background: var(--surface-2);
    border-bottom: 1px solid var(--line-soft);
    font-size: 13px;
    font-weight: 600;
  }
  h3 span {
    font-weight: 400;
    color: var(--muted);
  }
  article {
    padding: 8px 12px 9px 8px;
    border-bottom: 1px solid var(--line-soft);
    border-left: 4px solid var(--accent);
  }
  article.done {
    border-left-color: var(--line);
  }
  .ln {
    display: flex;
    gap: 8px;
    margin-top: 3px;
    font-size: 13px;
  }
  .ln i {
    flex: none;
    min-width: 62px;
    font: 600 11px/19px var(--font-mono);
    color: var(--muted);
  }
  .ln span {
    min-width: 0;
    overflow-wrap: anywhere;
  }
  .st {
    margin: 4px 0 6px;
    font-size: 12px;
    color: var(--muted);
  }
  .st.warn {
    color: var(--warn);
  }
  .st.bad,
  .err {
    color: var(--err);
  }
  .err {
    padding: 6px 12px;
    font-size: 12px;
  }
  .acts {
    display: flex;
    flex-wrap: wrap;
    gap: 6px;
  }
  .ask .acts {
    margin-top: 7px;
  }
  .acts button {
    border: 1px solid var(--line);
    background: var(--surface);
    border-radius: 7px;
    padding: 2px 9px;
    font-size: 12px;
    cursor: pointer;
  }
  .acts .p {
    background: var(--accent);
    border-color: var(--accent);
    color: var(--accent-ink);
  }
</style>
