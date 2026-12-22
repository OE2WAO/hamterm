<script lang="ts">
  import { errText } from "../../lib/engineText";
  import { onDestroy, untrack } from "svelte";
  import { isTransientVaultError } from "../../lib/vaultError";
  import Icon from "../Icon.svelte";
  import { t, fill } from "../../lib/i18n";
  import SwitchRow from "../settings/SwitchRow.svelte";
  import {
    ensurePathContacts,
    resetVault,
    revealStationSecret,
    saveStation,
    saveStationLogin,
    setStationSecret,
    stationLogins,
    vaultStatus,
    type LoginMethod,
    type SecretKind,
    type Station,
    type StationKind,
  } from "../../lib/api";
  import { invalidate } from "../../lib/stationCache";
  import { validLocator } from "../../lib/locator";
  import { settings, showNotice } from "../../lib/stores";
  import { ownCallList } from "../../lib/ownCalls";

  let {
    station,
    initialCall = "",
    template = null,
    initialPath = "",
    onsaved,
    oncancel,
    ondirty,
  }: {
    /** Zu bearbeitende Station; `null` legt eine neue an. */
    station: Station | null;
    initialCall?: string;
    /** Beim Anlegen: Felder aus diesem Eintrag vorbelegen (Rufzeichen kommt aus `initialCall`). */
    template?: Station | null;
    /** Beim Anlegen ohne Pfad in der Vorlage: Pfad vorbelegen (Weg der Verbindung, aus der übernommen wird). */
    initialPath?: string;
    onsaved: (s: Station) => void;
    oncancel?: () => void;
    /** Meldet, ob das Formular ungespeicherte Änderungen hat (beim Öffnen und bei jeder Änderung). */
    ondirty?: (dirty: boolean) => void;
  } = $props();

  const s0 = untrack(() => station);
  // Vorbelegung: bearbeitete Station oder Vorlage für eine neue.
  const v0 = s0 ?? untrack(() => template);
  let call = $state(s0?.call ?? untrack(() => initialCall));
  let kind = $state<StationKind>(v0?.kind ?? "User");
  let name = $state(v0?.name ?? "");
  let qth = $state(v0?.qth ?? "");
  let locator = $state(v0?.locator ?? "");
  let port = $state<number | null>(v0?.preferred_port ?? null);
  let email = $state(v0?.email ?? "");
  let website = $state(v0?.website ?? "");
  let notes = $state(v0?.notes ?? "");
  let pfad = $state(v0?.path || (s0 ? "" : untrack(() => initialPath)));
  let fehler = $state("");
  let laeuft = $state(false);
  // Rufzeichen, unter dem der Eintrag gespeichert ist (ändert sich nach dem Speichern).
  let gespeichertAls: string | null = s0?.call ?? null;

  const KINDS: StationKind[] = ["User", "Mailbox", "Digi"];
  const SECRETS: SecretKind[] = ["login", "sysop"];

  interface SecretState {
    stored: boolean;
    /** Neues Passwort wird eingegeben (neu oder „Ändern“). */
    editing: boolean;
    value: string;
    /** Eingabe im Klartext anzeigen. */
    visible: boolean;
    /** Gespeicherten Wert beim Speichern entfernen. */
    remove: boolean;
    /** Einmalig geholter Klartext des gespeicherten Werts. */
    revealed: string | null;
  }
  const leer = (): SecretState => ({ stored: false, editing: true, value: "", visible: false, remove: false, revealed: null });

  interface LoginFields {
    method: LoginMethod;
    user: string;
    auto: boolean;
  }
  /** Anmeldung an dieser Gegenstelle als ein eigenes Rufzeichen. */
  interface LoginRow extends LoginFields {
    /** Gespeicherter Stand (Vergleich für „geändert“ und Speichern). */
    base: LoginFields;
    secrets: Record<SecretKind, SecretState>;
  }
  const keineFelder = (): LoginFields => ({ method: "none", user: "", auto: true });
  const neueZeile = (): LoginRow => ({ ...keineFelder(), base: keineFelder(), secrets: { login: leer(), sysop: leer() } });

  // Eine Zeile je eigenem Rufzeichen (Standard zuerst). Anmeldedaten kommen
  // nur aus dem gespeicherten Eintrag, nie aus der Vorlage.
  let eigene = $derived(ownCallList($settings));
  let rows = $state<Record<string, LoginRow>>({});
  function zeilenAnlegen(liste: string[]): void {
    for (const own of liste) if (!rows[own]) rows[own] = neueZeile();
  }
  zeilenAnlegen(untrack(() => ownCallList($settings)));
  $effect(() => {
    const l = eigene;
    untrack(() => zeilenAnlegen(l));
  });
  let vaultFehler = $state("");

  const felderGeaendert = (r: LoginRow): boolean =>
    r.method !== r.base.method || r.user.trim() !== r.base.user || r.auto !== r.base.auto;
  const geheimGeaendert = (r: LoginRow): boolean => SECRETS.some((k) => r.secrets[k].value !== "" || r.secrets[k].remove);
  /** Zeile ohne gespeicherte oder eingegebene Anmeldung. */
  const ohneAnmeldung = (r: LoginRow): boolean =>
    r.method === "none" && r.user.trim() === "" && SECRETS.every((k) => !r.secrets[k].stored && r.secrets[k].value === "");

  // Ungespeicherte Änderungen: Felder gegenüber dem Stand beim Öffnen, Anmeldungen gegenüber dem gespeicherten Stand.
  const stand = (): string => JSON.stringify([call, kind, name, qth, locator, port, email, website, notes, pfad]);
  const anfang = untrack(stand);
  let geaendert = $derived(stand() !== anfang || Object.values(rows).some((r) => felderGeaendert(r) || geheimGeaendert(r)));
  $effect(() => {
    const d = geaendert;
    untrack(() => ondirty?.(d));
  });

  let mitLogin = $derived(kind === "Mailbox" || kind === "Digi");
  // Vorübergehender Lesefehler (Datei gesperrt o. ä.): kein Zurücksetzen anbieten.
  let vaultVoruebergehend = $derived(isTransientVaultError(vaultFehler));
  // Anfang der Meldung, wenn der Eintrag gespeichert ist und nur der Tresor scheiterte (src-tauri: SAVED_BUT_SECRETS).
  const GESPEICHERT_ABER = "Eintrag gespeichert, aber Passwörter";

  /** Gespeicherte Anmeldungen und Passwort-Stand laden; was schon geändert wurde, bleibt. */
  async function ladeStatus(): Promise<void> {
    const c = gespeichertAls;
    if (!c) return;
    const liste = untrack(() => eigene);
    try {
      const logins = await stationLogins(c);
      for (const own of liste) {
        const r = rows[own];
        if (!r) continue;
        const l = logins.find((x) => x.own_call === own);
        const b: LoginFields = l ? { method: l.login_method, user: l.login_user, auto: l.login_auto } : keineFelder();
        if (!felderGeaendert(r)) {
          r.method = b.method;
          r.user = b.user;
          r.auto = b.auto;
        }
        r.base = b;
      }
    } catch (err) {
      fehler = errText(err);
    }
    try {
      for (const own of liste) {
        const v = await vaultStatus(c, own);
        const r = rows[own];
        if (!r) continue;
        for (const k of SECRETS) {
          if (r.secrets[k].value !== "" || r.secrets[k].remove) continue;
          r.secrets[k] = { ...leer(), stored: v[k], editing: !v[k] };
        }
      }
      vaultFehler = "";
    } catch (err) {
      vaultFehler = errText(err);
    }
  }
  // Einmal laden, sobald der Anmeldeabschnitt für einen gespeicherten Eintrag erscheint
  // (gleich beim Öffnen oder nach dem Wechsel von Nutzer zu Mailbox/Digi).
  let statusGeladen = false;
  $effect(() => {
    if (mitLogin && !statusGeladen && gespeichertAls) {
      statusGeladen = true;
      untrack(() => void ladeStatus());
    }
  });

  // Klartext nicht länger als nötig im Zustand halten.
  function klartextVergessen(): void {
    for (const r of Object.values(rows)) for (const k of SECRETS) r.secrets[k].revealed = null;
  }
  onDestroy(klartextVergessen);

  async function zuruecksetzen(): Promise<void> {
    if (!window.confirm($t("lg_vault_confirm"))) return;
    try {
      await resetVault();
      await ladeStatus();
    } catch (err) {
      vaultFehler = errText(err);
    }
  }

  async function zeigen(own: string, k: SecretKind): Promise<void> {
    const sec = rows[own].secrets[k];
    if (sec.stored && !sec.editing) {
      if (sec.revealed !== null) {
        sec.revealed = null;
        return;
      }
      try {
        sec.revealed = (await revealStationSecret(gespeichertAls ?? call.trim().toUpperCase(), k, own)) ?? "";
      } catch (err) {
        fehler = errText(err);
      }
    } else {
      sec.visible = !sec.visible;
    }
  }

  function entfernen(own: string, k: SecretKind): void {
    rows[own].secrets[k] = { ...leer(), remove: true };
  }

  function aendern(own: string, k: SecretKind): void {
    const r = rows[own];
    r.secrets[k] = { ...r.secrets[k], editing: true, revealed: null, value: "" };
  }

  /** Geänderte Anmeldungen speichern (je eigenem Rufzeichen). */
  async function anmeldungenSpeichern(c: string): Promise<void> {
    for (const own of eigene) {
      const r = rows[own];
      if (!r || !felderGeaendert(r)) continue;
      const neu: LoginFields = { method: r.method, user: r.user.trim(), auto: r.auto };
      try {
        await saveStationLogin({ call: c, own_call: own, login_user: neu.user, login_method: neu.method, login_auto: neu.auto });
      } catch (err) {
        throw fill($t("sf_login_err"), { call: own, error: errText(err) });
      }
      r.base = neu;
      r.user = neu.user;
    }
  }

  /** Geänderte Passwörter in den Tresor schreiben; nach Erfolg Eingaben aus dem Zustand löschen. */
  async function geheimnisseSpeichern(c: string): Promise<void> {
    for (const own of eigene) {
      const r = rows[own];
      if (!r) continue;
      for (const k of SECRETS) {
        const sec = r.secrets[k];
        if (sec.editing && sec.value !== "") {
          await setStationSecret(c, k, sec.value, own);
          r.secrets[k] = { ...leer(), stored: true, editing: false };
        } else if (sec.remove) {
          await setStationSecret(c, k, null, own);
          r.secrets[k] = leer();
        }
      }
    }
  }

  let ports = $derived($settings?.ports ?? []);
  // Ein gespeicherter Port, den es nicht mehr gibt, bleibt sichtbar wählbar.
  let portFehlt = $derived(port !== null && !ports.some((p) => p.id === port));

  async function speichern(e: Event): Promise<void> {
    e.preventDefault();
    if (laeuft) return;
    const c = call.trim().toUpperCase();
    const l = locator.trim().toUpperCase();
    if (!c) {
      fehler = $t("sv_err_call");
      return;
    }
    if (l && !validLocator(l)) {
      fehler = $t("st_err_loc");
      return;
    }
    fehler = "";
    laeuft = true;
    try {
      // Anmeldedaten liegen je eigenem Rufzeichen getrennt (`saveStationLogin`);
      // die alten Felder des Eintrags bleiben leer.
      const saved = await saveStation(
        {
          call: c,
          kind,
          name: name.trim(),
          qth: qth.trim(),
          locator: l,
          email: email.trim(),
          website: website.trim(),
          notes: notes.trim(),
          preferred_port: port,
          path: pfad.trim(),
          login_user: "",
          login_method: "none",
          login_auto: true,
        },
        gespeichertAls,
      );
      gespeichertAls = saved.call;
      pfad = saved.path ?? "";
      invalidate();
      // Knoten des Pfads als Digi anlegen (automatische Anmeldung hinter Knoten); andere Typen nur melden.
      if (saved.path) {
        try {
          const andere = await ensurePathContacts(saved.call, saved.path);
          if (andere.length) showNotice("sf_path_note", { calls: andere.map((x) => x.call).join(", ") });
        } catch (err) {
          fehler = errText(err);
          return;
        }
      }
      if (mitLogin) {
        try {
          await anmeldungenSpeichern(saved.call);
        } catch (err) {
          fehler = errText(err);
          return;
        }
        try {
          await geheimnisseSpeichern(saved.call);
        } catch (err) {
          fehler = fill($t("lg_err_secret"), { error: errText(err) });
          return;
        }
        klartextVergessen();
      }
      onsaved(saved);
    } catch (err) {
      fehler = errText(err);
      // Eintrag liegt schon unter dem neuen Rufzeichen: nächstes Speichern von dort aus.
      if (fehler.startsWith(GESPEICHERT_ABER)) {
        gespeichertAls = c;
        invalidate();
        // Tatsächlichen Stand unter dem neuen Rufzeichen zeigen (Eingaben bleiben).
        if (mitLogin) void ladeStatus();
      }
    } finally {
      laeuft = false;
    }
  }
