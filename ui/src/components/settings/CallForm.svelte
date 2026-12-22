<script lang="ts">
  // Formular eines eigenen Rufzeichens (Muster Ports-Seite): Rufzeichen, Angaben
  // mit Platzhalter-Kennzeichen, SSID-Unterkonfigurationen, Stationsschlüssel, Löschen.
  // Gespeichert wird alles mit einem einzigen `changeSettings`.
  import { get } from "svelte/store";
  import { onMount, untrack } from "svelte";
  import ProfileBlock from "./ProfileBlock.svelte";
  import SwitchRow from "./SwitchRow.svelte";
  import StationKeyBox from "./StationKeyBox.svelte";
  import CallExportDialog from "./CallExportDialog.svelte";
  import Icon from "../Icon.svelte";
  import { t, fill } from "../../lib/i18n";
  import { changeSettings, settings, settingsPanel } from "../../lib/stores";
  import { validLocator } from "../../lib/locator";
  import { isValidWebsite } from "../../lib/weburl";
  import { MAIL_DEFAULTS } from "../../lib/mail";
  import { baseCall, callEntry, canDeleteCall, defaultProfile, nextProfileId } from "../../lib/ownCalls";
  import { mailCountCall, type CallSettings, type SsidProfile } from "../../lib/api";

  let {
    call: start,
    onclose,
    cancelable = true,
    dirty = $bindable(false),
  }: {
    /** Gespeichertes Rufzeichen zum Bearbeiten; `null` = neues Rufzeichen. */
    call: string | null;
    onclose?: () => void;
    /** „Abbrechen“ zeigen (ohne gespeichertes Rufzeichen nicht). */
    cancelable?: boolean;
    /** Ungespeicherte Änderungen im Formular (auch: neues Rufzeichen). */
    dirty?: boolean;
  } = $props();

  // Das Formular arbeitet auf einem Entwurf; ein anderes Rufzeichen öffnet ein neues Formular.
  const s0 = get(settings);
  const c0 = untrack(() => start);
  const e0 = c0 ? callEntry(s0, c0) : undefined;

  /** Gespeichertes Grundrufzeichen dieses Formulars; leer = noch nicht gespeichert. */
  let orig = $state(e0?.call.trim() ?? "");
  let call = $state(e0?.call ?? "");
  let name = $state(e0?.name ?? "");
  let locator = $state(e0?.locator ?? "");
  let qth = $state(e0?.qth ?? "");
  let email = $state(e0?.email ?? "");
  let website = $state(e0?.website ?? "");
  let note = $state(e0?.note ?? "");
  let noLog = $state(e0?.no_log === true);
  // Neues Rufzeichen: eine Unterkonfiguration mit SSID 0 und ohne Ports – ein weiteres
  // Rufzeichen (z. B. CB) sendet so nie unbemerkt auf allen Ports. Nur das erste Rufzeichen
  // (erster Start) bekommt alle Ports, damit es sofort nutzbar ist.
  const erstesRufzeichen = (s0?.calls ?? []).length === 0;
  const p0: SsidProfile[] = e0
    ? structuredClone(e0.profiles)
    : [{ id: nextProfileId(s0), label: "", ssids: [0], ports: erstesRufzeichen ? (s0?.ports ?? []).map((p) => p.id) : [] }];
  let profiles = $state<SsidProfile[]>(p0);
  /** Standard-Unterkonfiguration (Entwurf; gilt über alle Rufzeichen). */
  let defaultId = $state(defaultProfile(s0)?.profile.id ?? p0[0].id);
  /** Standard in diesem Formular gewählt; nur dann wird `default_profile` geschrieben. */
  let defaultGewaehlt = $state(false);
  let fehler = $state("");
  let gespeichert = $state(false);
  let formular = $state<HTMLElement | undefined>();

  /** Entwurf des Eintrags (Anzeige und belegte SSIDs). */
  let entwurf = $derived<CallSettings>({
    call: call.trim().toUpperCase() || orig || "–",
    name,
    locator,
    qth,
    email,
    website,
    note,
    profiles,
  });

  let loeschbar = $derived(!!orig && !!$settings && canDeleteCall($settings, orig));
  /** Warum „Rufzeichen löschen“ gesperrt ist: Standard zuerst. */
  let sperrGrund = $derived($t("st_delete_call_default"));

  onMount(() => {
    formular?.scrollIntoView?.({ block: "nearest" });
  });

  function aendert(): void {
    gespeichert = false;
    dirty = true;
  }

  function profilAendern(i: number, p: SsidProfile): void {
    profiles[i] = p;
    aendert();
  }

  function profilHinzufuegen(): void {
    const s = get(settings);
    const andere = (s?.calls ?? []).filter((e) => !orig || baseCall(e.call) !== baseCall(orig));
    const id = s ? nextProfileId({ ...s, calls: [...andere, $state.snapshot(entwurf)] }) : 1;
    profiles.push({ id, label: "", ssids: [], ports: [] });
    aendert();
  }

  function profilLoeschen(id: number): void {
    if (id === defaultId || profiles.length <= 1) return;
    profiles = profiles.filter((p) => p.id !== id);
    aendert();
  }

  const CALL = /^[A-Z0-9]{3,6}$/;

  async function speichern(e: Event): Promise<void> {
    e.preventDefault();
    gespeichert = false;
    const s = get(settings);
    // Ein gespeichertes Rufzeichen ist fest (kein Umbenennen).
    const c = orig ? baseCall(orig) : call.trim().toUpperCase();
    const l = locator.trim().toUpperCase();
    if (!CALL.test(c) || !/[0-9]/.test(c)) {
      fehler = $t("st_err_call");
      return;
    }
    const alt = orig ? baseCall(orig) : "";
    if ((s?.calls ?? []).some((x) => baseCall(x.call) === c && baseCall(x.call) !== alt)) {
      fehler = fill($t("st_err_call_dup"), { call: c });
      return;
    }
    if (l && !validLocator(l)) {
      fehler = $t("st_err_loc");
      return;
    }
    const em = email.trim();
    const web = website.trim();
    if (em && !em.includes("@")) {
      fehler = $t("st_err_mail");
      return;
    }
    if (web && !isValidWebsite(web)) {
      fehler = $t("st_err_web");
      return;
    }
    if (profiles.some((p) => p.ssids.length === 0)) {
      fehler = $t("st_err_pool_empty");
      return;
    }
    fehler = "";
    const neu: Omit<CallSettings, "mail"> = {
      call: c,
      name: name.trim(),
      locator: l,
      qth: qth.trim(),
      email: em,
      website: web,
      note: note.trim(),
      no_log: noLog,
      profiles: $state.snapshot(profiles).map((p) => ({
        ...p,
        label: p.label.trim(),
        ssids: [...new Set(p.ssids)].sort((a, b) => a - b),
      })),
    };
    const standard = defaultGewaehlt ? defaultId : null;
    const ok = await changeSettings(
      (s) => {
        const calls = [...(s.calls ?? [])];
        const i = alt ? calls.findIndex((x) => baseCall(x.call) === alt) : -1;
        // Was das Formular nicht kennt (Mail, Winlink), bleibt bei einem bestehenden Rufzeichen; ein neues beginnt mit den Voreinstellungen.
        const erstes = (s.calls ?? []).length === 0;
        // Das erste Rufzeichen übernimmt ein aufgehobenes altes Mail (und leert es unten, damit es nicht doppelt gilt).
        if (i >= 0) calls[i] = { ...calls[i], ...neu };
        else calls.push({ ...neu, mail: erstes && s.pending_mail ? { ...s.pending_mail } : { ...MAIL_DEFAULTS } });
        // Standard nur schreiben, wenn hier gewählt (oder beim ersten Rufzeichen); sonst
        // bleibt ein inzwischen anderswo geänderter Standard erhalten.
        const default_profile = standard ?? (erstes ? neu.profiles[0].id : s.station.default_profile);
        return {
          ...s,
          calls,
          station: { ...s.station, default_profile },
          pending_mail: erstes ? null : s.pending_mail,
        };
      },
      { onError: (m) => (fehler = m) },
    );
    if (ok) {
      orig = c;
      call = c;
      name = neu.name;
      locator = l;
      qth = neu.qth;
      email = em;
      website = web;
      note = neu.note;
      profiles = structuredClone(neu.profiles);
      defaultGewaehlt = false;
      defaultId = defaultProfile(get(settings))?.profile.id ?? defaultId;
      gespeichert = true;
      dirty = false;
    }
  }

  async function rufzeichenLoeschen(): Promise<void> {
    if (!loeschbar) return;
    const alt = baseCall(orig);
    // Zahl der Mails nennen, die mit dem Rufzeichen gelöscht werden; ohne Antwort der Standardtext.
    const n = await mailCountCall(orig).catch(() => 0);
    const frage = n > 0 ? fill($t("st_delete_call_confirm_mail"), { call: orig, n: String(n) }) : fill($t("st_delete_call_confirm"), { call: orig });
    if (!window.confirm(frage)) return;
    const ok = await changeSettings((s) => ({ ...s, calls: (s.calls ?? []).filter((x) => baseCall(x.call) !== alt) }), {
      onError: (m) => (fehler = m),
    });
    if (ok) onclose?.();
  }

  const KENNZEICHEN = {
    call: "%mycall%",
    name: "%myname%",
    loc: "%mylocator%",
    qth: "%myqth%",
    email: "%myemail%",
    web: "%mywebsite%",
    note: "%mynote%",
  } as const;

  function kopieren(text: string): void {
    try {
      void navigator.clipboard?.writeText(text).catch(() => {});
    } catch {
      // Zwischenablage nicht verfügbar
    }
  }
