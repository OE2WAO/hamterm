<script lang="ts">
  import { errText } from "../lib/engineText";
  import { onMount } from "svelte";
  import { getCurrentWebview } from "@tauri-apps/api/webview";
  import EmojiPicker from "./EmojiPicker.svelte";
  import Icon from "./Icon.svelte";
  import ReadBar from "./ReadBar.svelte";
  import TransferBar from "./TransferBar.svelte";
  import TransferDialog from "./TransferDialog.svelte";
  import { t, fill } from "../lib/i18n";
  import { confirmPlaintext, mailRadioAbort, pasteClipboardImage, send, winlinkAbort } from "../lib/api";
  import { activeMailCall, mailStates, winlinkStates } from "../lib/mail";
  import { encName } from "../lib/encryption";
  import { COMPOSER_ID, focusComposer } from "../lib/focus";
  import { HistoryCursor, remember } from "../lib/history";
  import { hasPastedText, pastedImage } from "../lib/transfer";
  import {
    target,
    pathBusy,
    addCommand,
    addSendError,
    restoreDraft,
    dialog,
    drafts,
    lastError,
    recall,
    setCommandSend,
    settings,
    type Session,
  } from "../lib/stores";

  let {
    session,
    onsubmit,
  }: {
    session: Session;
    /** Zeile wird abgeschickt (Terminal springt ans Ende). */
    onsubmit?: () => void;
  } = $props();

  let feld: HTMLTextAreaElement | undefined = $state();
  let verbunden = $derived(session.state === "Connected" || session.state === "TimerRecovery");
  // Verschlüsselung endete ohne eigenes Zutun: nichts geht im Klartext hinaus,
  // bis der Nutzer „Klartext senden“ bestätigt (die Engine weist es ebenso ab).
  let gesperrt = $derived(session.hamterm?.plaintext_locked === true);
  // Mail-Abgleich über Funk (PR-Box) oder Winlink über Packet läuft in dieser Sitzung: Eingabe gesperrt, nur Abbrechen.
  let mailStand = $derived(Object.values($mailStates).find((x) => x.radio_session != null && x.radio_session === session.id));
  let wlStand = $derived(Object.values($winlinkStates).find((x) => x.packet_session != null && x.packet_session === session.id));
  let mailLauf = $derived(mailStand !== undefined || wlStand !== undefined);
  function mailAbbrechen(): void {
    const lauf = wlStand ? winlinkAbort(wlStand.call) : mailRadioAbort(mailStand?.call || activeMailCall());
    lauf.catch((e) => lastError.set(errText(e)));
  }
  // Verbindung über einen Pfad wird noch aufgebaut: Eingabe gesperrt (Trennen bricht ab).
  let pfadLauf = $derived(pathBusy(session));
  let aktiv = $derived(verbunden && !gesperrt && !mailLauf && !pfadLauf);
  // Eigener Sendezustand: verschlüsselt (nur im laufenden Modus nach dem Handshake).
  let enc = $derived(session.hamterm?.state === "active" ? (session.hamterm.security?.encryption ?? null) : null);

  async function klartextBestaetigen(): Promise<void> {
    try {
      await confirmPlaintext(session.id);
    } catch (e) {
      lastError.set(errText(e));
    }
    focusComposer();
  }
  let text = $derived($drafts[session.id] ?? "");
  let dateiDialog = $state(false);
  // Emoji-Auswahl; UTF-8 im hamterm-Modus und auf UTF-8-Ports, sonst Textform.
  let emojiKnopf: HTMLButtonElement | undefined = $state();
  let emojiOffen = $state(false);
  let utf8 = $derived(
    session.hamterm?.state === "active" ||
      $settings?.ports.find((p) => p.id === session.port)?.tx_charset === "Utf8",
  );

  /** Fügt ein Emoji an der Schreibmarke ein. */
  function emojiEinfuegen(e: string): void {
    emojiOffen = false;
    if (!feld || !aktiv) return;
    const von = feld.selectionStart ?? feld.value.length;
    const bis = feld.selectionEnd ?? von;
    const wert = feld.value.slice(0, von) + e + feld.value.slice(bis);
    feld.value = wert;
    drafts.update((d) => ({ ...d, [session.id]: wert }));
    anpassen();
    feld.focus({ preventScroll: true });
    feld.setSelectionRange(von + e.length, von + e.length);
  }
  // Per Ziehen abgelegte Datei: der Dialog öffnet damit vorgewählt.
  let abgelegt = $state<string | undefined>(undefined);
  // Mit Strg+V eingefügtes Bild: der Dialog legt es ab und wählt es vor.
  let eingefuegt = $state<Blob | undefined>(undefined);

  /** Bild aus der Zwischenablage öffnet „Datei übertragen“; Text fügt das Feld wie gewohnt ein. */
  function einfuegen(e: ClipboardEvent): void {
    if (hasPastedText(e.clipboardData)) return;
    e.preventDefault();
    if (dateiDialog || !aktiv) return;
    const bild = pastedImage(e.clipboardData);
    if (bild) {
      eingefuegt = bild;
      dateiDialog = true;
      return;
    }
    // Linux (WebKitGTK) reicht ein Bild nicht als Datei durch: direkt aus der Zwischenablage lesen.
    pasteClipboardImage()
      .then((p) => {
        if (!p || dateiDialog || !aktiv) return;
        abgelegt = p;
        dateiDialog = true;
      })
      .catch((err) => lastError.set(errText(err)));
  }

  // Ablegen einer Datei auf das Fenster (Tauri liefert Pfade): nur bei verbundener Sitzung,
  // solange der Terminal-Bereich (und damit dieser Eingabebereich) sichtbar ist.
  onMount(() => {
    let weg = false;
    let stop: (() => void) | undefined;
    try {
      getCurrentWebview()
        .onDragDropEvent((e) => {
          if (e.payload.type !== "drop" || dateiDialog || !aktiv) return;
          const p = e.payload.paths[0];
          if (!p) return;
          abgelegt = p;
          dateiDialog = true;
        })
        .then((f) => (weg ? f() : (stop = f)))
        .catch(() => {});
    } catch {
      // Ohne Tauri-Fenster (Vorschau, Tests) gibt es kein Ablegen.
    }
    return () => {
      weg = true;
      stop?.();
    };
  });
  const verlauf = new HistoryCursor();
  // Historie je Tab; beim Tabwechsel beginnt das Blättern wieder beim neuesten Eintrag.
  $effect(() => {
    verlauf.setTab(session.id);
  });

  const CTRL_Z = String.fromCharCode(0x1a);
  const CTRL_X = String.fromCharCode(0x18);
  // eslint-disable-next-line no-control-regex
  const STEUER = /[\x18\x1a]/g;

  const FELD_MAX = 120;
  function anpassen(): void {
    if (!feld) return;
    feld.style.height = "34px";
    feld.style.height = `${Math.min(feld.scrollHeight, FELD_MAX)}px`;
    // Rollbalken erst, wenn der Text die Höchsthöhe übersteigt: bei skalierter
    // Schrift (Darstellung) kann Rundung sonst 1 px Überlauf und Pfeile zeigen.
    feld.style.overflowY = feld.scrollHeight > FELD_MAX + 1 ? "auto" : "hidden";
  }

  function geaendert(): void {
    if (!feld) return;
    verlauf.reset();
    drafts.update((d) => ({ ...d, [session.id]: feld!.value }));
    anpassen();
  }

  /**
   * Schickt die Eingabe ab. `steuer` hängt ein Steuerzeichen an (Strg+Z:
   * Endmarke 0x1A, Strg+X: Abbruch 0x18); die Historie merkt den Text ohne.
   */
  async function abschicken(steuer = ""): Promise<void> {
    if (!feld || !aktiv) return;
    // Leere Eingabe sendet nur das Zeilenende (BBS: „weiter mit Return“),
    // Leerzeichen werden wie getippt gesendet. Ohne Verbindung (oben) nichts.
    const eingabe = feld.value.replace(/[\r\n]+$/, "");
    const gesendet = eingabe + steuer;
    const id = session.id;
    remember(id, eingabe);
    verlauf.reset();
    drafts.update((d) => ({ ...d, [id]: "" }));
    feld.value = "";
    anpassen();
    feld.focus({ preventScroll: true });
    onsubmit?.();
    const uid = addCommand(id, gesendet);
    try {
      // `Delivered` kann vor diesem Ergebnis eintreffen; die Zuordnung läuft über die Kennung.
      // Die Eingabe ist zeilenorientiert: jede Eingabe endet mit Zeilenende (Engine macht daraus CR).
      setCommandSend(id, uid, await send(id, gesendet + String.fromCharCode(10)));
    } catch (e) {
      addSendError(id, uid, errText(e));
      restoreDraft(id, eingabe);
    }
  }

  function setzen(wert: string): void {
    if (!feld) return;
    feld.value = wert;
    drafts.update((d) => ({ ...d, [session.id]: wert }));
    anpassen();
    feld.setSelectionRange(wert.length, wert.length);
  }

  // Wiederholen-Symbol einer gesendeten Zeile: Text ins Feld, nicht senden.
  $effect(() => {
    const r = $recall;
    if (!r || r.id !== session.id || !feld) return;
    recall.set(null);
    verlauf.reset();
    // Endmarke/Abbruch (^Z, ^X) nicht mit übernehmen: unsichtbar im Feld.
    setzen(r.text.replace(STEUER, ""));
    feld.focus({ preventScroll: true });
  });

  function taste(e: KeyboardEvent): void {
    if (e.key === "Enter" && !e.shiftKey && !e.isComposing) {
      e.preventDefault();
      void abschicken();
      return;
    }
    // Strg+Z sendet die Eingabe mit Endmarke (^Z), Strg+X mit Abbruch (^X).
    // Strg+X mit markiertem Text bleibt Ausschneiden.
    const k = e.key.toLowerCase();
    if (e.ctrlKey && !e.altKey && !e.metaKey && !e.shiftKey && !e.isComposing && (k === "z" || k === "x")) {
      if (k === "x" && feld && feld.selectionStart !== feld.selectionEnd) return;
      e.preventDefault();
      if (!e.repeat) void abschicken(k === "z" ? CTRL_Z : CTRL_X);
      return;
    }
    // Pfeil oben/unten blättert in der Historie, solange die Schreibmarke in der ersten
    // bzw. letzten Zeile steht; in mehrzeiligem Text bewegt sie sich sonst normal.
    if (!feld || feld.readOnly || e.isComposing || e.shiftKey || e.altKey || e.ctrlKey || e.metaKey) return;
    const v = feld.value;
    if (e.key === "ArrowUp" && !v.slice(0, feld.selectionStart).includes("\n")) {
      const r = verlauf.up(v);
      if (r !== null) {
        e.preventDefault();
        setzen(r);
      }
    } else if (e.key === "ArrowDown" && !v.slice(feld.selectionEnd).includes("\n")) {
      const r = verlauf.down();
      if (r !== null) {
        e.preventDefault();
        setzen(r);
      }
    }
  }
