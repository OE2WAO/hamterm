<script lang="ts">
  // Reiter Bulletins: Abschnitte nach Dringlichkeit, eine Karte je Absender, Zeilen nach Kennung.
  // Geordnet in lib/aprsBulletins.ts. Eigene stehen darüber, das Formular ersetzt die Liste.
  import { aprsBulletinsRead, aprsDeletePeer, openUrl, type AprsMsgRow } from "../../lib/api";
  import { aprsOwnCall, aprsShownMessages, aprsStations, removeConversation } from "../../lib/aprs";
  import { aprsBulletinsAll, BULLETIN_NEAR_KM, markBulletinsReadLocal, type BulletinCard, type BulletinSection } from "../../lib/aprsBulletins";
  import { bulletinDraft, newDraft, ownBulletins } from "../../lib/aprsOwnBulletins";
  import AprsBulletinForm from "./AprsBulletinForm.svelte";
  import AprsOwnBulletins from "./AprsOwnBulletins.svelte";
  import { dateStyle, fmtDate, fmtTime } from "../../lib/datetime";
  import { errText } from "../../lib/engineText";
  import { fill, lang, t } from "../../lib/i18n";
  import { linkify } from "../../lib/linkify";
  import { baseCall } from "../../lib/ownCalls";
  import { agoText, framePorts } from "../../lib/portStatus";
  import { clock, settings } from "../../lib/stores";
  import { fmtDist, units } from "../../lib/units";

  let { sections, hasOwn, onselect }: { sections: BulletinSection[]; hasOwn: boolean; onselect: (key: string) => void } = $props();

  let stil = $derived(dateStyle($settings?.ui.date_format, $lang));
  let ownBase = $derived(baseCall(aprsOwnCall($settings)));
  let mine = $derived($aprsShownMessages.filter((r) => r.bulletin && (!ownBase || baseCall(r.own_call) === ownBase)));

  // Gruppen und Altes sind anfangs zu; was der Nutzer umschaltet, bleibt in dieser Sitzung so.
  let toggled = $state<Record<string, boolean>>({});
  const isOpen = (s: BulletinSection): boolean => toggled[s.id] ?? (s.kind !== "group" && s.kind !== "old");
  const title = (s: BulletinSection): string => (s.kind === "group" ? fill($t("aprs_bln_group"), { name: s.group }) : $t(`aprs_bln_${s.kind}`));

  /** Gezeigte frühere Texte je Karte (0 = zu). */
  const STEP = 20;
  let shown = $state<Record<string, number>>({});
  const earlier = (c: BulletinCard) =>
    c.lines.flatMap((l) => l.earlier.map((row) => ({ label: l.label, row }))).sort((a, b) => b.row.created_ms - a.row.created_ms || b.row.id - a.row.id);
  /** Zeitpunkt der letzten Änderung einer Zeile, die schon einen anderen Text hatte. */
  const changedMs = (c: BulletinCard): number => Math.max(...c.lines.filter((l) => l.earlier.length).map((l) => l.row.created_ms));

  const when = (ms: number): string => {
    const d = fmtDate(ms, stil);
    return d === fmtDate($clock, stil) ? fmtTime(ms, stil) : `${d} ${fmtTime(ms, stil)}`;
  };

  let rfUsable = $derived(framePorts($settings?.aprs?.tx_ports ?? [], $settings?.ports ?? []).length > 0);
  let netUsable = $derived(!!$settings?.aprs?.net_enabled);

  let error = $state("");
  let confirmDelete = $state(false);

  async function readAll(): Promise<void> {
    // Nur bis zur neuesten bekannten: was gerade erst eintrifft, bleibt neu.
    const upTo = Math.max(0, ...mine.map((r) => r.id));
    error = "";
    try {
      await aprsBulletinsRead(upTo);
      markBulletinsReadLocal(upTo);
    } catch (e) {
      error = errText(e);
    }
  }

  async function remove(): Promise<void> {
    if (!confirmDelete) {
      confirmDelete = true;
      return;
    }
    confirmDelete = false;
    error = "";
    for (const k of new Set(mine.map((r) => `${r.own_call}\n${r.peer}`))) {
      const [own = "", peer = ""] = k.split("\n");
      try {
        await aprsDeletePeer(own, peer);
        removeConversation(own, peer);
      } catch (e) {
        error = errText(e);
        return;
      }
    }
  }

  function openLink(url: string): void {
    openUrl(url).catch((e) => (error = errText(e)));
  }
