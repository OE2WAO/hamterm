<script lang="ts">
  // „Rubriken verwalten“: Liste der Box (NNTP LIST), durchsuchbar, Abo ein/aus
  // mit Höchstalter für den ersten Abruf.
  import { errText } from "../../lib/engineText";
  import { onMount } from "svelte";
  import Icon from "../Icon.svelte";
  import { t, fill } from "../../lib/i18n";
  import { activeMailCall, groupOfBoxDir } from "../../lib/mail";
  import { mailGroups, mailSubscribe, type MailGroup } from "../../lib/api";

  let { onclose }: { onclose: () => void } = $props();
  /** Rufzeichen beim Öffnen festhalten: ein späterer Wechsel in der Mail-Ansicht ändert nichts. */
  const call = activeMailCall();

  const ALTER_STD = 30;
  let gruppen = $state<MailGroup[]>([]);
  let laedt = $state(true);
  let fehler = $state("");
  let filter = $state("");
  let alter = $state(ALTER_STD);
  let feld: HTMLInputElement | undefined = $state();
  let manuell = $state("");

  let sichtbar = $derived.by(() => {
    const f = filter.trim().toLowerCase();
    const l = f ? gruppen.filter((g) => g.name.toLowerCase().includes(f)) : gruppen;
    // Abos zuerst, sonst nach Namen.
    return [...l].sort((a, b) => Number(b.subscribed) - Number(a.subscribed) || a.name.localeCompare(b.name));
  });

  onMount(() => {
    feld?.focus();
    mailGroups(call, true)
      .then((g) => (gruppen = g))
      .catch(async (e) => {
        fehler = fill($t("mg_refresh_failed"), { error: errText(e) });
        // Ohne Box wenigstens die bekannten Rubriken (Abos) zeigen.
        try {
          gruppen = await mailGroups(call, false);
        } catch {
          /* bleibt leer */
        }
      })
      .finally(() => (laedt = false));
  });

  /** Höchstalter 1–3650 Tage; Unsinn stellt den alten Wert wieder her. */
  function alterSetzen(el: HTMLInputElement): void {
    const n = Math.round(Number(el.value));
    if (el.value.trim() && Number.isFinite(n)) alter = Math.min(3650, Math.max(1, n));
    el.value = String(alter);
  }

  async function umschalten(g: MailGroup, an: boolean, el: HTMLInputElement): Promise<void> {
    try {
      await mailSubscribe(call, g.name, an, alter);
      gruppen = gruppen.map((x) => (x.name === g.name ? { ...x, subscribed: an, max_age_days: an ? alter : x.max_age_days } : x));
      fehler = "";
    } catch (e) {
      el.checked = !an;
      fehler = errText(e);
    }
  }

  /** Rubrik eintippen (ohne TCP-Liste): NNTP-Name bilden und abonnieren. */
  async function eintragen(): Promise<void> {
    const name = groupOfBoxDir(manuell);
    if (!name) return;
    try {
      await mailSubscribe(call, name, true, alter);
      if (!gruppen.some((g) => g.name === name))
        gruppen = [...gruppen, { name, subscribed: true, since_ms: 0, max_age_days: alter, last_article: 0, article_count: 0, unread: 0 }];
      manuell = "";
      fehler = "";
    } catch (e) {
      fehler = errText(e);
    }
  }

  function taste(e: KeyboardEvent): void {
    if (e.key === "Escape") {
      e.preventDefault();
      e.stopPropagation();
      onclose();
    }
  }
</script>

<!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
<div class="modal" role="dialog" aria-modal="true" aria-labelledby="mg-titel" tabindex="-1" onkeydown={taste} onmousedown={(e) => e.target === e.currentTarget && onclose()}>
  <div class="dialog groups">
    <header>
      <h2 id="mg-titel">{$t("mg_title")}</h2>
      <button type="button" class="icon-btn" title={$t("close")} aria-label={$t("close")} onclick={onclose}><Icon name="x" /></button>
    </header>
    <input bind:this={feld} id="mg-filter" type="search" autocomplete="off" spellcheck="false" placeholder={$t("mg_filter_ph")} aria-label={$t("mg_filter_ph")} bind:value={filter} />
    <label class="field"
      ><span>{$t("mg_max_age")}</span><input
        id="mg-age"
        type="number"
        min="1"
        max="3650"
        value={alter}
        onchange={(e) => alterSetzen(e.currentTarget)}
      /><small>{$t("mg_max_age_hint")}</small></label
    >
    <form class="field mg-manual" onsubmit={(e) => (e.preventDefault(), void eintragen())}>
      <span>{$t("mg_manual")}</span>
      <div class="row">
        <input id="mg-manual" type="text" autocomplete="off" spellcheck="false" placeholder={$t("mg_manual_ph")} aria-label={$t("mg_manual")} bind:value={manuell} />
        <button type="submit" class="btn" data-action="mg-add" disabled={!groupOfBoxDir(manuell)}>{$t("mg_manual_add")}</button>
      </div>
      <small>{$t("mg_manual_hint")}</small>
    </form>
    <div class="glist">
      {#if laedt}
        <div class="empty">{$t("mg_loading")}</div>
      {:else}
        {#each sichtbar as g (g.name)}
          <label class="grow-item" data-group={g.name}>
            <b>{g.name}</b>
            <small>{fill($t("mg_articles"), { n: String(g.article_count) })}</small>
            <span class="switch" style="display:inline-block"
              ><input
                type="checkbox"
                checked={g.subscribed}
                aria-label={fill($t("mg_subscribe"), { name: g.name })}
                onchange={(e) => umschalten(g, e.currentTarget.checked, e.currentTarget)}
              /><span></span></span
            >
          </label>
        {:else}
          <div class="empty">{$t("mg_empty")}</div>
        {/each}
      {/if}
    </div>
    {#if fehler}<p class="form-error" role="alert">{fehler}</p>{/if}
  </div>
</div>
