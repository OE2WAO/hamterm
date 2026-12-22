<script lang="ts">
  // Leiste über der Eingabe: gewählte Nachrichten einer Box-Liste lesen bzw. laufende Reihe abbrechen.
  import Icon from "./Icon.svelte";
  import { lastLine, promptOf } from "../lib/boxList";
  import { focusComposer } from "../lib/focus";
  import { fill, t } from "../lib/i18n";
  import { clearSelection, readQueues, readSelection, startReading, stopReading } from "../lib/readQueue";
  import { mailSessions, pathBusy, transcripts, type Session } from "../lib/stores";

  let { session, onsubmit }: { session: Session; onsubmit?: () => void } = $props();

  let wahl = $derived($readSelection[session.id] ?? []);
  let reihe = $derived($readQueues[session.id]);
  let verbunden = $derived(session.state === "Connected" || session.state === "TimerRecovery");
  let gesperrt = $derived(session.hamterm?.plaintext_locked === true || pathBusy(session) || $mailSessions.has(session.id));
  /** Prompt der Box; `null`, solange sie noch sendet oder auf eine Antwort wartet. */
  let prompt = $derived.by(() => {
    if (!wahl.length) return null;
    const letzter = ($transcripts[session.id] ?? []).findLast((e) => e.k === "out" || e.k === "cmd");
    return letzter?.k === "out" ? promptOf(wahl[0].kind, lastLine(letzter.text)) : null;
  });

  function lesen(): void {
    if (prompt === null) return;
    startReading(session.id, prompt);
    onsubmit?.();
    focusComposer();
  }
</script>

{#if reihe}
  <div class="read-bar" role="status" data-testid="read-bar">
    <Icon name="mail" small /><span>{fill($t("read_running"), { n: String(reihe.total - reihe.pending.length), total: String(reihe.total) })}</span>
    <span class="sp"></span>
    <button type="button" class="btn sm" data-action="read-stop" title={$t("read_stop_tip")} onclick={() => stopReading(session.id)}>{$t("read_stop")}</button>
  </div>
{:else if wahl.length && verbunden}
  <div class="read-bar" data-testid="read-bar">
    <Icon name="mail" small /><span>{fill($t("read_selected"), { n: String(wahl.length) })}</span>
    <span class="sp"></span>
    <button type="button" class="btn sm" data-action="read-clear" onclick={() => clearSelection(session.id)}>{$t("read_clear")}</button>
    <button
      type="button"
      class="btn primary sm"
      data-action="read-start"
      disabled={prompt === null || gesperrt}
      title={prompt === null ? $t("read_wait_prompt") : undefined}
      onclick={lesen}>{$t("read_start")}</button
    >
  </div>
{/if}