</script>

<div class="composer">
  <TransferBar id={session.id} />
  <ReadBar {session} {onsubmit} />
  {#if gesperrt && verbunden}
    <div class="plain-lock" role="alert" data-testid="plain-lock">
      <Icon name="lock" small /><span>{$t("enc_plain_locked")}</span><span class="sp"></span>
      <button type="button" class="btn sm" data-testid="plain-confirm" onclick={() => void klartextBestaetigen()}>{$t("enc_plain_confirm")}</button>
    </div>
  {/if}
  {#if mailLauf}
    <div class="composer-lock" role="status" data-testid="mail-lock">
      <Icon name="info" small /><span>{$t("mail_radio_locked")}</span><span class="sp"></span>
      <button type="button" class="btn sm" data-action="radio-abort" onclick={mailAbbrechen}>{$t("mail_radio_abort")}</button>
    </div>
  {/if}
  {#if pfadLauf}
    <div class="composer-lock" role="status" data-testid="path-lock">
      <Icon name="info" small /><span>{fill($t("term_path_busy"), { step: String(session.path?.step ?? 1), total: String(session.path?.total ?? 1) })}</span>
    </div>
  {/if}
  <div class="inrow" class:hmode={session.hamterm?.state === "active"} class:enc={!!enc}>
    {#if enc}<span class="composer-enc" data-testid="composer-enc" title={fill($t("enc_composer"), { key: encName($t, enc) })}
        ><Icon name="lock" small />{fill($t("enc_composer"), { key: encName($t, enc) })}</span
      >{/if}
    {#if session.hamterm?.state === "active"}
      <span class="prompt hm-call" data-testid="composer-hm" title={$t("hmode_active")}>{target(session)}</span>
    {:else}
      <span class="prompt">{target(session)} ›</span>
    {/if}
    <textarea
      id={COMPOSER_ID}
      bind:this={feld}
      rows="1"
      value={text}
      readonly={!aktiv}
      placeholder={gesperrt ? $t("enc_plain_locked") : aktiv ? $t("composer_placeholder") : $t("composer_offline")}
      aria-label={$t("composer_label")}
      oninput={geaendert}
      onkeydown={taste}
      onpaste={einfuegen}
    ></textarea>
    <button
      type="button"
      class="attach"
      data-testid="emoji-open"
      bind:this={emojiKnopf}
      disabled={!aktiv}
      title={$t("emoji_open")}
      aria-label={$t("emoji_open")}
      aria-haspopup="dialog"
      aria-expanded={emojiOffen}
      onclick={() => (emojiOffen = !emojiOffen)}><span class="emoji-btn" aria-hidden="true">🙂</span></button
    >
    <button
      type="button"
      class="attach"
      data-testid="xfer-open"
      disabled={gesperrt}
      title={$t("xfer_open")}
      aria-label={$t("xfer_open")}
      onclick={() => (dateiDialog = true)}><Icon name="clip" /></button
    >
    <button type="button" class="send" title={$t("composer_send")} aria-label={$t("composer_send")} disabled={!aktiv} onclick={() => void abschicken()}>
      <Icon name="send" />
    </button>
  </div>
  <div class="hint composer-hint" data-testid="composer-hint">
    <span><kbd>{$t("key_enter")}</kbd> {$t("hint_enter")}</span>
    <span><kbd>{$t("key_shift")}</kbd>+<kbd>{$t("key_enter")}</kbd> {$t("hint_shift")}</span>
    <span><kbd>↑</kbd><kbd>↓</kbd> {$t("hint_history")}</span>
    <span><kbd>{$t("key_ctrl")}</kbd>+<kbd>Z</kbd>/<kbd>X</kbd> {$t("hint_ctrl_zx")}</span>
    <button type="button" class="hintlink" onclick={() => dialog.set({ open: true, remote: "" })}>
      <kbd>{$t("key_ctrl")}</kbd>+<kbd>N</kbd> {$t("hint_newtab")}
    </button>
    <span>{$t("hint_links")}</span>
  </div>
</div>
{#if emojiOffen && emojiKnopf}
  <EmojiPicker
    anchor={emojiKnopf}
    {utf8}
    onpick={emojiEinfuegen}
    onclose={() => {
      emojiOffen = false;
      focusComposer();
    }}
  />
{/if}
{#if dateiDialog}
  <TransferDialog
    {session}
    initialPath={abgelegt}
    pastedImage={eingefuegt}
    onclose={() => {
      dateiDialog = false;
      abgelegt = undefined;
      eingefuegt = undefined;
      focusComposer();
    }}
  />
{/if}
