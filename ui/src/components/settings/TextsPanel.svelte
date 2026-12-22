<script lang="ts">
  import { onDestroy } from "svelte";
  import SwitchRow from "./SwitchRow.svelte";
  import { t } from "../../lib/i18n";
  import { changeSettings, settings } from "../../lib/stores";
  import { renderTextPreview, type Rendered, type TextSettings } from "../../lib/api";
  import { PLACEHOLDERS, TEXTS, textOf } from "../../lib/placeholders";

  let aktiv = $state<keyof TextSettings>("ctext_known");
  let entwurf = $state($settings?.texts.ctext_known.text ?? "");
  let vorschau = $state<Rendered>({ text: "", unknown: [] });
  let feld: HTMLTextAreaElement | undefined = $state();
  let timer: ReturnType<typeof setTimeout> | undefined;
  let geladen: keyof TextSettings | null = "ctext_known";

  const eintrag = $derived(TEXTS.find((x) => x.id === aktiv)!);
  const phListe = $derived(PLACEHOLDERS.filter((p) => eintrag.placeholders.includes(p.key)));

  // Beim Wechsel des Eintrags den gespeicherten Text ins Feld laden.
  $effect(() => {
    if (geladen !== aktiv && $settings) {
      geladen = aktiv;
      entwurf = textOf($settings.texts, aktiv).text;
    }
  });

  // Vorschau bei jeder Änderung, entprellt.
  $effect(() => {
    const text = entwurf;
    const known = eintrag.known;
    clearTimeout(timer);
    timer = setTimeout(() => {
      renderTextPreview(text, known).then(
        (r) => {
          if (text === entwurf) vorschau = r;
        },
        () => {},
      );
    }, 200);
  });
  onDestroy(() => {
    clearTimeout(timer);
    // Offenen Entwurf sichern, auch wenn kein Blur kam (z. B. Wechsel zum Terminal).
    speichern();
  });

  function setzen(patch: Partial<{ enabled: boolean; text: string }>): void {
    const id = aktiv;
    void changeSettings((s) => ({ ...s, texts: { ...s.texts, [id]: { ...textOf(s.texts, id), ...patch } } }));
  }

  function speichern(): void {
    if ($settings && textOf($settings.texts, aktiv).text !== entwurf) setzen({ text: entwurf });
  }

  function einfuegen(key: string): void {
    const ta = feld;
    const von = ta?.selectionStart ?? entwurf.length;
    const bis = ta?.selectionEnd ?? von;
    entwurf = entwurf.slice(0, von) + key + entwurf.slice(bis);
    if (ta) ta.value = entwurf;
    ta?.focus();
    ta?.setSelectionRange(von + key.length, von + key.length);
    speichern();
  }

  function vorgabe(): void {
    entwurf = eintrag.def;
    setzen({ text: eintrag.def });
  }

  function wechseln(id: keyof TextSettings): void {
    speichern();
    aktiv = id;
  }

  // Vorschautext in Teile zerlegen, unbekannte Platzhalter hervorheben.
  const teile = $derived.by(() => {
    const unbekannt = new Set(vorschau.unknown.map((u) => u.toLowerCase()));
    if (unbekannt.size === 0) return [{ text: vorschau.text, mark: false }];
    const out: { text: string; mark: boolean }[] = [];
    for (const p of vorschau.text.split(/(%[^%\s]*%)/)) {
      if (p) out.push({ text: p, mark: unbekannt.has(p.toLowerCase()) });
    }
    return out;
  });
</script>

<div class="panel-h">
  <h2 class="page-h">{$t("set_texts")}</h2>
  <p>{$t("tx_desc")}</p>
</div>

{#if $settings}
  <div class="texts-wrap">
    <label class="field texts-pick"
      ><span>{$t("tx_text")}</span><select
        id="tx-select"
        value={aktiv}
        onchange={(e) => wechseln(e.currentTarget.value as keyof TextSettings)}
        >{#each TEXTS as x (x.id)}<option value={x.id}>{$t(x.label)}</option>{/each}</select
      ></label
    >
    <div class="card">
      <h3>{$t(eintrag.label)}</h3>
      <SwitchRow
        id="tx-enabled"
        title={$t("tx_send")}
        sub={$t("tx_send_sub")}
        checked={textOf($settings.texts, aktiv).enabled}
        onchange={(v) => setzen({ enabled: v })}
      />
      <textarea
        class="text-edit"
        rows="6"
        spellcheck="false"
        aria-label={$t(eintrag.label)}
        bind:this={feld}
        bind:value={entwurf}
        onblur={speichern}
      ></textarea>
      <div class="eyebrow">{$t("tx_insert_ph")}</div>
      <div class="ph-chips">
        {#each phListe as p (p.key)}
          <button
            type="button"
            class="btn sm ghost ph"
            data-ph={p.key}
            title={$t(p.desc)}
            aria-label={`${p.key} – ${$t(p.desc)}`}
            onmousedown={(e) => e.preventDefault()}
            onclick={() => einfuegen(p.key)}><code>{p.key}</code></button
          >
        {/each}
      </div>
      <div class="text-actions">
        <button type="button" class="btn sm" data-restore onclick={vorgabe}>{$t("tx_restore")}</button>
      </div>
      <div class="eyebrow">{$t("tx_preview")}</div>
      <pre class="text-preview">{#each teile as p, i (i)}{#if p.mark}<mark>{p.text}</mark>{:else}{p.text}{/if}{/each}</pre>
    </div>
  </div>
{/if}

<style>
  .texts-wrap {
    display: grid;
    gap: 16px;
    max-width: 820px;
  }
  .texts-pick {
    max-width: 360px;
  }
  .text-edit {
    height: auto;
    padding: 8px 10px;
    font-family: var(--font-mono, monospace);
    resize: vertical;
    white-space: pre;
  }
  .text-actions {
    display: flex;
    gap: 8px;
  }
  .ph-chips {
    display: flex;
    flex-wrap: wrap;
    gap: 6px;
    margin-top: -6px;
  }
  .ph code {
    font-size: 12px;
  }
  .text-preview {
    margin: 0;
    padding: 10px 12px;
    border: 1px solid var(--line-soft);
    border-radius: 8px;
    background: var(--surface-2);
    font-family: var(--font-mono, monospace);
    font-size: 12.5px;
    white-space: pre-wrap;
    overflow-wrap: anywhere;
  }
  .text-preview mark {
    background: color-mix(in srgb, var(--err) 25%, transparent);
    color: inherit;
    border-radius: 3px;
  }
</style>
