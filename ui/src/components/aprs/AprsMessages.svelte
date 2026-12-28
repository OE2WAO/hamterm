<script lang="ts">
  import { framePorts } from "../../lib/portStatus";
  import Icon from "../Icon.svelte";
  import { onMount, tick } from "svelte";
  // Reiter Nachrichten: Gesprächsleiste, Verlauf, Eingabe. Bulletins nur lesen.
  import {
    aprsDeletePeer,
    aprsMarkRead,
    aprsMsgAction,
    aprsSend,
    aprsSetRoute,
    openUrl,
    type AprsMsgAction,
    type AprsMsgRow,
    type AprsRoute,
  } from "../../lib/api";
  import {
    aprsBeacon,
    aprsMessages,
    aprsMsgStyle,
    aprsOwnCall,
    aprsPeer,
    aprsRouteMap,
    BULLETINS_PEER,
    conversations,
    loadAprsRoutes,
    markReadLocal,
    aprsAscii,
    MSG_MAX_LEN,
    NET_PORT,
    msgStateLabel,
    netRouteHint,
    removeConversation,
    splitBulletin,
    type Conversation,
  } from "../../lib/aprs";
  import { dateStyle, fmtTime } from "../../lib/datetime";
  import { fill, lang, t } from "../../lib/i18n";
  import { errText } from "../../lib/engineText";
  import { HistoryCursor, sentTexts } from "../../lib/history";
  import { linkify } from "../../lib/linkify";
  import { baseCall } from "../../lib/ownCalls";
  import { aprsNet, loadAprsNet, normalizeTermStyle, settings, settingsPanel, view, windowActive } from "../../lib/stores";

  // Darstellung wie im TERMINAL: Vorgabe aus DARSTELLUNG, hier für die Sitzung umschaltbar.
  let msgStyleGlobal = $derived(normalizeTermStyle($settings?.ui?.term_style));
  let msgStyle = $derived($aprsMsgStyle ?? msgStyleGlobal);
  /**
   * Ansicht umschalten; Bezugspunkt bleibt die Nachricht am unteren Rand des Verlaufs
   * (sie steht danach wieder an derselben Stelle über dem Rand).
   */
  async function toggleStyle(): Promise<void> {
    const anchor = bottomAnchor();
    const neu = msgStyle === "simple" ? "messenger" : "simple";
    aprsMsgStyle.set(neu === msgStyleGlobal ? null : neu);
    await tick();
    restoreAnchor(anchor);
  }

  type Anchor = { id: string; gap: number } | null;

  /** Unterste (ganz oder teilweise) sichtbare Nachricht und ihr Abstand zum unteren Rand. */
  function bottomAnchor(): Anchor {
    const th = thread;
    if (!th) return null;
    const box = th.getBoundingClientRect();
    let best: Anchor = null;
    for (const el of th.querySelectorAll<HTMLElement>("[data-id]")) {
      const r = el.getBoundingClientRect();
      if (r.top < box.bottom) best = { id: el.dataset.id!, gap: box.bottom - r.bottom };
    }
    return best;
  }

  function restoreAnchor(a: Anchor): void {
    const th = thread;
    if (!th || !a) return;
    const el = th.querySelector<HTMLElement>(`[data-id="${a.id}"]`);
    if (!el) return;
    const box = th.getBoundingClientRect();
    th.scrollTop += el.getBoundingClientRect().bottom - (box.bottom - a.gap);
  }

  let stil = $derived(dateStyle($settings?.ui.date_format, $lang));
  let ownCall = $derived(aprsOwnCall($settings));
  let canSend = $derived($aprsBeacon.state === "running" || $aprsBeacon.state === "paused");
  let isBulletins = $derived($aprsPeer === BULLETINS_PEER);

  let convs = $derived.by((): Conversation[] => {
    const l = conversations($aprsMessages, ownCall);
    const p = $aprsPeer;
    if (p && !l.some((c) => c.peer === p)) l.push({ peer: p, unread: 0, last_ms: 0, bulletin: p === BULLETINS_PEER });
    return l;
  });

  let rows = $derived.by((): AprsMsgRow[] => {
    const p = $aprsPeer;
    if (!p) return [];
    const base = baseCall(ownCall);
    return $aprsMessages
      .filter((r) => (p === BULLETINS_PEER ? r.bulletin : !r.bulletin && r.peer === p) && (!base || baseCall(r.own_call) === base))
      .sort((a, b) => a.created_ms - b.created_ms || a.id - b.id);
  });

  // Weg je Gespräch (Gegenstelle groß geschrieben); fehlt ein Eintrag, gilt Automatik.
  let route = $derived<AprsRoute>(($aprsPeer && $aprsRouteMap.routes[$aprsPeer.toUpperCase()]) || "auto");
  let netUsable = $derived($aprsNet.state === "connected" && $aprsNet.verified);
  let rfUsable = $derived(framePorts($settings?.aprs?.tx_ports ?? [], $settings?.ports ?? []).length > 0);
  let netHint = $derived(netRouteHint($aprsNet, !!$settings?.aprs?.net_enabled, $t, fill));

  onMount(() => {
    void loadAprsNet();
  });

  // Beim Öffnen und bei anderem eigenen Rufzeichen: Wege gehören zum Rufzeichen.
  $effect(() => {
    void loadAprsRoutes(ownCall);
  });

  /** Umschalter eines Gesprächs im Store setzen (`undefined` = Automatik). */
  function putRoute(p: string, r: AprsRoute | undefined): void {
    aprsRouteMap.update((m) => {
      const routes = { ...m.routes };
      if (r) routes[p] = r;
      else delete routes[p];
      return { call: m.call, routes };
    });
  }

  async function setRoute(r: AprsRoute): Promise<void> {
    const p = $aprsPeer?.toUpperCase();
    if (!p || r === route) return;
    const alt = $aprsRouteMap.routes[p];
    putRoute(p, r);
    error = "";
    try {
      await aprsSetRoute(p, r);
    } catch (e) {
      putRoute(p, alt);
      error = String(e);
    }
  }

  let text = $state("");
  let error = $state("");
  // Pfeil oben/unten wie im TERMINAL: eigene Nachrichten dieses Gesprächs, auch nach einem Neustart.
  const verlauf = new HistoryCursor(() => sentTexts(rows.filter((r) => r.outgoing).map((r) => r.text)));
  let newOpen = $state(false);
  let newCall = $state("");
  let newError = $state("");
  let confirmDelete = $state(false);
  let thread: HTMLElement | undefined = $state();

  /** Verlauf bis unten sichtbar (letzte Nachricht im Blick). */
  let atBottom = $state(true);
  function onThreadScroll(): void {
    const th = thread;
    if (th) atBottom = th.scrollHeight - th.scrollTop - th.clientHeight < 4;
  }

  // Gelesen erst, wenn die letzte Nachricht des Gesprächs wirklich zu sehen war: Verlauf
  // unten, Fenster aktiv, Bereich APRS offen. Jede Zeile nur einmal versuchen.
  const tried = new Set<number>();
  $effect(() => {
    const p = $aprsPeer;
    if (!p || p === BULLETINS_PEER) return;
    if (!atBottom || !$windowActive || $view !== "aprs") return;
    const open = rows.filter((r) => !r.outgoing && !r.read && !tried.has(r.id));
    for (const r of open) tried.add(r.id);
    for (const own of new Set(open.map((r) => r.own_call))) {
      const ids = open.filter((r) => r.own_call === own).map((r) => r.id);
      void aprsMarkRead(own, p)
        .then(() => markReadLocal(own, p))
        .catch((e) => {
          console.warn("aprs_mark_read fehlgeschlagen", e);
          for (const id of ids) tried.delete(id);
        });
    }
  });

  // Verlauf unten halten.
  $effect(() => {
    void rows.length;
    void $aprsPeer;
    if (thread) {
      thread.scrollTop = thread.scrollHeight;
      onThreadScroll();
    }
  });

  // Anderes Gespräch: Eingabe der Löschbestätigung zurücknehmen.
  $effect(() => {
    void $aprsPeer;
    verlauf.reset();
    confirmDelete = false;
    error = "";
  });

  const fmt = (ms: number) => fmtTime(ms, stil);
  const stateText = (r: AprsMsgRow): string => {
    const l = msgStateLabel(r, fmt);
    return l.key ? fill($t(l.key), l.vars) : "";
  };
  const stateClass = (r: AprsMsgRow): string =>
    r.state === "acked" ? "ok" : r.state === "waiting" ? "wait" : r.state === "rejected" || r.state === "gave_up" ? "err" : "hold";

  function act(id: number, a: AprsMsgAction): void {
    void aprsMsgAction(id, a).catch((e) => (error = String(e)));
  }

  function onInput(): void {
    verlauf.reset();
    // Grenze gilt für den gesendeten Text (ü zählt als „ue“ zwei Zeichen).
    while (aprsAscii(text).length > MSG_MAX_LEN) text = [...text].slice(0, -1).join("");
  }

  async function send(): Promise<void> {
    const p = $aprsPeer;
    const s = text.trim();
    if (!p || p === BULLETINS_PEER || !s || !canSend) return;
    error = "";
    try {
      await aprsSend(p, s);
      text = "";
      verlauf.reset();
    } catch (e) {
      error = fill($t("aprs_msg_error"), { err: String(e) });
    }
  }

  function onKey(e: KeyboardEvent): void {
    if (e.key === "Enter") {
      e.preventDefault();
      void send();
      return;
    }
    if ((e.key !== "ArrowUp" && e.key !== "ArrowDown") || e.isComposing || e.shiftKey || e.altKey || e.ctrlKey || e.metaKey) return;
    const s = e.key === "ArrowUp" ? verlauf.up(text) : verlauf.down();
    if (s === null) return;
    e.preventDefault();
    text = s;
    const feld = e.currentTarget as HTMLInputElement;
    void tick().then(() => feld.setSelectionRange(s.length, s.length));
  }

  function startNew(): void {
    const c = newCall.trim().toUpperCase();
    if (!/^[A-Z0-9]{1,6}(-\d{1,2})?$/.test(c)) return;
    if (c.startsWith("BLN")) {
      newError = $t("aprs_conv_bln_denied");
      return;
    }
    newError = "";
    aprsPeer.set(c);
    newOpen = false;
    newCall = "";
  }

  function onNewKey(e: KeyboardEvent): void {
    if (e.key === "Enter") {
      e.preventDefault();
      startNew();
    } else if (e.key === "Escape") newOpen = false;
  }

  async function remove(): Promise<void> {
    const p = $aprsPeer;
    if (!p) return;
    if (!confirmDelete) {
      confirmDelete = true;
      return;
    }
    confirmDelete = false;
    const pairs = new Set(rows.map((r) => `${r.own_call}\n${r.peer}`));
    let ok = true;
    for (const k of pairs) {
      const [own, peer] = k.split("\n");
      try {
        await aprsDeletePeer(own ?? "", peer ?? "");
        removeConversation(own ?? "", peer ?? "");
      } catch (e) {
        ok = false;
        error = String(e);
      }
    }
    if (ok) aprsPeer.set(null);
  }

  function openLink(url: string): void {
    openUrl(url).catch((e) => (error = errText(e)));
  }

  function setup(): void {
    settingsPanel.set("aprs");
    view.set("settings");
  }

  /** Eingehend an genau unser Rufzeichen, aber auf einem Port ohne APRS-Senden: kein ack möglich. */
  const unacked = (r: AprsMsgRow): boolean =>
    !r.outgoing && !r.bulletin && r.own_call === ownCall && r.port !== NET_PORT && !($settings?.aprs?.tx_ports ?? []).includes(r.port);
  const otherSsid = (r: AprsMsgRow): boolean => !!ownCall && r.own_call !== ownCall;
