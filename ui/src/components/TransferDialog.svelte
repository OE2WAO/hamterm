<script lang="ts">
  import { errText } from "../lib/engineText";
  import { onMount } from "svelte";
  import { open } from "@tauri-apps/plugin-dialog";
  import HelpButton from "./HelpButton.svelte";
  import Icon from "./Icon.svelte";
  import { dialogPages } from "../lib/help";
  import { t, fill } from "../lib/i18n";
  import { fileInfo, prepareImage, savePastedImage, sendFile, type TxCompression } from "../lib/api";
  import { formatBytes } from "../lib/format";
  import { COMPRESSIONS, compressionFor, durationParts, isActive, isImageName, linkRate, MAX_FILE_BYTES, type SendProtocol } from "../lib/transfer";
  import { sessions, settings, transfers, transfersAlt, type Session } from "../lib/stores";

  let {
    session,
    onclose,
    initialPath,
    pastedImage,
  }: { session: Session; onclose: () => void; initialPath?: string; pastedImage?: Blob } = $props();

  const VERFAHREN: SendProtocol[] = ["autobin", "didadit", "yapp"];
  // hamterm steht immer zur Wahl; ohne aktiven Modus gesperrt, mit Grund.
  const ALLE: ("hamterm" | SendProtocol)[] = ["hamterm", ...VERFAHREN];

  const OPTIONEN: { v: TxCompression; title: string; sub: string }[] = [
    { v: "none", title: "xfer_c_none", sub: "xfer_c_none_sub" },
    { v: "zip", title: "xfer_c_zip", sub: "xfer_c_zip_sub" },
    { v: "huffman", title: "xfer_c_huffman", sub: "xfer_c_huffman_sub" },
  ];

  let pfad = $state("");
  let datei = $state<{ name: string; size: number } | null>(null);
  let verfahren = $state<SendProtocol>("autobin");
  let kompression = $state<TxCompression>("zip");
  let vorschlag = $state<TxCompression | null>(null);
  let fehler = $state("");
  let laeuft = $state(false);

  // hamterm-Modus aktiv: nur das hamterm-Verfahren (ohne Kompression); der Stand kommt aus dem Store.
  let hmState = $derived(($sessions.find((x) => x.id === session.id) ?? session).hamterm?.state ?? "off");
  let hamterm = $derived(hmState === "active");
  // Warum ein Verfahren gerade nicht geht (leer = wählbar).
  function sperre(p: SendProtocol | "hamterm"): string {
    if (p !== "hamterm") return hamterm ? $t("xfer_locked_hmode") : "";
    if (hamterm) return "";
    if ($settings?.advanced?.hamterm_mode === false) return $t("xfer_hm_off_settings");
    if (hmState === "offered") return $t("xfer_hm_offered");
    return $t("xfer_hm_no_peer");
  }
  let wahl = $derived<SendProtocol | "hamterm">(hamterm ? "hamterm" : verfahren);
  let komp = $derived<TxCompression>(hamterm ? "none" : kompression);
  let optionen = $derived(OPTIONEN.filter((o) => (hamterm ? o.v === "none" : COMPRESSIONS[verfahren].includes(o.v))));
  let verbunden = $derived(session.state === "Connected" || session.state === "TimerRecovery");
  // Im hamterm-Modus laufen Senden und Empfangen parallel: belegt nur durch eine laufende Sendung.
  let belegt = $derived(
    [$transfers[session.id], $transfersAlt[session.id]].some((x) => !!x && isActive(x.state) && (!hamterm || x.direction === "tx")),
  );
  let zuGross = $derived(!!datei && datei.size > MAX_FILE_BYTES);

  // Bild (jpg/png): vor dem Senden verkleinert und neu kodiert; „asis“ sendet das Original.
  type BildGroesse = "320" | "640" | "1024" | "orig" | "asis";
  const GROESSEN: BildGroesse[] = ["320", "640", "1024", "orig", "asis"];
  const QUALITAETEN = [40, 60, 80];
  let bildGroesse = $state<BildGroesse>("640");
  let bildQual = $state(60);
  let bild = $state<{ path: string; bytes: number } | null>(null);
  let bereitet = $state(false);
  let istBild = $derived(!!datei && isImageName(datei.name));
  let unveraendert = $derived(bildGroesse === "asis");
  let bildOffen = $derived(istBild && !unveraendert && !bild);
  let sendPfad = $derived(istBild && !unveraendert ? (bild?.path ?? "") : pfad);
  let bereit = $derived(!!datei && !zuGross && verbunden && !belegt && !laeuft && !bildOffen);

  // Aufbereiten nach jeder Änderung, entprellt (300 ms); veraltete Ergebnisse werden verworfen.
  $effect(() => {
    const p = pfad;
    const g = bildGroesse;
    const q = bildQual;
    bild = null;
    if (!istBild || g === "asis") {
      bereitet = false;
      return;
    }
    bereitet = true;
    let alt = false;
    const timer = setTimeout(async () => {
      try {
        const r = await prepareImage(p, g === "orig" ? null : Number(g), q);
        if (!alt) bild = r;
      } catch (e) {
        if (!alt) fehler = fill($t("xfer_error"), { error: msg(e) });
      } finally {
        if (!alt) bereitet = false;
      }
    }, 300);
    return () => {
      alt = true;
      clearTimeout(timer);
    };
  });

  // Größe und Dauer des zu sendenden Bildes: Laufzeit-Modell der Verbindung, sonst Funk-Datenrate des Ports.
  let schaetzung = $derived.by(() => {
    const bytes = unveraendert ? datei?.size : bild?.bytes;
    if (bytes == null) return null;
    const live = $sessions.find((x) => x.id === session.id) ?? session;
    const port = $settings?.ports.find((p) => p.id === live.port);
    const baud = port?.link.radio_baud;
    const r = linkRate(live.stats, baud, live.via?.length ?? 0, wahl === "hamterm");
    const d = durationParts(bytes, r.rate);
    return {
      kb: Math.max(1, Math.round(bytes / 1024)),
      // Externes Modem: Die Funk-Datenrate des Ports sagt nichts aus; ohne Messwerte keine Dauer.
      dur:
        !r.measured && port?.kind?.type === "external_modem"
          ? ""
          : fill($t(d.unit === "s" ? "xfer_img_dur_s" : "xfer_img_dur_min"), { n: String(d.n) }),
      measured: r.measured,
      baud: r.baud,
    };
  });

  const msg = errText;

  async function waehlen(): Promise<void> {
    fehler = "";
    try {
      const p = await open({ multiple: false, directory: false });
      if (typeof p !== "string") return;
      await uebernehmen(p);
    } catch (e) {
      fehler = msg(e);
    }
  }

  /** Datei vorwählen (Auswahldialog oder Ablegen per Ziehen). */
  async function uebernehmen(p: string): Promise<void> {
    fehler = "";
    try {
      const info = await fileInfo(p);
      pfad = p;
      datei = info;
      vorschlag = info.suggest_zip ? "zip" : "none";
      kompression = compressionFor(verfahren, vorschlag, vorschlag);
    } catch (e) {
      fehler = msg(e);
    }
  }

  /** Bild aus der Zwischenablage ablegen und wie eine gewählte Datei vorwählen. */
  async function einfuegen(b: Blob): Promise<void> {
    fehler = "";
    try {
      const p = await savePastedImage(new Uint8Array(await b.arrayBuffer()));
      await uebernehmen(p);
    } catch (e) {
      fehler = msg(e);
    }
  }

  onMount(() => {
    if (pastedImage) void einfuegen(pastedImage);
    else if (initialPath) void uebernehmen(initialPath);
  });

  /** Wechsel des Verfahrens: nicht mögliche Kompression fällt auf den Vorschlag zurück. */
  function verfahrenWaehlen(p: SendProtocol): void {
    verfahren = p;
    kompression = compressionFor(p, kompression, vorschlag ?? "zip");
  }

  async function absenden(e: Event): Promise<void> {
    e.preventDefault();
    if (!bereit) return;
    laeuft = true;
    fehler = "";
    try {
      await sendFile(session.id, sendPfad, komp, wahl);
      onclose();
    } catch (err) {
      fehler = fill($t("xfer_error"), { error: msg(err) });
    } finally {
      laeuft = false;
    }
  }

  function fokus(el: HTMLElement): void {
    el.focus({ preventScroll: true });
  }

  function taste(e: KeyboardEvent): void {
    if (e.key === "Escape") {
      e.stopPropagation();
      onclose();
    } else if (e.key === "Tab") {
      // Fokusfalle: Tab bleibt im Dialog.
      const el = [...(e.currentTarget as HTMLElement).querySelectorAll<HTMLElement>("button, input, select, textarea")].filter(
        (x) => !(x as HTMLButtonElement).disabled,
      );
      if (el.length === 0) return;
      const erstes = el[0];
      const letztes = el[el.length - 1];
      const a = document.activeElement as HTMLElement | null;
      if (e.shiftKey && (a === erstes || !a || !el.includes(a))) {
        e.preventDefault();
        letztes.focus();
      } else if (!e.shiftKey && (a === letztes || !a || !el.includes(a))) {
        e.preventDefault();
        erstes.focus();
      }
    }
  }
