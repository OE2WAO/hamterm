<script lang="ts">
  import { engineText, errText } from "../lib/engineText";
  import Icon from "./Icon.svelte";
  import { t, fill, lang } from "../lib/i18n";
  import { keyDecisionPending, requestKeyDialog, openKeyCheck, lastError, peerKey, peerSignal, peerTxDelay, portAudio, portBadFrames, portExtModem, portFx25, requestPeerInfo, sessionPath, transfers, transfersAlt, sessions, settings, stationFocus, target, view, type Session } from "../lib/stores";
  import { openUrl, type StationInfo, type StationKind } from "../lib/api";
  import { encName } from "../lib/encryption";
  import { formatDistance, formatPercent, formatRate } from "../lib/format";
  import { units } from "../lib/units";
  import { dateStyle, fmtDateTime, fmtTimeSec } from "../lib/datetime";
  import { KIND_ICON, kindClass } from "../lib/stationKind";
  import { infoFor } from "../lib/stationCache";
  import { clipSoftware } from "../lib/stationSoftware";

  let { session }: { session: Session } = $props();

  let portName = $derived(
    $settings?.ports.find((p) => p.id === session.port)?.name ?? `#${session.port}`,
  );
  let pfad = $derived([session.local, ...session.via, session.remote, ...session.hops].join(" › "));
  let zeitStil = $derived(dateStyle($settings?.ui?.date_format, $lang));
  let seit = $derived(session.since ? fmtTimeSec(session.since, zeitStil) : $t("value_none"));
  let st = $derived(session.stats);
  // Die Prop kann veraltet sein; Peer-Zustand immer aus dem Store lesen.
  let live = $derived($sessions.find((s) => s.id === session.id) ?? session);
  // Abholen nur bei bestehender Verbindung (auch während Wiederholungen, wie die Engine).
  let abholbar = $derived(!!live.peer && (live.state === "Connected" || live.state === "TimerRecovery"));

  // Soundkarten-Port: Kanal belegt (DCD) oben rechts; gemessene TXDelay der direkt gehörten
  // Station (erster Digipeater, sonst die Gegenstelle).
  let audio = $derived($portAudio[live.port]);
  let nachbar = $derived(live.via[0] ?? live.remote);
  let txd = $derived($peerTxDelay[peerKey(live.port, nachbar)]);
  let signal = $derived($peerSignal[peerKey(live.port, nachbar)]);
  // Prüfsummenfehler gelten für den Port: Der Absender eines gestörten Rahmens ist nicht lesbar.
  let gestoert = $derived($portBadFrames[live.port] ?? 0);
  let fx25 = $derived($portFx25[live.port]);

  // Port mit externem Modem: Zustand des Modems (nur solange die Verbindung besteht).
  let modemPort = $derived($settings?.ports.find((p) => p.id === live.port)?.kind?.type === "external_modem");
  let modem = $derived(modemPort && live.state !== "Disconnected" ? $portExtModem[live.port] : undefined);

  // hamterm-Modus: Zähler und Kanäle (Abschnitt „Verbindung“).
  let hm = $derived(live.hamterm);
  let modus = $derived(hm?.state === "active" ? "active" : hm?.state === "offered" ? "offered" : "terminal");
  let hs = $derived(hm?.stats);
  let kanaele = $derived.by(() => {
    const l = [$t("info_conn_ch_base")];
    for (const x of [$transfers[session.id], $transfersAlt[session.id]]) {
      if (x && x.protocol === "hamterm" && (x.state === "running" || x.state === "waiting")) l.push($t(x.direction === "tx" ? "info_conn_ch_tx" : "info_conn_ch_rx"));
    }
    return l.join(", ");
  });
  // Mittlerer Durchsatz über die Verbindungsdauer (Bytes/s je Richtung).
  let durchsatz = $derived.by(() => {
    if (!st || !live.since) return null;
    const s = Math.max(1, (Date.now() - live.since) / 1000);
    return `↑ ${formatRate(st.tx_bytes / s)} / ↓ ${formatRate(st.rx_bytes / s)}`;
  });

  // Kurzzeile: unter 1 s in ms, darüber in s mit einer Nachkommastelle.
  function kurz(v: number | undefined): string {
    if (v == null) return "?";
    if (v < 1000) return `${v} ms`;
    return `${new Intl.NumberFormat($lang, { maximumFractionDigits: 1, minimumFractionDigits: 1 }).format(v / 1000)} s`;
  }

  // Zeitwerte: unter 10 s in ms, darüber in s.
  function ms(v: number | undefined): string {
    if (v == null) return "?";
    return v < 10_000 ? `${v} ms` : `${Math.round(v / 1000)} s`;
  }

  // Laufzeit-Modell: Grundzeit + Zeit je Byte (eine Nachkommastelle, Trenner nach Sprache) ± Abweichung.
  function rttModel(base: number, perByteUs: number | null | undefined, dev: number | null | undefined): string {
    const f = new Intl.NumberFormat($lang, { minimumFractionDigits: 1, maximumFractionDigits: 1 });
    return fill($t("info_ax_rtt_model_value"), {
      base: String(base),
      perbyte: f.format((perByteUs ?? 0) / 1000),
      dev: String(dev ?? 0),
    });
  }

  // Die Info folgt der aktuellen Station (nach Weiterverbinden das Ziel hinter dem Knoten).
  let ziel = $derived(target(session));
  let info = $state(null as StationInfo | null);
  $effect(() => {
    info = null;
    return infoFor(ziel).subscribe((i) => (info = i));
  });
  let sta = $derived(info?.station ?? null);
  // Verbunden mit einer SSID, für die es keinen eigenen Eintrag gibt (z. B. OE2XZR-8, gespeichert ist OE2XZR).
  let andereSsid = $derived(sta !== null && normCall(sta.call) !== normCall(ziel));
  let kind: StationKind = $derived(sta?.kind ?? "User");
  let letzte = $derived(
    info?.stats.last_ms != null ? fmtDateTime(info.stats.last_ms, dateStyle($settings?.ui.date_format, $lang)) : $t("value_none"),
  );

  function bevorzugt(id: number): string {
    return (
      $settings?.ports.find((p) => p.id === id)?.name ??
      fill($t("sv_f_port_unknown"), { id: String(id) })
    );
  }
  function bearbeiten(): void {
    stationFocus.set({ call: sta?.call ?? ziel });
    view.set("stations");
  }
  function normCall(c: string): string {
    return c.trim().toUpperCase().replace(/-0$/, "");
  }
  function ssidHinzufuegen(): void {
    if (!sta) return;
    stationFocus.set({ call: normCall(ziel), create: true, template: sta });
    view.set("stations");
  }
  function uebernehmen(): void {
    // Erstes Übernehmen: der Pfad, über den die Verbindung zustande kam, wandert mit.
    stationFocus.set({ call: ziel, create: true, path: sessionPath(live) });
    view.set("stations");
  }
  function abholen(): void {
    void requestPeerInfo(live.id, ziel);
  }
  function web(url: string): void {
    openUrl(url).catch((e) => lastError.set(errText(e)));
  }