</script>

{#snippet body(s: string)}{#each linkify(s) as p, j (j)}{#if p.kind === "url"}<span
        class="lnk"
        role="link"
        tabindex="0"
        title={p.value}
        onclick={() => openLink(p.value)}
        onkeydown={(e) => {
          if (e.key === "Enter" || e.key === " ") {
            e.preventDefault();
            openLink(p.value);
          }
        }}>{p.value}</span
      >{:else}{p.value}{/if}{/each}{/snippet}

<div class="msgs" data-slot="aprs-messages">
  <div class="convs">
    {#each convs as c (c.peer)}
      <button class="conv" type="button" data-testid="aprs-conv" aria-pressed={$aprsPeer === c.peer} onclick={() => aprsPeer.set(c.peer)}
        >{c.bulletin ? $t("aprs_conv_bulletins") : c.peer}{#if c.unread}<span class="badge">{c.unread}</span>{/if}</button
      >
    {/each}
    {#if newOpen}
      <input
        class="newcall"
        type="text"
        maxlength="9"
        data-testid="aprs-new-call"
        placeholder={$t("aprs_conv_call")}
        aria-label={$t("aprs_conv_call")}
        bind:value={newCall}
        onkeydown={onNewKey}
      />
    {:else}
      <button class="conv" type="button" data-testid="aprs-conv-new" onclick={() => (newOpen = true)}>{$t("aprs_conv_new")}</button>
    {/if}
    <button
      type="button"
      class="icon-btn stylebtn"
      data-testid="aprs-msg-style"
      title={$t(msgStyle === "simple" ? "aprs_style_to_messenger" : "aprs_style_to_simple")}
      aria-label={$t(msgStyle === "simple" ? "aprs_style_to_messenger" : "aprs_style_to_simple")}
      onclick={toggleStyle}><Icon name={msgStyle === "simple" ? "bubble" : "lines"} small /></button
    >
  </div>
  {#if newError}<div class="hint-line err" role="alert" data-testid="aprs-new-error">{newError}</div>{/if}

  {#if !$aprsPeer}
    <div class="none">{convs.length ? $t("aprs_conv_pick") : $t("aprs_conv_none")}</div>
  {:else}
    {#if !isBulletins}
      <div class="route" role="group" aria-label={$t("aprs_route_label")} data-testid="aprs-route">
        <span class="lbl">{$t("aprs_route_label")}</span>
        <button type="button" data-testid="aprs-route-auto" aria-pressed={route === "auto"} onclick={() => setRoute("auto")}
          >{$t("aprs_route_auto")}</button
        >
        <button
          type="button"
          data-testid="aprs-route-rf"
          aria-pressed={route === "rf"}
          disabled={!rfUsable}
          title={rfUsable ? "" : $t("aprs_route_rf_hint")}
          onclick={() => setRoute("rf")}>{$t("aprs_route_rf")}</button
        >
        <button
          type="button"
          data-testid="aprs-route-net"
          aria-pressed={route === "net"}
          disabled={!netUsable}
          title={netHint}
          onclick={() => setRoute("net")}>{$t("aprs_route_net")}</button
        >
        {#if !netUsable}<span class="hint">{netHint}</span>{/if}
        {#if !rfUsable}<span class="hint">{$t("aprs_route_rf_hint")}</span>{/if}
      </div>
    {/if}
    <div class="thread" class:simple={msgStyle === "simple"} bind:this={thread} onscroll={onThreadScroll} data-testid="aprs-thread">
      {#each rows as r (r.id)}
        {#if r.bulletin}
          {@const b = splitBulletin(r.peer)}
          <div class="bub" data-id={r.id}>
            <span class="who">{b.from}›</span>{@render body(r.text)}
            <div class="meta"><span>{b.id}</span><span>{b.from}</span><span>{fmt(r.created_ms)}</span></div>
          </div>
        {:else if r.outgoing}
          <div class="bub me" data-id={r.id}>
            <span class="who">{r.own_call}›</span>{@render body(r.text)}
            <div class="meta">
              <span>{fmt(r.created_ms)}</span>{#if r.port > 0}<span class="way" data-testid="aprs-way-tag"
                  >{$t(r.port === NET_PORT ? "aprs_msg_way_net" : "aprs_msg_way_rf")}</span
                >{/if}<span class="st {stateClass(r)}">{stateText(r)}</span>
            </div>
            {#if r.state === "waiting" || r.state === "queued" || r.state === "paused" || r.state === "gave_up"}
              <div class="mini">
                {#if r.state !== "paused"}<button type="button" data-act="kick" onclick={() => act(r.id, "kick")}>{$t("aprs_msg_again")}</button>{/if}
                {#if r.state === "waiting" || r.state === "queued"}<button type="button" data-act="pause" onclick={() => act(r.id, "pause")}
                    >{$t("aprs_msg_pause")}</button
                  >{/if}
                {#if r.state === "paused"}<button type="button" data-act="resume" onclick={() => act(r.id, "resume")}>{$t("aprs_msg_resume")}</button>{/if}
                {#if r.state !== "gave_up"}<button type="button" data-act="discard" onclick={() => act(r.id, "discard")}>{$t("aprs_msg_discard")}</button>{/if}
              </div>
            {/if}
          </div>
        {:else}
          <div class="bub" data-id={r.id}>
            <span class="who">{r.peer}›</span>{@render body(r.text)}
            <div class="meta">
              <span>{r.peer} · {fmt(r.created_ms)}</span>
              {#if otherSsid(r)}<span>{fill($t("aprs_msg_to_own"), { call: r.own_call })}</span>{/if}
              {#if unacked(r)}<span class="st err">{$t("aprs_msg_unacked")}</span>{/if}
            </div>
          </div>
        {/if}
      {/each}
    </div>
    {#if isBulletins}
      <div class="hint-line">{$t("aprs_bln_readonly")}</div>
    {:else}
      <div class="compose"><div class="inrow">
        <input
          type="text"
          data-testid="aprs-input"
          maxlength={MSG_MAX_LEN}
          aria-label={$t("aprs_msg_input")}
          disabled={!canSend}
          bind:value={text}
          oninput={onInput}
          onkeydown={onKey}
        />
        <span class="cnt" data-testid="aprs-count">{aprsAscii(text).length}/{MSG_MAX_LEN}</span>
        <button
          class="send"
          type="button"
          data-testid="aprs-send"
          title={$t("aprs_msg_send")}
          aria-label={$t("aprs_msg_send")}
          disabled={!canSend || !text.trim()}
          onclick={send}><Icon name="send" /></button
        >
      </div></div>
      {#if !canSend}
        <div class="hint-line">
          <button class="link" type="button" data-testid="aprs-setup-link" onclick={setup}>{$t("aprs_msg_setup")}</button>
        </div>
      {:else}
        <div class="hint-line">{fill($t("aprs_msg_to"), { call: $aprsPeer })}</div>
      {/if}
    {/if}
    {#if error}<div class="hint-line err" role="alert">{error}</div>{/if}
    <div class="foot">
      <button class="mini-btn" type="button" data-testid="aprs-delete" onclick={remove}
        >{confirmDelete ? $t("aprs_msg_delete_sure") : $t("aprs_msg_delete")}</button
      >
    </div>
  {/if}
</div>

<style>
  .route {
    display: flex;
    align-items: center;
    gap: 4px;
    padding: 6px 10px;
    border-bottom: 1px solid var(--line-soft);
    flex: none;
    flex-wrap: wrap;
    font-size: 12px;
  }
  .route .lbl,
  .route .hint {
    color: var(--muted);
  }
  .route .lbl {
    margin-right: 4px;
  }
  .route button {
    border: 1px solid var(--line);
    background: var(--surface-2);
    color: var(--fg);
    border-radius: 999px;
    padding: 2px 10px;
    font-size: 12px;
    cursor: pointer;
  }
  .route button[aria-pressed="true"] {
    background: var(--accent-soft);
    border-color: var(--accent);
    color: var(--accent);
  }
  .route button:disabled {
    opacity: 0.5;
    cursor: not-allowed;
  }
  .way {
    border: 1px solid var(--line);
    border-radius: 999px;
    padding: 0 6px;
    font-size: 10.5px;
  }
  .msgs {
    display: flex;
    flex-direction: column;
    flex: 1;
    min-height: 0;
  }
  .convs {
    display: flex;
    gap: 4px;
    padding: 8px 10px;
    border-bottom: 1px solid var(--line-soft);
    flex-wrap: wrap;
    flex: none;
  }
  .conv {
    border: 1px solid var(--line);
    background: var(--surface-2);
    border-radius: 999px;
    padding: 3px 10px;
    font: 600 12px var(--font-mono);
    cursor: pointer;
    color: var(--fg);
  }
  .conv[aria-pressed="true"] {
    background: var(--accent-soft);
    border-color: var(--accent);
    color: var(--accent);
  }
  .conv .badge {
    background: var(--accent);
    color: var(--accent-ink);
    border-radius: 999px;
    font: 600 10px var(--font-ui);
    padding: 0 5px;
    margin-left: 4px;
  }
  .newcall {
    width: 110px;
    padding: 3px 8px;
    border: 1px solid var(--line);
    border-radius: 999px;
    background: var(--surface-2);
    font: 600 12px var(--font-mono);
    text-transform: uppercase;
  }
  .none {
    padding: 14px;
    color: var(--faint);
    font-size: 12.5px;
  }
  .thread {
    flex: 1;
    min-height: 0;
    overflow: auto;
    padding: 10px 12px;
    display: flex;
    flex-direction: column;
    gap: 8px;
  }
  .bub {
    max-width: 82%;
    padding: 7px 10px;
    border-radius: 10px;
    font-size: 13px;
    background: var(--surface-2);
    border: 1px solid var(--line-soft);
    overflow-wrap: anywhere;
    align-self: flex-start;
  }
  /* Name vor dem Text nur in der Ansicht „Einfach“. */
  .who {
    display: none;
  }
  .stylebtn {
    margin-left: auto;
    width: 28px;
    height: 28px;
  }
  /* „Einfach“: schlichte Zeilen wie im TERMINAL, Zeit und Zustand dahinter. */
  .thread.simple {
    gap: 0;
    font-family: var(--font-term);
  }
  .bub .lnk {
    cursor: pointer;
  }
  .thread.simple .bub {
    max-width: none;
    align-self: stretch;
    background: none;
    border: 0;
    border-radius: 0;
    padding: 2px 0;
  }
  .thread.simple .who {
    display: inline;
    font-weight: 600;
    margin-right: 6px;
    color: var(--t-peer);
  }
  .thread.simple .bub.me .who {
    color: var(--t-own);
  }
  .thread.simple .bub .meta {
    display: inline-flex;
    margin: 0 0 0 10px;
  }
  .bub.me {
    align-self: flex-end;
    background: var(--accent-soft);
    border-color: color-mix(in srgb, var(--accent) 30%, transparent);
  }
  /* Mit `.bub` davor: muss die gleichnamige Regel in theme.css sicher überstimmen. */
  .bub .meta {
    display: flex;
    flex-wrap: wrap;
    gap: 8px;
    font-size: 11px;
    color: var(--faint);
    margin-top: 3px;
    /* theme.css verbietet hier den Umbruch; ein langer Zustand ragte sonst aus dem Feld. */
    white-space: normal;
    line-height: 1.4;
  }
  .bub .meta > span {
    min-width: 0;
    overflow-wrap: anywhere;
  }
  .st {
    font-weight: 600;
  }
  .st.ok {
    color: var(--ok);
  }
  .st.wait {
    color: var(--warn);
  }
  .st.err {
    color: var(--err);
  }
  .st.hold {
    color: var(--muted);
  }
  .mini {
    display: flex;
    flex-wrap: wrap;
    gap: 4px;
    margin-top: 5px;
  }
  .mini button,
  .mini-btn {
    border: 1px solid var(--line);
    background: var(--surface);
    border-radius: 6px;
    font-size: 11px;
    padding: 1px 7px;
    cursor: pointer;
    color: var(--fg);
  }
  /* Wie das Eingabefeld im TERMINAL: ein Feld über die ganze Breite,
     Zähler und Senden-Symbol rechts darin. */
  .compose {
    border-top: 1px solid var(--line);
    padding: 8px 10px;
    flex: none;
  }
  .compose .inrow {
    align-items: center;
    padding: 4px 4px 4px 10px;
    min-width: 0;
  }
  .compose input {
    flex: 1 1 auto;
    width: auto;
    min-width: 0;
    height: 34px;
    padding: 0 2px;
    border: 0;
    background: transparent;
    box-shadow: none !important;
    outline: none;
  }
  .compose .send:disabled {
    opacity: 0.45;
    cursor: not-allowed;
  }
  .cnt {
    flex: none;
    font-size: 11px;
    color: var(--faint);
    font-variant-numeric: tabular-nums;
    width: 38px;
    text-align: right;
  }
  .hint-line {
    font-size: 11.5px;
    color: var(--muted);
    padding: 0 12px 8px;
    flex: none;
  }
  .hint-line.err {
    color: var(--err);
  }
  .link {
    border: 0;
    background: transparent;
    padding: 0;
    color: var(--accent);
    cursor: pointer;
    font-size: 11.5px;
    text-decoration: underline;
  }
  .foot {
    padding: 0 12px 8px;
    flex: none;
    text-align: right;
  }
</style>
