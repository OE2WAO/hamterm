<script lang="ts">
  import Icon from "./Icon.svelte";
  import { t } from "../lib/i18n";
  import { aprsUnread } from "../lib/aprs";
  import { heldBulletins } from "../lib/aprsOwnBulletins";
  import { heldObjects } from "../lib/aprsObjects";
  import { mailOverviewStore, mailStates } from "../lib/mail";
  import { ownCallList } from "../lib/ownCalls";
  import { settings, terminalUnread, view, type View } from "../lib/stores";

  // Reihenfolge wie in Phase 1; noch nicht verfügbare Einträge stehen an ihrem Platz,
  // deaktiviert und mit Hinweis auf die Phase. Optionen steht unten.
  type Eintrag = { id: View; icon: string; label: string } | { id: null; icon: string; label: string; hint: string };
  const eintraege: Eintrag[] = [
    { id: "terminal", icon: "term", label: "nav_terminal" },
    { id: "monitor", icon: "wave", label: "nav_monitor" },
    { id: "mail", icon: "mail", label: "nav_mail" },
    { id: "aprs", icon: "map", label: "nav_aprs" },
    { id: "stations", icon: "users", label: "nav_stations" },
    { id: "log", icon: "log", label: "nav_log" },
  ];

  // Zähler ungelesener persönlicher Mails (Posteingang) aller eigenen Rufzeichen:
  // Übersicht des Backends, der frischere Stand eines Rufzeichens geht vor.
  let mailUngelesen = $derived.by(() => {
    const je = new Map<string, number>();
    // Gelöschte Rufzeichen zählen nicht mehr (ihr letzter Stand bleibt im Speicher liegen).
    const bekannt = $settings ? new Set(ownCallList($settings)) : null;
    const zaehlt = (call: string) => !bekannt || call === "" || bekannt.has(call);
    for (const o of $mailOverviewStore) if (zaehlt(o.call.trim().toUpperCase())) je.set(o.call.trim().toUpperCase(), o.unread);
    for (const [call, st] of Object.entries($mailStates)) if (zaehlt(call)) je.set(call, st.counts.inbox_unread);
    let n = 0;
    for (const v of je.values()) n += v;
    return n;
  });
</script>

<nav class="rail" aria-label={$t("nav_main")}>
  {#each eintraege as n (n.label)}
    {#if n.id === null}
      <button type="button" disabled title={$t(n.hint)} aria-label={`${$t(n.label)} (${$t(n.hint)})`}>
        <Icon name={n.icon} /><span>{$t(n.label)}</span>
      </button>
    {:else}
      {@const id = n.id}
      {@const zaehler = id === "mail" ? mailUngelesen : id === "terminal" ? $terminalUnread : id === "aprs" ? $aprsUnread + $heldBulletins.length + $heldObjects.length : 0}
      {@const art = id === "mail" ? "mail" : id === "aprs" ? "aprs" : "term"}
      <button
        type="button"
        aria-current={$view === id ? "page" : undefined}
        aria-label={zaehler ? `${$t(n.label)} (${zaehler} ${$t(`${art}_unread`)})` : undefined}
        onclick={() => view.set(id)}
      >
        <Icon name={n.icon} /><span>{$t(n.label)}</span>
        {#if zaehler}<span class="badge" data-testid={`${art}-badge`}>{zaehler > 999 ? "999+" : zaehler}</span>{/if}
      </button>
    {/if}
  {/each}
  <div class="grow"></div>
  <button type="button" aria-current={$view === "settings" ? "page" : undefined} onclick={() => view.set("settings")}>
    <Icon name="gear" /><span>{$t("nav_settings")}</span>
  </button>
</nav>
