<script lang="ts">
  import Icon from "./Icon.svelte";
  import KindIcon from "./KindIcon.svelte";
  import { t, fill } from "../lib/i18n";
  import { encName } from "../lib/encryption";
  import { tabsCompact } from "../lib/tabsCompact";
  import { mailStates, mailTabLabel, winlinkStates, winlinkTabLabel } from "../lib/mail";
  import {
    activeSession,
    closeSession,
    dialog,
    isDisconnecting,
    moveSession,
    requestDisconnect,
    selectSession,
    sessions,
    settings,
    target,
    unread,
    type Session,
  } from "../lib/stores";

  function punkt(s: Session): string {
    if (isDisconnecting(s)) return "conn";
    if (s.state === "Connected" || s.state === "TimerRecovery") return "on";
    if (s.state === "Disconnected") return "off";
    return "conn";
  }

  /** Tooltip des Tabs: Taste F1–F12 (nur die ersten zwölf) und Verschieben. */
  function tabTitel(i: number): string {
    const hint = $t("tab_move_hint");
    return i < 12 ? `${fill($t("tab_key"), { key: `F${i + 1}` })} · ${hint}` : hint;
  }

  /** Tooltip des X: trennen, wird getrennt (erneut = sofort) oder schließen. */
  function xTitel(s: Session): string {
    if (s.state === "Disconnected") return $t("term_close");
    return isDisconnecting(s) ? $t("term_disconnecting_tip") : $t("term_disconnect_tip");
  }

  // ---- Tabs verschieben: mit der Maus ziehen (Zeiger-Ereignisse; HTML-Ziehen
  // fängt unter Windows das Ablegen von Dateien ab) oder Strg+Umschalt+Pfeil. ----
  let leiste: HTMLDivElement | undefined = $state();
  let zug = $state<{ id: number; x0: number; aktiv: boolean; ziel: number } | null>(null);
  /** Nach einem Zug: den folgenden Klick nicht als Auswahl werten. */
  let klickSperre = false;

  /**
   * Einfügestelle für die Zeigerposition `x` in der bisherigen Reihenfolge:
   * vor dem ersten Tab, dessen Mitte rechts davon liegt; hinter allen = Anzahl.
   */
  function zielBei(x: number): number {
    const tabs = [...(leiste?.querySelectorAll<HTMLElement>(".tab") ?? [])];
    const i = tabs.findIndex((t) => {
      const r = t.getBoundingClientRect();
      return x < r.left + r.width / 2;
    });
    return i < 0 ? tabs.length : i;
  }

  /** Position nach dem Verschieben aus der Einfügestelle (der Tab selbst fällt vorher heraus). */
  function nachVerschieben(von: number, einfuegen: number): number {
    return einfuegen > von ? einfuegen - 1 : einfuegen;
  }

  function ziehStart(e: PointerEvent, s: Session): void {
    if (e.button !== 0) return;
    zug = { id: s.id, x0: e.clientX, aktiv: false, ziel: -1 };
  }

  function ziehen(e: PointerEvent): void {
    if (!zug) return;
    if (!zug.aktiv && Math.abs(e.clientX - zug.x0) < 6) return;
    if (!zug.aktiv) (e.currentTarget as HTMLElement).setPointerCapture?.(e.pointerId);
    zug = { ...zug, aktiv: true, ziel: zielBei(e.clientX) };
  }

  function ziehEnde(e: PointerEvent): void {
    if (!zug) return;
    const z = zug;
    zug = null;
    if (!z.aktiv) return;
    klickSperre = true;
    (e.currentTarget as HTMLElement).releasePointerCapture?.(e.pointerId);
    const von = $sessions.findIndex((x) => x.id === z.id);
    moveSession(z.id, nachVerschieben(von, zielBei(e.clientX)));
  }

  /** Markierung „hier einfügen“ vor Tab `i` (nicht direkt neben dem gezogenen Tab). */
  function zieleVor(i: number): boolean {
    if (!zug?.aktiv) return false;
    const von = $sessions.findIndex((x) => x.id === zug?.id);
    return zug.ziel === i && i !== von && i !== von + 1;
  }

  function auswahl(s: Session): void {
    if (klickSperre) {
      klickSperre = false;
      return;
    }
    selectSession(s.id);
  }

  function tabTaste(e: KeyboardEvent, s: Session): void {
    if (!(e.ctrlKey && e.shiftKey) || (e.key !== "ArrowLeft" && e.key !== "ArrowRight")) return;
    e.preventDefault();
    const von = $sessions.findIndex((x) => x.id === s.id);
    moveSession(s.id, von + (e.key === "ArrowLeft" ? -1 : 1));
    // Fokus bleibt auf dem verschobenen Tab.
    queueMicrotask(() => leiste?.querySelector<HTMLElement>(`.tab[data-id="${s.id}"] .tab-main`)?.focus());
  }

  // Verbundene Tabs werden erst getrennt, getrennte geschlossen.
  function schliessen(e: MouseEvent, s: Session): void {
    e.stopPropagation();
    if (s.state === "Disconnected") closeSession(s.id);
    else requestDisconnect(s.id);
  }