</script>

{#snippet line(label: string, r: AprsMsgRow, fresh: boolean, time: string)}
  <div class="ln" class:new={fresh} data-id={r.id}>
    <i>{label}</i><span
      >{#each linkify(r.text) as p, j (j)}{#if p.kind === "url"}<span
            class="lnk"
            role="link"
            tabindex="0"
            title={p.value}
            onclick={() => openLink(p.value)}
            onkeydown={(e) => {
              if (e.key === "Enter" || e.key === " ") {
                e.preventDefault();
                openLink(p.value);
              }
            }}>{p.value}</span
          >{:else}{p.value}{/if}{/each}{#if time}<small>{time}</small>{/if}</span
    >
  </div>
{/snippet}

{#if $bulletinDraft}
  <AprsBulletinForm draft={$bulletinDraft} {rfUsable} {netUsable} />
{:else}
<div class="bln" data-slot="aprs-bulletins">
  <div class="controls">
    <span class="seg" role="group" aria-label={$t("aprs_tab_bulletins")}>
      <button
        type="button"
        data-testid="aprs-bln-near"
        aria-pressed={!$aprsBulletinsAll && hasOwn}
        disabled={!hasOwn}
        title={hasOwn ? "" : $t("aprs_bln_no_pos")}
        onclick={() => aprsBulletinsAll.set(false)}>{fill($t("aprs_bln_near"), { dist: fmtDist(BULLETIN_NEAR_KM, $lang, $units.dist) })}</button
      >
      <button type="button" data-testid="aprs-bln-all" aria-pressed={$aprsBulletinsAll || !hasOwn} onclick={() => aprsBulletinsAll.set(true)}>{$t("aprs_bln_all")}</button>
    </span>
    <button type="button" class="link" data-testid="aprs-bln-read" disabled={!mine.some((r) => !r.read)} onclick={readAll}>{$t("aprs_bln_read")}</button>
  </div>
  <div class="controls">
    <button type="button" class="new" data-testid="aprs-bln-new" onclick={() => bulletinDraft.set(newDraft($ownBulletins, rfUsable || !netUsable ? "rf" : "net"))}>+ {$t("aprs_own_new")}</button>
  </div>
  {#if error}<div class="err" role="alert">{error}</div>{/if}
  <div class="scroll">
    <AprsOwnBulletins />
    {#each sections as s (s.id)}
      {@const open = isOpen(s)}
      <section class={s.kind} data-testid="aprs-bln-section" data-id={s.id}>
        <button type="button" class="head" aria-expanded={open} onclick={() => (toggled[s.id] = !open)}
          ><span class="arrow" aria-hidden="true">{open ? "▾" : "▸"}</span>{title(s)}{#if s.unread}<span class="badge">{s.unread}</span>{/if}<span class="n">{s.cards.length}</span></button
        >
        {#if open}
          {#each s.cards as c (c.key)}
            {@const old = shown[c.key] ? earlier(c) : []}
            {@const count = c.lines.reduce((n, l) => n + l.earlier.length, 0)}
            <article data-testid="aprs-bln-card">
              <header>
                {#if $aprsStations.has(c.from)}
                  <button type="button" class="call" onclick={() => onselect(c.from)}>{c.from}</button>
                {:else}<b class="call">{c.from}</b>{/if}
                <span
                  >{[c.km === null ? "" : fmtDist(c.km, $lang, $units.dist), s.kind === "group" ? "" : c.groups.join(", ")].filter(Boolean).join(" · ")}</span
                >
                <time title={when(c.heard)}>{fill($t("aprs_ago"), { ago: agoText($clock - c.heard) })}</time>
              </header>
              {#each c.lines as l (l.key)}{@render line(l.label, l.row, !l.row.read && s.kind !== "old", "")}{/each}
              {#if count}
                <button type="button" class="link more" data-testid="aprs-bln-earlier" aria-expanded={!!shown[c.key]} onclick={() => (shown[c.key] = shown[c.key] ? 0 : STEP)}
                  >{shown[c.key] ? $t("aprs_bln_hide") : fill($t("aprs_bln_changed"), { time: when(changedMs(c)), n: String(count) })}</button
                >
                <div class="earlier">
                  {#each old.slice(0, shown[c.key]) as e (e.row.id)}{@render line(e.label, e.row, false, when(e.row.created_ms))}{/each}
                </div>
                {#if old.length > (shown[c.key] ?? 0)}
                  <button type="button" class="link more" data-testid="aprs-bln-more" onclick={() => (shown[c.key] = (shown[c.key] ?? 0) + STEP)}>{$t("aprs_bln_more")}</button>
                {/if}
              {/if}
            </article>
          {/each}
        {/if}
      </section>
    {:else}
      <div class="none">{$t(mine.length ? "aprs_bln_none_near" : "aprs_bln_none")}</div>
    {/each}
    {#if mine.length}
      <div class="foot">
        <button type="button" class="mini-btn" data-testid="aprs-bln-delete" onclick={remove}>{$t(confirmDelete ? "aprs_msg_delete_sure" : "aprs_bln_delete")}</button>
      </div>
    {/if}
  </div>
</div>
{/if}

<style>
  .bln {
    display: flex;
    flex-direction: column;
    flex: 1;
    min-height: 0;
  }
  .controls {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    justify-content: space-between;
    gap: 4px 8px;
    padding: 8px 10px;
    border-bottom: 1px solid var(--line-soft);
    flex: none;
  }
  .new {
    width: 100%;
    border: 1px solid var(--line);
    background: var(--surface);
    border-radius: 8px;
    padding: 5px 12px;
    font-weight: 600;
    font-size: 13px;
    cursor: pointer;
  }
  .seg {
    display: flex;
    gap: 4px;
  }
  .seg button {
    border: 1px solid var(--line);
    background: var(--surface-2);
    border-radius: 999px;
    padding: 2px 10px;
    font-size: 12px;
    cursor: pointer;
  }
  .seg button[aria-pressed="true"] {
    background: var(--accent-soft);
    border-color: var(--accent);
    color: var(--accent);
  }
  button:disabled {
    opacity: 0.5;
    cursor: not-allowed;
  }
  .link {
    border: 0;
    background: none;
    padding: 0;
    color: var(--accent);
    font-size: 12px;
    cursor: pointer;
  }
  .scroll {
    flex: 1;
    min-height: 0;
    overflow: auto;
  }
  .head {
    display: flex;
    align-items: center;
    gap: 8px;
    width: 100%;
    border: 0;
    border-bottom: 1px solid var(--line-soft);
    background: var(--surface-2);
    padding: 6px 12px;
    text-align: left;
    font-weight: 600;
    font-size: 13px;
    cursor: pointer;
    overflow-wrap: anywhere;
  }
  .head .arrow {
    color: var(--faint);
    width: 10px;
  }
  .head .n {
    margin-left: auto;
    font-weight: 400;
    color: var(--muted);
  }
  .warning .head {
    color: var(--err);
  }
  .warning article {
    border-left: 4px solid var(--err);
    padding-left: 8px;
  }
  article {
    padding: 8px 12px 9px;
    border-bottom: 1px solid var(--line-soft);
  }
  header {
    display: flex;
    flex-wrap: wrap;
    align-items: baseline;
    gap: 0 8px;
    font-size: 11.5px;
    color: var(--muted);
  }
  .call {
    border: 0;
    background: none;
    padding: 0;
    font: 600 12.5px var(--font-mono);
    color: var(--fg);
  }
  button.call {
    cursor: pointer;
  }
  button.call:hover {
    color: var(--accent);
    text-decoration: underline;
  }
  header time {
    margin-left: auto;
    white-space: nowrap;
  }
  .ln {
    display: flex;
    gap: 8px;
    margin-top: 3px;
    font-size: 13px;
  }
  .ln i {
    flex: none;
    min-width: 20px;
    font: 600 11px/19px var(--font-mono);
    color: var(--muted);
  }
  .ln > span {
    min-width: 0;
    overflow-wrap: anywhere;
  }
  .ln.new > span {
    font-weight: 600;
  }
  .ln small {
    margin-left: 6px;
    color: var(--muted);
    font-size: 11px;
  }
  .old .ln,
  .earlier .ln {
    color: var(--muted);
  }
  .lnk {
    cursor: pointer;
  }
  .more {
    padding-top: 3px;
    text-align: left;
  }
  .none {
    padding: 14px;
    color: var(--muted);
    font-size: 12.5px;
  }
  .err {
    padding: 6px 12px;
    color: var(--err);
    font-size: 11.5px;
    flex: none;
  }
  .foot {
    padding: 8px 12px;
    text-align: right;
  }
  .mini-btn {
    border: 1px solid var(--line);
    background: var(--surface);
    border-radius: 6px;
    font-size: 11px;
    padding: 1px 7px;
    cursor: pointer;
  }
</style>