</script>

<!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
<div class="modal" role="dialog" aria-modal="true" aria-labelledby="xf-titel" tabindex="-1" onkeydown={taste} onmousedown={(e) => e.target === e.currentTarget && onclose()}>
  <form class="dialog xfer-dialog" aria-labelledby="xf-titel" onsubmit={absenden}>
    <header>
      <span style="color:var(--accent)"><Icon name="clip" /></span>
      <h2 id="xf-titel">{$t("xfer_title")}</h2>
      <HelpButton page={dialogPages.file} />
      <button type="button" class="icon-btn" aria-label={$t("close")} onclick={onclose}><Icon name="x" /></button>
    </header>
    <div class="dlg-body" data-testid="xf-body">

    <div class="field">
      <span>{$t("xfer_file")}</span>
      <div class="xf-file">
        <button type="button" class="btn sm" data-testid="xf-choose" onclick={() => void waehlen()} use:fokus>{$t("xfer_choose")}</button>
        {#if datei}
          <span class="xf-name mono" title={pfad}>{datei.name}</span><span class="xf-size">{formatBytes(datei.size)}</span>
        {:else}
          <span class="xf-none">{$t("xfer_no_file")}</span>
        {/if}
      </div>
    </div>

    <div class="field" role="radiogroup" aria-label={$t("xfer_method")}>
      <span>{$t("xfer_method")}</span>
      <div class="xf-opts">
        {#each ALLE as p (p)}
          {@const grund = sperre(p)}
          <label class="xf-opt" class:sel={wahl === p} class:off={!!grund}>
            <input type="radio" name="xf-proto" value={p} checked={wahl === p} disabled={!!grund} onchange={() => p !== "hamterm" && verfahrenWaehlen(p)} />
            <span class="lbl">
              <b>{$t(`xfer_proto_${p}`)}</b>
              <small>{$t(`xfer_proto_${p}_sub`)}</small>
              {#if grund}<small class="xf-lock" data-testid="xf-lock-{p}"><Icon name="info" small />{grund}</small>{/if}
            </span>
          </label>
        {/each}
      </div>
    </div>

    {#if istBild}
      <div class="field" data-testid="xf-image">
        <span>{$t("xfer_image")}</span>
        <div class="xf-opts xf-row" role="radiogroup" aria-label={$t("xfer_img_size")}>
          {#each GROESSEN as g (g)}
            <label class="xf-opt" class:sel={bildGroesse === g}>
              <input type="radio" name="xf-img-size" value={g} checked={bildGroesse === g} onchange={() => (bildGroesse = g)} />
              <span class="lbl"><b>{g === "orig" ? $t("xfer_img_orig") : g === "asis" ? $t("xfer_img_asis") : `${g} px`}</b></span>
            </label>
          {/each}
        </div>
        <div class="xf-opts xf-row" role="radiogroup" aria-label={$t("xfer_img_quality")}>
          {#each QUALITAETEN as q (q)}
            <label class="xf-opt" class:sel={bildQual === q} class:off={unveraendert}>
              <input type="radio" name="xf-img-q" value={q} checked={bildQual === q} disabled={unveraendert} onchange={() => (bildQual = q)} />
              <span class="lbl"><b>{$t(`xfer_img_q_${q}`)}</b></span>
            </label>
          {/each}
        </div>
        <small class="xf-img-est" data-testid="xf-img-est" aria-live="polite">
          {#if bereitet || !schaetzung}
            {$t("xfer_img_preparing")}
          {:else if !schaetzung.dur}
            {fill($t("xfer_img_est_size"), { kb: String(schaetzung.kb) })}
          {:else}
            {fill($t("xfer_img_est"), { kb: String(schaetzung.kb), dur: schaetzung.dur })}
            {#if !schaetzung.measured}{fill($t("xfer_img_est_guess"), { baud: String(schaetzung.baud) })}{/if}
          {/if}
        </small>
      </div>
    {/if}

    <div class="field" role="radiogroup" aria-label={$t("xfer_compression")}>
      <span>{$t("xfer_compression")}</span>
      <div class="xf-opts">
        {#each optionen as o (o.v)}
          <label class="xf-opt" class:sel={komp === o.v}>
            <input type="radio" name="xf-comp" value={o.v} checked={komp === o.v} disabled={hamterm} onchange={() => (kompression = o.v)} />
            <span class="lbl">
              <b>{$t(o.title)}{#if datei && vorschlag === o.v}<em class="xf-sugg">{$t("xfer_suggested")}</em>{/if}</b>
              <small>{$t(o.sub)}</small>
            </span>
          </label>
        {/each}
      </div>
    </div>

    <div class="ssid-hint" data-testid="xf-hint"><Icon name="info" small /><span>{$t(`xfer_hint_${wahl}`)}</span></div>
    {#if !verbunden}
      <div class="banner-err" data-testid="xf-state">{$t("xfer_not_connected")}</div>
    {:else if belegt}
      <div class="banner-err" data-testid="xf-state">{$t("xfer_busy")}</div>
    {/if}
    {#if zuGross}<div class="banner-err" data-testid="xf-too-big">{fill($t("xfer_too_big"), { max: formatBytes(MAX_FILE_BYTES) })}</div>{/if}
    {#if fehler}<div class="banner-err" role="alert">{fehler}</div>{/if}
    </div>

    <div class="dlg-actions">
      <button type="button" class="btn ghost" onclick={onclose}>{$t("cancel")}</button>
      <button type="submit" class="btn primary" data-testid="xf-send" disabled={!bereit}>
        <Icon name="send" small /><span>{$t("xfer_send")}</span>
      </button>
    </div>
  </form>
</div>