</script>

<div class="tabs" role="tablist" aria-label={$t("term_tabs")} bind:this={leiste} use:tabsCompact>
  {#each $sessions as s, i (s.id)}
    {@const enc = s.hamterm?.state === "active" ? (s.hamterm.security?.encryption ?? null) : null}
    <div
      class="tab"
      class:active={$activeSession === s.id}
      class:hmode={s.hamterm?.state === "active"}
      class:enc={!!enc}
      class:dragging={zug?.aktiv && zug.id === s.id}
      class:drop-before={zieleVor(i)}
      class:drop-after={zug?.aktiv && zug.ziel === $sessions.length && i === $sessions.length - 1 && zug.id !== s.id}
      data-id={s.id}
    >
      <button
        type="button"
        class="tab-main"
        role="tab"
        aria-selected={$activeSession === s.id}
        title={tabTitel(i)}
        onclick={() => auswahl(s)}
        onkeydown={(e) => tabTaste(e, s)}
        onpointerdown={(e) => ziehStart(e, s)}
        onpointermove={ziehen}
        onpointerup={ziehEnde}
        onpointercancel={() => (zug = null)}
      >
        <span class="dot {punkt(s)}"></span>
        <KindIcon call={target(s)} small />
        {#if s.hamterm?.state === "active"}
          <span class="tab-call hm-call" data-testid="tab-hm" title={$t("hmode_active")}>{mailTabLabel($mailStates, s.id, $t, $settings) ?? winlinkTabLabel($winlinkStates, s.id, $t) ?? target(s)}</span>
        {:else}
          <span class="tab-call">{mailTabLabel($mailStates, s.id, $t, $settings) ?? winlinkTabLabel($winlinkStates, s.id, $t) ?? target(s)}</span>
        {/if}
        {#if s.hamterm?.state === "active" && s.hamterm.security}
          {@const sg = s.hamterm.security}
          {@const fehler = sg.tag_failures > 0}
          {@const tr = sg.trust}
          {@const txt = fehler ? fill($t("tab_sig_failures"), { n: String(sg.tag_failures) }) : $t(`tab_sig_${tr}`)}
          <span class="tab-sig {fehler ? 'disputed' : tr}" data-testid="tab-sig" data-trust={tr} data-failures={sg.tag_failures} role="img" title={txt} aria-label={txt}>{fehler || tr === "disputed" ? "⚠" : tr === "confirmed" ? "✓" : "○"}</span>
        {/if}
        {#if enc}
          {@const et = fill($t("enc_tab"), { key: encName($t, enc) })}
          <span class="tab-enc" data-testid="tab-enc" role="img" title={et} aria-label={et}><Icon name="lock" small /></span>
        {/if}
        {#if s.hmEndedUnverified && s.hamterm?.state !== "active"}
          <span class="tab-ended" data-testid="tab-ended-unverified" title={$t("tab_hm_ended_unverified_tip")}>{$t("tab_hm_ended_unverified")}</span>
        {/if}
        {#if ($unread[s.id] ?? 0) > 0 && $activeSession !== s.id}
          <span class="badge" aria-label={`${$unread[s.id]} ${$t("tab_unread")}`}>{$unread[s.id]}</span>
        {/if}
      </button>
      <button type="button" class="tab-x" class:disconnecting={isDisconnecting(s)} title={xTitel(s)} aria-label={xTitel(s)} onclick={(e) => schliessen(e, s)}>
        <Icon name="x" small />
      </button>
    </div>
  {/each}
  <button type="button" class="tab-add" title={$t("term_new")} aria-label={$t("term_new")} onclick={() => dialog.set({ open: true, remote: "" })}>
    <Icon name="plus" />
  </button>
</div>
