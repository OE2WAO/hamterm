<script lang="ts">
  import { engineText, errText } from "../lib/engineText";
  import Icon from "./Icon.svelte";
  import { t, fill } from "../lib/i18n";
  import { abortTransfer, discardPartial, revealFile } from "../lib/api";
  import { formatBits, formatBytes, formatRate, formatSpan } from "../lib/format";
  import { isActive, percent, protocolLabel } from "../lib/transfer";
  import {
    closeTransfer,
    lastError,
    transferRates,
    transferRatesAlt,
    transferSpans,
    transferSpansAlt,
    transfers,
    transfersAlt,
  } from "../lib/stores";
  import { focusComposer } from "../lib/focus";
  import type { SessionId, TransferInfo } from "../lib/api";

  let { id, alt = false }: { id: SessionId; alt?: boolean } = $props();

  let x = $derived<TransferInfo | undefined>((alt ? $transfersAlt : $transfers)[id]);
  let aktiv = $derived(!!x && isActive(x.state));
  let pct = $derived(x ? percent(x) : 0);
  let bps = $derived<number | null>((alt ? $transferRatesAlt : $transferRates)[id] ?? null);
  let dauer = $derived<number | null>((alt ? $transferSpansAlt : $transferSpans)[id] ?? null);
  /** Nach erfolgreichem Ende: eine Zeile statt Balken, Zähler und Geschwindigkeit. */
  let zusammenfassung = $derived.by(() => {
    if (!x || x.state !== "done") return null;
    const teile = [formatBytes(x.size)];
    if (dauer !== null) teile.push(fill($t("xfer_sum_in"), { time: formatSpan(dauer) }));
    let s = teile.join(" ");
    if (bps !== null) s += ` · ${fill($t("xfer_sum_avg"), { rate: formatRate(bps) })}`;
    return s;
  });
  let abbrechend = $state(false);
  let verwerfend = $state(false);
  /** Empfang abgebrochen, Teildatei liegt noch (Fortsetzen beim nächsten Empfang). */
  let teildatei = $derived(
    !!x && x.direction === "rx" && x.resumable && !!x.path && (x.state === "failed" || x.state === "aborted"),
  );

  function ergebnis(x: TransferInfo): string {
    switch (x.state) {
      case "done":
        if (x.direction === "tx") return $t("xfer_res_sent");
        if (x.crc_ok === false) return $t("xfer_res_crc_bad");
        return $t(x.crc_ok ? "xfer_res_crc_ok" : "xfer_res_ok");
      case "failed":
        return fill($t("xfer_res_failed"), { message: engineText(x.message ?? "", $t) });
      case "aborted":
        return $t("xfer_res_aborted");
      default:
        return $t(`xfer_state_${x.state}`);
    }
  }

  let schlecht = $derived(!!x && (x.state === "failed" || x.state === "aborted" || (x.state === "done" && x.crc_ok === false)));

  async function abbrechen(x: TransferInfo): Promise<void> {
    if (abbrechend) return;
    abbrechend = true;
    try {
      // Richtung mitgeben: im hamterm-Modus bricht sie nur diese Leiste ab.
      await abortTransfer(id, x.direction);
    } catch (e) {
      lastError.set(errText(e));
    } finally {
      abbrechend = false;
    }
  }

  function ordner(path: string): void {
    revealFile(path).catch((e) => lastError.set(errText(e)));
  }

  async function verwerfen(path: string): Promise<void> {
    if (verwerfend) return;
    verwerfend = true;
    try {
      await discardPartial(path);
      schliessen();
    } catch (e) {
      lastError.set(errText(e));
    } finally {
      verwerfend = false;
    }
  }

  function schliessen(): void {
    closeTransfer(id);
    focusComposer();
  }
</script>

{#if x}
  <div class="xfer-bar" class:end={!aktiv} class:bad={schlecht} data-testid="xfer-bar" data-state={x.state}>
    <span class="xb-dir" title={$t(x.direction === "rx" ? "xfer_dir_rx" : "xfer_dir_tx")}>
      <Icon name={x.direction === "rx" ? "down" : "up"} small /><span>{$t(x.direction === "rx" ? "xfer_dir_rx" : "xfer_dir_tx")}</span>
    </span>
    <span class="xb-proto mono" data-testid="xfer-proto">{protocolLabel(x.protocol)}</span>
    <span class="xb-name mono" title={x.path || x.name}>{x.name}</span>
    {#if zusammenfassung !== null}
      <span class="xb-sum mono" data-testid="xfer-summary">{zusammenfassung}</span>
    {:else}
      <div class="xb-track" role="progressbar" aria-label={$t("xfer_progress")} aria-valuemin="0" aria-valuemax="100" aria-valuenow={pct}>
        <div class="xb-fill" style="width:{pct}%"></div>
      </div>
      <span class="xb-num mono" data-testid="xfer-num">{formatBytes(x.done)} / {formatBytes(x.size)} · {pct} %</span>
    {/if}
    {#if bps !== null && zusammenfassung === null}
      <!-- Eigener Hinweis statt title: der Wert ändert sich laufend, ein
           title-Tooltip verschwände bei jeder Aktualisierung. -->
      <span class="xb-rate mono" data-testid="xfer-rate" role="img" aria-label={`${$t("xfer_rate")}: ${formatBits(bps)}`}
        ><span data-testid="xfer-rate-val">{formatRate(bps)}</span><span class="xb-tip" role="tooltip" data-testid="xfer-rate-tip">{$t("xfer_rate")}: {formatBits(bps)}</span></span
      >
    {/if}
    <span class="xb-state" data-testid="xfer-state" aria-live="polite">{ergebnis(x)}</span>
    {#if teildatei}
      <span class="xb-resume" data-testid="xfer-resumable">{$t("xfer_resumable")}</span>
    {/if}
    {#if aktiv}
      <!-- 7plus läuft als Text im Terminal: nichts abzubrechen. -->
      {#if x.protocol !== "7plus"}<button type="button" class="btn sm" data-testid="xfer-abort" disabled={abbrechend} onclick={() => void abbrechen(x!)}>{$t("xfer_abort")}</button>{/if}
    {:else}
      {#if teildatei}
        <button type="button" class="btn sm" data-testid="xfer-discard" disabled={verwerfend} onclick={() => void verwerfen(x!.path)}
          >{$t("xfer_discard")}</button
        >
      {/if}
      {#if x.direction === "rx" && x.state === "done" && x.path}
        <button type="button" class="btn sm" data-testid="xfer-folder" onclick={() => ordner(x!.path)}>{$t("xfer_open_folder")}</button>
      {/if}
      <button type="button" class="icon-btn" data-testid="xfer-close" title={$t("close")} aria-label={$t("close")} onclick={schliessen}><Icon name="x" small /></button>
    {/if}
  </div>
{/if}
