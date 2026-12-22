<script lang="ts">
  import { tick } from "svelte";
  import Icon from "./Icon.svelte";
  import TabBar from "./TabBar.svelte";
  import TerminalPane from "./TerminalPane.svelte";
  import Monitor from "./Monitor.svelte";
  import InfoPanel from "./InfoPanel.svelte";
  import NewConnectionDialog from "./NewConnectionDialog.svelte";
  import { t } from "../lib/i18n";
  import { focusComposer, shouldRedirectKey } from "../lib/focus";
  import { activeSession, dialog, requestDisconnect, searchRequest, selectSession, sessions, unread } from "../lib/stores";
  import { overlayInDocument, termKeyAction } from "../lib/termKeys";

  // Ab dieser Breite schwebt die Info-Spalte über dem Terminal (siehe theme.css).
  const SCHMAL = 820;
  let infoOpen = $state(window.innerWidth > SCHMAL);
  // Beim Verkleinern unter die Grenze klappt die Spalte zu (sie würde sonst den Text überdecken),
  // beim Vergrößern kommt sie wieder, wenn sie vorher offen war.
  let breit = window.innerWidth > SCHMAL;
  let warOffen = breit;
  function groesse(): void {
    const jetzt = window.innerWidth > SCHMAL;
    if (jetzt === breit) return;
    breit = jetzt;
    if (!jetzt) {
      warOffen = infoOpen;
      infoOpen = false;
    } else infoOpen = warOffen;
  }
  let aktuell = $derived($sessions.find((s) => s.id === $activeSession) ?? null);

  // Ist der aktive Tab verschwunden oder noch keiner gewählt, den ersten nehmen.
  $effect(() => {
    if (!aktuell && $sessions.length) activeSession.set($sessions[0].id);
  });

  // Aktiver Tab ist gelesen.
  $effect(() => {
    const id = $activeSession;
    if (id !== null && ($unread[id] ?? 0) > 0) unread.update((u) => ({ ...u, [id]: 0 }));
  });

  // Fokus gehört dem Eingabefeld: nach Tabwechsel und wenn der Dialog schließt.
  $effect(() => {
    $activeSession;
    if (!$dialog.open) tick().then(focusComposer);
  });

  function taste(e: KeyboardEvent): void {
    const a = termKeyAction(e, {
      overlayOpen: $dialog.open || overlayInDocument(),
      hasActive: !!aktuell,
      tabs: $sessions.length,
    });
    if (a) {
      e.preventDefault();
      if (a.kind === "new") dialog.set({ open: true, remote: "" });
      else if (a.kind === "search") searchRequest.update((n) => n + 1);
      else if (a.kind === "disconnect" && aktuell) requestDisconnect(aktuell.id);
      else if (a.kind === "tab") selectSession($sessions[a.index].id);
      return;
    }
    if (e.defaultPrevented) return;
    if (shouldRedirectKey(e, e.target as Element | null, $dialog.open)) focusComposer();
  }
</script>

<svelte:window onkeydown={taste} onresize={groesse} />

<section class="view v-terminal">
  <TabBar />
  {#if aktuell}
    <div class="term-main" class:noinfo={!infoOpen} class:info-open={infoOpen}>
      {#key aktuell.id}
        <TerminalPane session={aktuell} bind:infoOpen />
      {/key}
      {#if infoOpen}<InfoPanel session={aktuell} />{/if}
    </div>
  {:else}
    <div class="empty">
      <div>
        <p>{$t("term_empty")}</p>
        <button type="button" class="btn primary" onclick={() => dialog.set({ open: true, remote: "" })}>
          <Icon name="plus" small />{$t("term_new_short")}
        </button>
      </div>
    </div>
  {/if}
  <Monitor mode="dock" />
  <NewConnectionDialog />
</section>
