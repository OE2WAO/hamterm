<script lang="ts">
  // Auswahl „Postfach“ oben in der Ordnerspalte: je Rufzeichen PR-Box und Winlink als eigene
  // Einträge (gruppiert), Rufzeichen ohne Postfach als „nicht eingerichtet“; ein einziges fest als Text.
  import { t, fill } from "../../lib/i18n";
  import type { MailAccount } from "../../lib/api";
  import { mailOverviewStore, mailStates, winlinkStates } from "../../lib/mail";
  import { mailboxEntries, mailboxKey, type MailboxEntry } from "../../lib/mailboxes";
  import { settings } from "../../lib/stores";

  let { current, onselect }: { current: { call: string; account: MailAccount | null }; onselect: (e: MailboxEntry) => void } = $props();

  let eintraege = $derived(mailboxEntries($settings, $mailOverviewStore, $mailStates, $winlinkStates));
  /** Einträge je Rufzeichen (Reihenfolge der Liste). */
  let gruppen = $derived.by(() => {
    const out: { call: string; items: MailboxEntry[] }[] = [];
    for (const e of eintraege) {
      const g = out.find((x) => x.call === e.call);
      if (g) g.items.push(e);
      else out.push({ call: e.call, items: [e] });
    }
    return out;
  });
  let aktuell = $derived(mailboxKey({ call: current.call.trim().toUpperCase(), account: current.account }));

  function text(e: MailboxEntry): string {
    if (e.account === null) return fill($t("mail_box_unset"), { call: e.call });
    const art = e.account === "winlink" ? "winlink" : "prbox";
    return fill($t(e.unread > 0 ? `mail_box_${art}` : `mail_box_${art}_zero`), { call: e.call, n: String(e.unread) });
  }

  function gewaehlt(ev: Event): void {
    const el = ev.currentTarget as HTMLSelectElement;
    const k = el.value;
    // Bis die Auswahl bestätigt ist, bleibt die alte stehen (Rückfrage wegen offenem Entwurf).
    el.value = aktuell;
    const e = eintraege.find((x) => mailboxKey(x) === k);
    if (e && k !== aktuell) onselect(e);
  }
</script>

{#if eintraege.length > 1}
  <label class="mbox">
    <span>{$t("mail_box_label")}</span>
    <select data-mailbox value={aktuell} onchange={gewaehlt}>
      {#each gruppen as g (g.call)}
        <optgroup label={g.call}>
          {#each g.items as e (mailboxKey(e))}<option value={mailboxKey(e)} selected={mailboxKey(e) === aktuell}>{text(e)}</option>{/each}
        </optgroup>
      {/each}
    </select>
  </label>
{:else if eintraege.length === 1}
  <div class="mbox"><span>{$t("mail_box_label")}</span><b data-mailbox-fixed>{text(eintraege[0])}</b></div>
{/if}

<style>
  .mbox {
    display: flex;
    flex-direction: column;
    gap: 4px;
    padding: 2px 4px 10px;
    margin-bottom: 6px;
    border-bottom: 1px solid var(--line);
  }
  .mbox > span {
    font-size: 11px;
    text-transform: uppercase;
    letter-spacing: 0.08em;
    color: var(--faint, var(--muted, inherit));
  }
  .mbox select {
    width: 100%;
    min-width: 0;
  }
  .mbox b {
    font-size: 12.5px;
    font-weight: 600;
  }
</style>