</script>

<div class="card call-form" bind:this={formular}>
  <form onsubmit={speichern} novalidate>
    <h3><Icon name={orig ? "user" : "plus"} small />{orig ? orig : $t("st_add_call")}</h3>
    <p class="ph-hint">
      {$t("st_ph_hint")}
      <button type="button" class="linkbtn" data-goto-texts onclick={() => settingsPanel.set("texts")}
        >{$t("set_texts")}</button
      >
    </p>
    <div class="form-grid">
      <label class="field" for="s-call"
        ><span class="lbl-row">{$t("st_call")} <button type="button" class="ph-chip mono" tabindex="-1" title={$t("st_ph_tip")} onclick={() => kopieren(KENNZEICHEN.call)}>{KENNZEICHEN.call}</button></span><input aria-label={$t("st_call")}
          type="text"
          id="s-call"
          class="mono"
          style="text-transform:uppercase"
          autocomplete="off"
          spellcheck="false"
          readonly={!!orig}
          bind:value={call}
          oninput={aendert}
        />{#if orig}<small data-call-fixed>{$t("st_call_fixed")}</small>{/if}</label
      >
      <label class="field" for="s-name"
        ><span class="lbl-row">{$t("st_name")} <button type="button" class="ph-chip mono" tabindex="-1" title={$t("st_ph_tip")} onclick={() => kopieren(KENNZEICHEN.name)}>{KENNZEICHEN.name}</button></span><input aria-label={$t("st_name")}
          type="text"
          id="s-name"
          placeholder={$t("st_name_ph")}
          bind:value={name}
          oninput={aendert}
        /></label
      >
      <label class="field" for="s-loc"
        ><span class="lbl-row">{$t("st_loc")} <button type="button" class="ph-chip mono" tabindex="-1" title={$t("st_ph_tip")} onclick={() => kopieren(KENNZEICHEN.loc)}>{KENNZEICHEN.loc}</button></span><input aria-label={$t("st_loc")}
          type="text"
          id="s-loc"
          class="mono"
          style="text-transform:uppercase"
          autocomplete="off"
          spellcheck="false"
          bind:value={locator}
          oninput={aendert}
        /><small>{$t("st_loc_hint")}</small></label
      >
      <label class="field" for="s-qth"
        ><span class="lbl-row">{$t("st_qth")} <button type="button" class="ph-chip mono" tabindex="-1" title={$t("st_ph_tip")} onclick={() => kopieren(KENNZEICHEN.qth)}>{KENNZEICHEN.qth}</button></span><input aria-label={$t("st_qth")} type="text" id="s-qth" placeholder={$t("st_qth_ph")} bind:value={qth} oninput={aendert} /></label
      >
      <label class="field" for="s-email"
        ><span class="lbl-row">{$t("st_email")} <button type="button" class="ph-chip mono" tabindex="-1" title={$t("st_ph_tip")} onclick={() => kopieren(KENNZEICHEN.email)}>{KENNZEICHEN.email}</button></span><input aria-label={$t("st_email")} type="text" id="s-email" autocomplete="off" spellcheck="false" bind:value={email} oninput={aendert} /></label
      >
      <label class="field" for="s-web"
        ><span class="lbl-row">{$t("st_web")} <button type="button" class="ph-chip mono" tabindex="-1" title={$t("st_ph_tip")} onclick={() => kopieren(KENNZEICHEN.web)}>{KENNZEICHEN.web}</button></span><input aria-label={$t("st_web")} type="text" id="s-web" class="mono" placeholder={$t("st_web_ph")} autocomplete="off" spellcheck="false" bind:value={website} oninput={aendert} /></label
      >
      <label class="field" style="grid-column:1/-1" for="s-note"
        ><span class="lbl-row">{$t("st_note")} <button type="button" class="ph-chip mono" tabindex="-1" title={$t("st_ph_tip")} onclick={() => kopieren(KENNZEICHEN.note)}>{KENNZEICHEN.note}</button></span><textarea aria-label={$t("st_note")} id="s-note" rows="3" bind:value={note} oninput={aendert}></textarea></label
      >
    </div>

    <SwitchRow
      id="s-nolog"
      title={$t("st_nolog")}
      sub={$t("st_nolog_sub")}
      checked={noLog}
      onchange={(v) => {
        noLog = v;
        aendert();
      }}
    />

    <h4 class="sub-h">{$t("st_profiles")}</h4>
    {#each profiles as p, i (p.id)}
      <ProfileBlock
        entry={entwurf}
        profile={p}
        ports={$settings?.ports ?? []}
        isDefault={p.id === defaultId}
        canDelete={p.id !== defaultId && profiles.length > 1}
        onchange={(neu) => profilAendern(i, neu)}
        onmakedefault={() => {
          defaultId = p.id;
          defaultGewaehlt = true;
          aendert();
        }}
        ondelete={() => profilLoeschen(p.id)}
      />
    {/each}
    <div>
      <button type="button" class="btn sm" data-add-profile onclick={profilHinzufuegen}
        ><Icon name="plus" small />{$t("st_add_profile")}</button
      >
    </div>

    {#if fehler}<p class="form-error" role="alert">{fehler}</p>{/if}
    <div class="actions">
      <button type="submit" class="btn primary sm" id="s-save"><Icon name="check" small />{$t("st_save")}</button>
      {#if cancelable}<button type="button" class="btn sm" data-cancel onclick={() => onclose?.()}>{$t("cancel")}</button>{/if}
      {#if gespeichert}<span class="chip acc" role="status">{$t("st_saved")}</span>{/if}
      {#if orig}<button
          type="button"
          class="btn sm danger push-right"
          data-delete-call
          disabled={!loeschbar}
          title={loeschbar ? undefined : sperrGrund}
          onclick={rufzeichenLoeschen}>{$t("st_delete_call")}</button
        >{/if}
    </div>
  </form>

  <StationKeyBox call={orig} />
  <CallExportDialog call={orig} unsaved={!orig || dirty} />
</div>