</script>

{#snippet dcdChip()}
  {#if audio}
    <span class="ll ll-dcd" class:on={audio.dcd} data-testid="ll-dcd" data-on={audio.dcd} title={$t(audio.dcd ? "ll_dcd_on" : "ll_dcd_off")}
      ><span class="ll-dot"></span>DCD</span
    >
  {/if}
{/snippet}

<aside class="info">
  {#if live.stats?.t1_ms == null || live.state === "Disconnected"}
    <!-- Leiste immer da: gleiche Höhe wie die Titelleiste des Terminals. -->
    <div class="linkline" data-testid="link-line" aria-label={$t("ll_label")}>
      <span class="ll-off" data-testid="ll-off">{$t(`state_${live.state}`)}</span>
      {@render dcdChip()}
    </div>
  {:else}
    {@const ls = live.stats}
    {@const tries = ls.tries ?? 0}
    {@const n2 = ls.n2 ?? 10}
    {@const u = ls.unacked ?? 0}
    <div class="linkline" data-testid="link-line" aria-label={$t("ll_label")}>
      <span class="ll" class:run={ls.t1_running} data-testid="ll-t1" title={fill($t(ls.t1_running ? "ll_t1_running" : "ll_t1"), { v: kurz(ls.t1_ms) })}
        ><Icon name="clock" small />{kurz(ls.t1_ms)}</span
      >
      <span class="ll {u === 0 ? '' : u >= (ls.maxframe ?? 7) ? 'err' : 'warn'}" data-testid="ll-u" title={fill($t("ll_u"), { n: String(u), max: String(ls.maxframe ?? "?") })}>U{u}</span>
      <span class="ll" data-testid="ll-m" title={fill($t("ll_m"), { n: String(ls.window ?? ls.maxframe ?? "?"), max: String(ls.maxframe ?? "?") })}
        >M{ls.window ?? ls.maxframe ?? "?"}</span
      >
      <span class="ll {tries === 0 ? '' : tries >= Math.max(1, n2 - 2) ? 'err' : 'warn'}" data-testid="ll-t" title={fill($t(tries === 0 ? "ll_t0" : "ll_t"), { n: String(tries), max: String(n2) })}>T{tries}</span>
      {#if ls.queued}<span class="ll" data-testid="ll-q" title={fill($t("ll_q"), { n: String(ls.queued) })}>Q{ls.queued}</span>{/if}
      {#if ls.peer_busy}<span class="ll err" data-testid="ll-busy" title={$t("ll_busy")}>RNR</span>{/if}
      {#if hm?.state === "active" && hm.security}
        {@const tr = hm.security.trust}
        <button type="button" class="ll ll-sig {tr}" data-testid="ll-sig" data-trust={tr} title={fill($t(`term_sig_${tr}`), { call: hm.security.peer_call })} aria-label={fill($t(`term_sig_${tr}`), { call: hm.security.peer_call })} onclick={() => openKeyCheck(session.id)}
          ><Icon name={tr === "confirmed" ? "shield-check" : tr === "disputed" ? "shield-alert" : "shield"} small /></button
        >
      {:else if hm?.no_signature}
        <span class="ll ll-sig nosig" data-testid="ll-nosig" role="img" title={$t("sys_hm_no_signature")} aria-label={$t("sys_hm_no_signature")}><Icon name="shield-off" small /></span>
      {/if}
      {@render dcdChip()}
    </div>
  {/if}
  <div class="inf-head">
    <div class="avatar {kindClass(kind)}"><Icon name={KIND_ICON[kind]} /></div>
    <div>
      <div class="inf-call">{ziel}</div>
      <div class="inf-name">{sta?.name ? `${sta.name} · ` : ""}{$t(`state_${session.state}`)}</div>
    </div>
  </div>
  <div class="chips">
    {#if sta}<span class="chip {kindClass(kind)}">{$t(`sv_kind_${kind}`)}</span>{/if}
    <span class="chip k-user">{session.incoming ? $t("dir_in") : $t("dir_out")}</span>
    <span class="chip">{portName}</span>
    {#if live.peer}<span class="chip hm" data-testid="chip-hamterm">hamterm {live.peer}</span>
    {:else if live.software}<span class="chip" data-testid="chip-software" title={fill($t("info_software_hint"), { software: live.software })}>{clipSoftware(live.software)}</span>{/if}
  </div>
  {#if info}
    <div class="sec">
      {#if sta}
        <dl class="kv">
          {#if sta.name}<dt>{$t("sv_f_name")}</dt><dd>{sta.name}</dd>{/if}
          {#if sta.qth}<dt>{$t("sv_f_qth")}</dt><dd>{sta.qth}</dd>{/if}
          {#if sta.locator}<dt>{$t("sv_f_loc")}</dt><dd>{sta.locator}</dd>{/if}
          {#if info.distance_km != null}
            <dt>{$t("info_distance")}</dt><dd>{formatDistance(info.distance_km, info.bearing_deg, info.compass, $units.dist)}</dd>
          {/if}
          <dt>{$t("info_last")}</dt><dd>{letzte}</dd>
          <dt>{$t("info_count")}</dt><dd>{info.stats.count}</dd>
          {#if sta.email}<dt>{$t("sv_f_email")}</dt><dd>{sta.email}</dd>{/if}
          {#if sta.preferred_port !== null}<dt>{$t("sv_f_port")}</dt><dd>{bevorzugt(sta.preferred_port)}</dd>{/if}
          {#if sta.path}<dt>{$t("sv_f_path")}</dt><dd class="mono">{sta.path}</dd>{/if}
          {#if sta.website}
            <dt>{$t("sv_f_web")}</dt>
            <dd><button type="button" class="lnk-btn" onclick={() => web(sta.website)}>{sta.website}</button></dd>
          {/if}
        </dl>
        {#if sta.notes}<p class="inf-notes" aria-label={$t("sv_f_notes")}>{sta.notes}</p>{/if}
      {:else}
        <div class="inf-name">{$t("info_unknown")}</div>
      {/if}
      <div class="inf-actions">
        {#if sta}
          <button type="button" class="btn sm" onclick={bearbeiten}>{$t("info_edit")}</button>
          {#if andereSsid}
            <button type="button" class="btn sm" data-add-ssid title={fill($t("info_add_ssid_tip"), { call: normCall(ziel) })} onclick={ssidHinzufuegen}
              >{$t("info_add_ssid")}</button
            >
          {/if}
        {:else}
          <button type="button" class="btn sm" onclick={uebernehmen}>{$t("info_add")}</button>
        {/if}
        {#if abholbar}
          <button type="button" class="btn sm" disabled={live.peerBusy} title={fill($t("info_fetch_tip"), { call: ziel })} onclick={abholen}
            >{$t("info_fetch")}</button
          >
        {/if}
      </div>
    </div>
  {/if}
  <div class="sec">
    <dl class="kv">
      <dt>{$t("info_path")}</dt><dd>{pfad}</dd>
      {#if session.hops.length}<dt>{$t("info_node")}</dt><dd>{session.remote}</dd>{/if}
      <dt>{$t("info_port")}</dt><dd>{portName}</dd>
      {#if modem}
        <dt>{$t("info_em_remote")}</dt><dd data-testid="em-remote">{modem.remote ?? $t("value_none")}</dd>
        <dt>{$t("info_em_bandwidth")}</dt><dd data-testid="em-bandwidth">{modem.bandwidth ? `${modem.bandwidth} Hz` : $t("value_none")}</dd>
        <dt>{$t("info_em_channel")}</dt><dd data-testid="em-channel">{$t(modem.busy ? "port_dev_busy" : "port_dev_free")}</dd>
        <dt>{$t("info_em_buffer")}</dt><dd data-testid="em-buffer">{fill($t("info_em_bytes"), { n: String(modem.buffer) })}</dd>
      {/if}
      {#if txd}
        <dt>{$t("info_peer_txdelay")}</dt>
        <dd data-testid="peer-txdelay" title={fill($t("info_peer_txdelay_tip"), { call: nachbar, time: fmtTimeSec(txd.at, zeitStil) })}>{txd.ms} ms</dd>
      {/if}
      {#if signal}
        <dt>{$t("info_signal")}</dt>
        <dd data-testid="peer-signal" title={fill($t("info_signal_tip"), { call: nachbar, avg: String(Math.round(signal.avg)), time: fmtTimeSec(signal.at, zeitStil) })}
          >{signal.quality} % · {Math.round(signal.level)} dB</dd
        >
      {/if}
      {#if audio || gestoert}
        <dt>{$t("info_bad_frames")}</dt><dd data-testid="bad-frames" title={$t("info_bad_frames_tip")}>{gestoert}</dd>
      {/if}
      {#if fx25}
        <dt>{$t("info_fx25")}</dt>
        <dd data-testid="fx25" title={$t("info_fx25_tip")}>{fill($t("info_fx25_value"), { rescued: String(fx25.rescued), frames: String(fx25.frames) })}</dd>
      {/if}
      <dt>{$t("info_since")}</dt><dd>{seit}</dd>
      <dt>{$t("info_frames")}</dt><dd>{st ? `${st.tx_frames} / ${st.rx_frames}` : $t("value_none")}</dd>
      <dt>{$t("info_retries")}</dt><dd>{st ? st.retries : $t("value_none")}</dd>
      <dt>{$t("info_rtt")}</dt><dd>{st?.rtt_ms != null ? `${st.rtt_ms} ms` : $t("value_none")}</dd>
    </dl>
  </div>
  {#if hm && (hm.no_signature || (hm.state === "active" && (hm.authenticating || hm.security)))}
    {@const sec = hm.security}
    <div class="sec" data-testid="info-sec">
      <h4 class="sec-h">{$t("info_sec")}</h4>
      <dl class="kv">
        {#if sec}
          <dt>{$t("info_sec_signature")}</dt>
          <dd data-testid="sec-sig" class:sec-warn={sec.trust === "disputed"}>{$t(`info_sec_sig_${sec.trust}`)}</dd>
          <dt>{$t("info_sec_fp")}</dt><dd data-testid="sec-fp">{sec.peer_fingerprint}</dd>
          <dt>{$t("info_sec_code")}</dt><dd data-testid="sec-code">{sec.check_code}</dd>
          <dt>{$t("info_sec_failures")}</dt><dd data-testid="sec-failures" class:sec-warn={sec.tag_failures > 0}>{sec.tag_failures}</dd>
          <dt>{$t("info_sec_method")}</dt><dd data-testid="sec-method">{$t("info_sec_method_val")}</dd>
          <dt>{$t("info_sec_enc")}</dt><dd data-testid="sec-enc" class:sec-enc-on={!!sec.encryption}>{sec.encryption ? fill($t("enc_mark"), { key: encName($t, sec.encryption) }) : $t("info_sec_enc_off")}</dd>
          {#if keyDecisionPending(sec)}
            <dt></dt><dd><button type="button" class="btn sm" data-testid="sec-decide" onclick={() => requestKeyDialog(session.id)}>{$t("info_sec_decide")}</button></dd>
          {:else if sec.trust === "unconfirmed"}
            <dt></dt><dd><button type="button" class="btn sm" data-testid="sec-check" onclick={() => openKeyCheck(session.id)}>{$t("info_sec_check")}</button></dd>
          {/if}
        {:else if hm.authenticating}
          <dt>{$t("info_sec_auth")}</dt><dd data-testid="sec-auth">{$t("info_sec_auth_running")}</dd>
        {:else}
          <dt>{$t("info_sec_signature")}</dt><dd data-testid="sec-none" class:sec-warn={true}>{$t("info_sec_none")}</dd>
        {/if}
      </dl>
    </div>
  {/if}
  <div class="sec" data-testid="info-conn">
    <h4 class="sec-h">{$t("info_conn")}</h4>
    <dl class="kv">
      <dt>{$t("info_conn_mode")}</dt><dd data-testid="conn-mode">{$t(`info_conn_mode_${modus}`)}</dd>
      {#if modus === "active" && hm && hs}
        <dt>{$t("info_conn_protocol")}</dt><dd>v{hm.protocol}</dd>
        <dt>{$t("info_conn_peer")}</dt><dd>hamterm {hm.peer_version ?? ""}{hm.peer_caps ? ` (${hm.peer_caps})` : ""}</dd>
        <dt>{$t("info_conn_channels")}</dt><dd>{kanaele}</dd>
        <dt>{$t("info_conn_sent")}</dt><dd>{fill($t("info_conn_sent_val"), { payload: String(hs.payload_tx), wire: String(hs.wire_tx) })}</dd>
        <dt>{$t("info_conn_received")}</dt><dd>{fill($t("info_conn_recv_val"), { payload: String(hs.payload_rx), wire: String(hs.wire_rx) })}</dd>
        <dt>{$t("info_conn_overhead")}</dt>
        <dd data-testid="conn-overhead">{formatPercent(hs.wire_tx + hs.wire_rx - hs.payload_tx - hs.payload_rx, hs.wire_tx + hs.wire_rx)}</dd>
        <dt>{$t("info_conn_blocks")}</dt><dd>{hs.blocks_tx} / {hs.blocks_rx}</dd>
        {#if hm.dict != null}
          {@const raw = hs.chat_raw_tx + hs.chat_raw_rx}
          {@const sent = hs.chat_sent_tx + hs.chat_sent_rx}
          <dt>{$t("info_conn_comp")}</dt>
          <dd data-testid="conn-comp">{fill($t("info_conn_comp_val"), { dict: String(hm.dict), raw: String(raw), sent: String(sent), pct: formatPercent(raw - sent, raw) })}</dd>
        {/if}
      {/if}
      {#if durchsatz}<dt>{$t("info_conn_rate")}</dt><dd>{durchsatz}</dd>{/if}
      {#if live.stats?.t1_ms != null}
        {@const ls = live.stats}
        <dt>{$t("info_ax_t1")}</dt><dd data-testid="ax-t1">{ms(ls.t1_ms)}{ls.t1_running ? ` · ${$t("info_ax_running")}` : ""}</dd>
        {#if ls.rtt_base_ms != null}
          <dt>{$t("info_ax_rtt_model")}</dt><dd data-testid="ax-rtt-model">{rttModel(ls.rtt_base_ms, ls.rtt_per_byte_us, ls.rtt_dev_ms)}</dd>
        {/if}
        <dt>{$t("info_ax_t2")}</dt><dd>{ms(ls.t2_ms)}{ls.t2_running ? ` · ${$t("info_ax_running")}` : ""}</dd>
        <dt>{$t("info_ax_t3")}</dt><dd>{ms(ls.t3_ms)}</dd>
        <dt>{$t("info_ax_tries")}</dt><dd data-testid="ax-tries">{ls.tries ?? 0} / {ls.n2 ?? "?"}</dd>
        <dt>{$t("info_ax_unacked")}</dt>
        <dd data-testid="ax-unacked">{ls.unacked ?? 0} / {ls.maxframe ?? "?"}{ls.queued ? ` · ${fill($t("info_ax_queued"), { n: String(ls.queued) })}` : ""}</dd>
        <dt>{$t("info_ax_maxframe")}</dt><dd>{ls.window ?? ls.maxframe ?? "?"} / {ls.maxframe ?? "?"}</dd>
        <dt>{$t("info_ax_paclen")}</dt><dd>{ls.paclen ?? "?"}</dd>
        {#if ls.peer_busy}<dt>{$t("info_ax_busy")}</dt><dd>{$t("info_ax_busy_yes")}</dd>{/if}
      {/if}
      {#if hm?.reason}<dt>{$t("info_conn_reason")}</dt><dd>{engineText(hm.reason, $t)}</dd>{/if}
    </dl>
  </div>
</aside>
