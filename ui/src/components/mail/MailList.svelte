<script lang="ts">
  // Mail-Liste (Mitte): Absender (nur Rufzeichen) bzw. Empfänger, Betreff,
  // Datum; ungelesen = Punkt und fett; 7plus-Mails (Rohbytes) mit Etikett,
  // Mails mit Dateianhang mit Büroklammer.
  import { engineText } from "../../lib/engineText";
  import Icon from "../Icon.svelte";
  import { t, fill, lang } from "../../lib/i18n";
  import { dateStyle, fmtDate, fmtTime } from "../../lib/datetime";
  import { addressCall, displayAddress, gapBefore, isRaw7plus, mailState, showsRecipient, tcpUsable } from "../../lib/mail";
  import { settings } from "../../lib/stores";
  import type { MailFolder, MailGap, MailMessage } from "../../lib/api";

  let {
    items,
    folder,
    selected,
    loaded,
    onopen,
    gaps = [],
    ongap,
  }: {
    items: MailMessage[];
    folder: MailFolder;
    selected: number | null;
    loaded: boolean;
    onopen: (m: MailMessage) => void;
    /** Lücken der Rubrik (nicht geholte Titel); je eine Zeile an ihrer Stelle. */
    gaps?: MailGap[];
    ongap?: (g: MailGap) => void;
  } = $props();

  // Postausgang: Mails mit Anhang gehen nur über TCP; ist TCP nicht nutzbar, warten sie.
  let wartetAufTcp = $derived(folder === "outbox" && !tcpUsable($mailState));
  // Lücken je Position in der Liste (mehrere an derselben Stelle: absteigend nach Nummer).
  let luecken = $derived.by(() => {
    const r = new Map<number, MailGap[]>();
    for (const g of [...gaps].sort((a, b) => b.hi - a.hi)) {
      const i = gapBefore(items, g);
      r.set(i, [...(r.get(i) ?? []), g]);
    }
    return r;
  });

  let stil = $derived(dateStyle($settings?.ui.date_format, $lang));
  let empfaenger = $derived(showsRecipient(folder));

  /** Heute nur die Uhrzeit, sonst das Datum. */
  function datum(ms: number | null): string {
    if (ms === null) return "";
    const d = new Date(ms);
    const h = new Date();
    const heute = d.getFullYear() === h.getFullYear() && d.getMonth() === h.getMonth() && d.getDate() === h.getDate();
    return heute ? fmtTime(ms, stil) : fmtDate(ms, stil);
  }
</script>

{#snippet luecke(i: number)}
  {#each luecken.get(i) ?? [] as g (g.lo)}
    <button type="button" class="mgap" data-gap={g.lo} onclick={() => ongap?.(g)}
      ><Icon name="down" small />{fill($t("mail_gap"), { n: String(g.hi - g.lo + 1) })}{#if g.want > 0} · {$t("mail_fetch_pending_short")}{/if}</button
    >
  {/each}
{/snippet}

<div class="mitems">
  {#each items as m, i (m.id)}
    {@render luecke(i)}
    <button
      type="button"
      class="mitem"
      class:unread={m.unread}
      data-mail={m.id}
      aria-current={selected === m.id}
      onclick={() => onopen(m)}
    >
      <span
        class="ud"
        class:read={!m.unread && !m.error}
        class:err={!!m.error}
        title={m.error ? engineText(m.error, $t) : (m.unread ? $t("mail_unread") : undefined)}
      ></span>
      <span class="from" title={empfaenger ? undefined : displayAddress(m.from_addr)}>{empfaenger ? displayAddress(m.to_addr) : addressCall(m.from_addr)}</span>
      <span class="date">{datum(m.date_ms ?? (empfaenger ? m.created_ms : null))}</span>
      <span class="subj">{#if m.encrypted}<span class="sp-tag enc-tag" data-tag="enc">{$t("mail_enc_tag")}</span>{:else if isRaw7plus(m)}<span class="sp-tag" title={$t("mail_7p_raw_hint")}>{$t("mail_7p_tag")}</span>{/if}{#if m.has_attachment}<span class="att-clip" data-tag="att" title={$t("mail_att_has")} role="img" aria-label={$t("mail_att_has")}><Icon name="clip" small /></span>{/if}{#if folder === "outbox" && m.has_attachment && m.fetch_pending}<span class="sp-tag" data-tag="radio-release" title={$t("mail_radio_send_released")}>{$t("mail_radio_tag")}</span>{:else if wartetAufTcp && m.has_attachment}<span class="sp-tag" data-tag="wait-tcp" title={$t("mail_wait_tcp_hint")}>{$t("mail_wait_tcp")}</span>{/if}{m.subject || $t("mail_no_subject")}</span>
    </button>
  {:else}
    {#if loaded && !gaps.length}<div class="empty">{$t("mail_empty_folder")}</div>{/if}
  {/each}
  {@render luecke(items.length)}
</div>