</script>

<form class="card" onsubmit={speichern} novalidate autocomplete="off">
    <div class="form-grid">
    <label class="field"
      ><span>{$t("sv_f_call")}</span><input
        id="sf-call"
        type="text"
        class="mono"
        style="text-transform:uppercase"
        spellcheck="false"
        bind:value={call}
      /></label
    >
    <label class="field"
      ><span>{$t("sv_f_kind")}</span><select id="sf-kind" bind:value={kind}
        >{#each KINDS as k (k)}<option value={k}>{$t(`sv_kind_${k}`)}</option>{/each}</select
      ></label
    >
    <label class="field"><span>{$t("sv_f_name")}</span><input id="sf-name" type="text" bind:value={name} /></label>
    <label class="field"><span>{$t("sv_f_qth")}</span><input id="sf-qth" type="text" bind:value={qth} /></label>
    <label class="field"
      ><span>{$t("sv_f_loc")}</span><input
        id="sf-loc"
        type="text"
        class="mono"
        style="text-transform:uppercase"
        spellcheck="false"
        bind:value={locator}
      /><small>{$t("st_loc_hint")}</small></label
    >
    <label class="field"
      ><span>{$t("sv_f_port")}</span><select
        id="sf-port"
        value={port === null ? "" : String(port)}
        onchange={(e) => (port = e.currentTarget.value === "" ? null : Number(e.currentTarget.value))}
      >
        <option value="">{$t("sv_f_port_auto")}</option>
        {#if portFehlt}<option value={String(port)}>{fill($t("sv_f_port_unknown"), { id: String(port) })}</option>{/if}
        {#each ports as p (p.id)}<option value={String(p.id)}>{p.name}</option>{/each}
      </select></label
    >
    <label class="field full"
      ><span>{$t("sv_f_path")}</span><input
        id="sf-path"
        type="text"
        class="mono"
        style="text-transform:uppercase"
        spellcheck="false"
        placeholder={$t("nc_via_ph")}
        bind:value={pfad}
      /><small>{$t("sv_f_path_hint")}</small></label
    >
    <label class="field"><span>{$t("sv_f_email")}</span><input id="sf-email" type="text" bind:value={email} /></label>
    <label class="field"><span>{$t("sv_f_web")}</span><input id="sf-web" type="text" bind:value={website} /></label>
    <label class="field full"
      ><span>{$t("sv_f_notes")}</span><textarea id="sf-notes" rows="3" bind:value={notes}></textarea></label
    >
  </div>
  {#if mitLogin}
    <fieldset class="login-sec">
      <legend>{$t("lg_title")}</legend>
      {#if vaultFehler}
        <div class="form-error" role="alert">
          <p>{$t("lg_vault_title")}: {vaultFehler}</p>
          {#if !vaultVoruebergehend}<button type="button" id="sf-vault-reset" class="btn ghost" onclick={zuruecksetzen}>{$t("lg_vault_reset")}</button>{/if}
        </div>
      {/if}
      {#each eigene as own (own)}
        {@const r = rows[own]}
        {#if r}
          <div class="login-row" data-login-own={own}>
            <div class="login-head">
              <strong class="mono">{own}</strong>
              {#if ohneAnmeldung(r)}<small data-login-none>{$t("sf_login_none")}</small>{/if}
            </div>
            <div class="form-grid">
              <label class="field"
                ><span>{$t("lg_method")}</span><select id={`sf-${own}-login-method`} bind:value={r.method}
                  ><option value="none">{$t("lg_m_none")}</option><option value="password">{$t("lg_m_password")}</option
                  ><option value="numbers">{$t("lg_m_numbers")}</option></select
                ></label
              >
              <label class="field"
                ><span>{$t("lg_user")}</span><input
                  id={`sf-${own}-login-user`}
                  type="text"
                  class="mono"
                  autocomplete="off"
                  spellcheck="false"
                  bind:value={r.user}
                /></label
              >
              {#each SECRETS as k (k)}
                {@const sec = r.secrets[k]}
                <!-- Passwörter untereinander über die ganze Breite: lange Werte bleiben lesbar. -->
                <div class="field full">
                  <span>{$t(k === "login" ? "lg_pw_login" : "lg_pw_sysop")}</span>
                  {#if sec.stored && !sec.editing}
                    <div class="pw-row">
                      {#if sec.revealed !== null}<code class="mono">{sec.revealed}</code>{:else}<span class="pw-state">●●●●●● {$t("lg_stored")}</span>{/if}
                      <button type="button" id={`sf-${own}-${k}-eye`} class="btn ghost" title={$t(sec.revealed !== null ? "lg_hide" : "lg_show")} onclick={() => zeigen(own, k)}
                        ><Icon name="eye" small /></button
                      >
                      <button type="button" id={`sf-${own}-${k}-edit`} class="btn ghost" onclick={() => aendern(own, k)}>{$t("lg_change")}</button>
                      <button type="button" id={`sf-${own}-${k}-remove`} class="btn ghost" onclick={() => entfernen(own, k)}>{$t("lg_remove")}</button>
                    </div>
                  {:else}
                    <div class="pw-row">
                      <input
                        id={`sf-${own}-${k}-pw`}
                        type={sec.visible ? "text" : "password"}
                        class="mono"
                        autocomplete="off"
                        spellcheck="false"
                        bind:value={sec.value}
                      />
                      <button type="button" id={`sf-${own}-${k}-eye`} class="btn ghost" title={$t(sec.visible ? "lg_hide" : "lg_show")} onclick={() => zeigen(own, k)}
                        ><Icon name="eye" small /></button
                      >
                    </div>
                    {#if sec.remove}<small>{$t("lg_removing")}</small>{/if}
                  {/if}
                </div>
              {/each}
              <div class="full">
                <SwitchRow id={`sf-${own}-login-auto`} title={$t("lg_auto")} checked={r.auto} onchange={(v) => (r.auto = v)} />
              </div>
            </div>
          </div>
        {/if}
      {/each}
      <p class="lg-hint">{$t("lg_hint")}</p>
    </fieldset>
  {/if}
  {#if fehler}<p class="form-error" role="alert">{fehler}</p>{/if}
  <div class="actions">
    <button type="submit" class="btn primary" disabled={laeuft}
      ><Icon name="check" small /><span>{$t("sv_save")}</span></button
    >
    {#if oncancel}<button type="button" class="btn ghost" onclick={oncancel}>{$t("cancel")}</button>{/if}
  </div>
</form>

<style>
  .login-sec{margin:14px 0 0; padding:10px 12px 12px; border:1px solid var(--line); border-radius:10px; max-width:820px}
  .login-sec legend{padding:0 6px; font-size:12px; font-weight:600; color:var(--muted)}
  .pw-row{display:flex; gap:6px; align-items:center}
  .pw-row input{flex:1; min-width:0}
  .pw-state{color:var(--muted)}
  .pw-row code{flex:1; min-width:0; overflow-wrap:anywhere}
  .lg-hint{margin:8px 0 0; font-size:11.5px; color:var(--faint)}
  .login-row + .login-row{margin-top:12px; padding-top:10px; border-top:1px solid var(--line)}
  .login-head{display:flex; align-items:baseline; gap:10px; margin-bottom:6px}
  .login-head small{color:var(--muted)}
</style>
