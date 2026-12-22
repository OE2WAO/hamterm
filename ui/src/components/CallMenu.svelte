<script lang="ts">
  // Menü zu einem angeklickten Rufzeichen (Terminal, Mail-Leser).
  import { onMount } from "svelte";
  import { t } from "../lib/i18n";
  import { focusComposer, shouldRedirectKey } from "../lib/focus";
  import { infoFor } from "../lib/stationCache";
  import { composeRequest, mailEnabled } from "../lib/mail";
  import { dialog, settings, stationFocus, view } from "../lib/stores";
  import type { StationInfo } from "../lib/api";

  let { call, x, y, onclose }: { call: string; x: number; y: number; onclose: () => void } = $props();

  let info = $state(null as StationInfo | null);
  let menu: HTMLDivElement | undefined = $state();

  $effect(() => infoFor(call).subscribe((i) => (info = i)));

  let bekannt = $derived(info?.station != null);
  // Ohne Datenbank (info bleibt leer) gibt es nur "Verbinden".
  let verzeichnis = $derived(info !== null);
  let mail = $derived(mailEnabled($settings));

  onMount(() => {
    menu?.querySelector<HTMLElement>('[role="menuitem"]')?.focus();
  });

  function schliessen(): void {
    onclose();
    focusComposer();
  }

  function verbinden(): void {
    const port = info?.station?.preferred_port ?? null;
    dialog.set({ open: true, remote: call, ...(port !== null ? { port } : {}) });
    // Der Dialog gehört zum Terminal (auch beim Aufruf aus dem Mail-Leser).
    view.set("terminal");
    onclose();
  }

  function zeigen(): void {
    stationFocus.set(bekannt ? { call: info!.station!.call } : { call, create: true });
    view.set("stations");
    onclose();
  }

  /** Neue Mail an das Rufzeichen (ohne SSID); die Mail-Ansicht fragt bei
   *  einem geänderten Entwurf nach. */
  function mailSchreiben(): void {
    composeRequest.set({ to: call.trim().toUpperCase().replace(/-\d{1,2}$/, "") });
    view.set("mail");
    onclose();
  }

  function taste(e: KeyboardEvent): void {
    if (e.key === "Escape") {
      e.preventDefault();
      e.stopPropagation();
      schliessen();
      return;
    }
    const items = [...(menu?.querySelectorAll<HTMLElement>('[role="menuitem"]') ?? [])];
    const i = items.indexOf(document.activeElement as HTMLElement);
    if (e.key === "ArrowDown") {
      e.preventDefault();
      items[(i + 1) % items.length]?.focus();
    } else if (e.key === "ArrowUp") {
      e.preventDefault();
      items[(i - 1 + items.length) % items.length]?.focus();
    } else if (e.key === "Tab") {
      e.preventDefault();
      schliessen();
    } else if (shouldRedirectKey(e, e.target as Element | null, false)) {
      // Weitertippen: Menü schließen, das Zeichen landet im Eingabefeld.
      schliessen();
    }
  }

  // Lage im Fenster halten.
  let links = $derived(Math.max(4, Math.min(x, window.innerWidth - 230)));
  let oben = $derived(Math.max(4, Math.min(y, window.innerHeight - 140)));
</script>

<!-- svelte-ignore a11y_no_static_element_interactions -->
<div class="menu-backdrop" onmousedown={schliessen}></div>
<!-- svelte-ignore a11y_interactive_supports_focus -->
<div class="call-menu" role="menu" aria-label={`${$t("cm_title")} ${call}`} bind:this={menu} style:left="{links}px" style:top="{oben}px" onkeydown={taste}>
  <div class="cm-call">{call}</div>
  <button type="button" role="menuitem" onclick={verbinden}>{$t("cm_connect")}</button>
  {#if verzeichnis}
    <button type="button" role="menuitem" onclick={zeigen}>{bekannt ? $t("cm_show") : $t("info_add")}</button>
  {/if}
  {#if mail}
    <button type="button" role="menuitem" data-action="cm-mail" onclick={mailSchreiben}>{$t("cm_mail")}</button>
  {/if}
</div>
