<script lang="ts">
  import { engineText, errText } from "../../lib/engineText";
  import { onMount } from "svelte";
  import { open, save } from "@tauri-apps/plugin-dialog";
  import SwitchRow from "./SwitchRow.svelte";
  import { t, fill } from "../../lib/i18n";
  import { showNotice, reloadAfterRestore, markBackupDone, settings } from "../../lib/stores";
  import {
    createBackup,
    inspectBackup,
    listSafetyBackups,
    openDataFolder,
    restoreBackup,
    vaultAvailable,
    type BackupInfo,
    type Part,
    type SafetyEntry,
  } from "../../lib/api";

  const PARTS: { id: Part; title: string; sub: string }[] = [
    { id: "settings", title: "bk_part_settings", sub: "bk_part_settings_sub" },
    { id: "stations", title: "bk_part_stations", sub: "bk_part_stations_sub" },
    { id: "log", title: "bk_part_log", sub: "bk_part_log_sub" },
    { id: "aprs", title: "bk_part_aprs", sub: "bk_part_aprs_sub" },
    { id: "secrets", title: "bk_part_secrets", sub: "bk_part_secrets_sub" },
    { id: "station_key", title: "bk_part_station_key", sub: "bk_part_station_key_sub" },
  ];
  const ALLE_AUS = { settings: false, stations: false, log: false, aprs: false, secrets: false, station_key: false };
  /** Teile, die den Passwortspeicher brauchen. */
  const imTresor = (id: Part): boolean => id === "secrets" || id === "station_key";
  const DIR_KEY = "hamterm.backupDir";

  // Sicherung erstellen
  let gewaehlt = $state<Record<Part, boolean>>({ settings: true, stations: true, log: true, aprs: true, secrets: true, station_key: true });
  /** Mit Passwort schützen (Standard ein); ohne Schutz keine Passwörter im Backup. */
  let schutz = $state(true);
  let pw = $state("");
  let pw2 = $state("");
  let tresor = $state(true);
  let fehler = $state("");
  /** Hinweise der letzten Sicherung (z. B. Rufzeichen ohne Stationsschlüssel). */
  let chinweis = $state("");
  let busy = $state(false);

  // Sicherung einspielen
  let rpfad = $state("");
  let rpw = $state("");
  let braucht = $state(false);
  let info = $state<BackupInfo | null>(null);
  let rteile = $state<Record<Part, boolean>>({ ...ALLE_AUS });
  let rfehler = $state("");
  let rhinweis = $state("");
  let rbusy = $state(false);
  /** Passwort der gewählten Sicherung; nur bis zum Einspielen gehalten. */
  let pwMerk = $state<string | null>(null);
  let sicherungen = $state<SafetyEntry[]>([]);

  const secretsOk = $derived(tresor && schutz);
  const keyOk = $derived(tresor && ($settings?.calls ?? []).some((c) => c.call.trim() !== ""));
  const teilOk = (id: Part): boolean => (id === "secrets" ? secretsOk : id === "station_key" ? keyOk : true);

  function lesenDir(): string {
    try {
      return localStorage.getItem(DIR_KEY) ?? "";
    } catch {
      return "";
    }
  }
  function merkenDir(pfad: string): void {
    const i = Math.max(pfad.lastIndexOf("/"), pfad.lastIndexOf("\\"));
    if (i <= 0) return;
    try {
      localStorage.setItem(DIR_KEY, pfad.slice(0, i));
    } catch {
      /* ohne Speicher geht es auch */
    }
  }
  function vorschlag(name: string): string {
    const dir = lesenDir();
    return dir ? `${dir}/${name}` : name;
  }
  function heute(): string {
    const d = new Date();
    const p = (n: number) => String(n).padStart(2, "0");
    return `${d.getFullYear()}-${p(d.getMonth() + 1)}-${p(d.getDate())}`;
  }
  const msg = errText;

  async function listeLaden(): Promise<void> {
    try {
      sicherungen = await listSafetyBackups();
    } catch {
      sicherungen = [];
    }
  }

  onMount(() => {
    vaultAvailable().then(
      (v) => (tresor = v),
      () => (tresor = false),
    );
    void listeLaden();
  });

  async function erstellen(): Promise<void> {
    fehler = "";
    chinweis = "";
    if (schutz && pw === "") {
      fehler = $t("bk_pw_required");
      return;
    }
    if (schutz && pw !== pw2) {
      fehler = $t("bk_pw_mismatch");
      return;
    }
    const teile = PARTS.map((p) => p.id).filter((id) => gewaehlt[id] && teilOk(id));
    if (teile.length === 0) {
      fehler = $t("bk_no_parts");
      return;
    }
    busy = true;
    try {
      const pfad = await save({
        defaultPath: vorschlag(`hamterm-backup-${heute()}.htbak`),
        filters: [{ name: "hamterm-Backup", extensions: ["htbak"] }],
      });
      if (!pfad) return;
      const res = await createBackup(teile, schutz ? pw : null, pfad);
      const ausgelassen = res?.skipped_group_keys ?? 0;
      chinweis = (res?.notes ?? []).map((n) => engineText(n, $t)).join("; ");
      merkenDir(pfad);
      // Erinnerung erledigt, sobald der Stationsschlüssel gesichert ist.
      if (teile.includes("secrets") || teile.includes("station_key")) markBackupDone();
      pw = "";
      pw2 = "";
      showNotice(ausgelassen > 0 ? "bk_created_skipped" : "bk_created", { path: pfad, count: String(ausgelassen ?? 0) });
    } catch (e) {
      fehler = msg(e);
    } finally {
      pw = "";
      pw2 = "";
      busy = false;
    }
  }

  async function pruefen(pfad: string, passwort: string | null): Promise<void> {
    rfehler = "";
    info = null;
    rbusy = true;
    try {
      const i = await inspectBackup(pfad, passwort);
      info = i;
      pwMerk = passwort;
      braucht = false;
      rteile = { ...ALLE_AUS };
      // Passwörter und Schlüssel nur vorwählen, wenn sie hier gespeichert werden können.
      for (const p of i.parts) rteile[p] = !imTresor(p) || tresor;
      rpw = "";
    } catch (e) {
      if (msg(e) === "PASSWORD_REQUIRED") {
        braucht = true;
        rpw = "";
      } else {
        // Wurde ein Passwort versucht, bleibt das Feld für einen neuen Versuch.
        braucht = passwort !== null;
        rpw = "";
        rfehler = msg(e);
      }
    } finally {
      rbusy = false;
    }
  }

  async function waehlen(): Promise<void> {
    rfehler = "";
    try {
      const pfad = await open({
        defaultPath: lesenDir() || undefined,
        filters: [{ name: "hamterm-Backup", extensions: ["htbak"] }],
      });
      if (typeof pfad !== "string") return;
      merkenDir(pfad);
      rpfad = pfad;
      rpw = "";
      await pruefen(pfad, null);
    } catch (e) {
      rfehler = msg(e);
    }
  }

  async function vonListe(pfad: string): Promise<void> {
    rpfad = pfad;
    rpw = "";
    await pruefen(pfad, null);
  }

  async function einspielen(): Promise<void> {
    if (!info) return;
    const teile = PARTS.map((p) => p.id).filter(
      (id) => info!.parts.includes(id) && rteile[id] && (!imTresor(id) || tresor),
    );
    if (teile.length === 0) {
      rfehler = $t("bk_no_parts");
      return;
    }
    rfehler = "";
    rhinweis = "";
    rbusy = true;
    const verschluesselt = info.encrypted;
    try {
      const res = await restoreBackup(rpfad, pwMerk, teile);
      showNotice("bk_restored", { path: res.safety });
      if (res.notes.length > 0) rhinweis = fill($t("bk_restore_dropped"), { notes: res.notes.map((n) => engineText(n, $t)).join("; ") });
      info = null;
      rpfad = "";
      pwMerk = null;
    } catch (e) {
      rfehler = msg(e);
      // Ohne gemerktes Passwort muss eine verschlüsselte Sicherung neu geprüft werden.
      if (verschluesselt) {
        info = null;
        braucht = true;
        rpw = "";
      }
    } finally {
      // Das Passwort nie über einen Einspielversuch hinaus halten.
      pwMerk = null;
      // Auch nach Fehlern oder teilweisem Einspielen die Anzeige auffrischen.
      try {
        await reloadAfterRestore();
      } catch (e) {
        rfehler = (rfehler ? rfehler + " " : "") + fill($t("bk_reload_failed"), { error: msg(e) });
      }
      await listeLaden();
      rbusy = false;
    }
  }

  // Das Passwort einer verschlüsselten Sicherung wird nur bis zum Einspielen gehalten.
  async function pruefenMitPw(): Promise<void> {
    await pruefen(rpfad, rpw);
  }

  function ordner(): void {
    openDataFolder("backups").catch((e) => (rfehler = msg(e)));
  }

  function groesse(n: number): string {
    return n >= 1048576 ? `${(n / 1048576).toFixed(1)} MB` : `${Math.max(1, Math.round(n / 1024))} kB`;
  }
</script>

<div class="panel-h">
  <h2 class="page-h">{$t("set_backup")}</h2>
  <p>{$t("bk_desc")}</p>
</div>

<div class="card">
  <h3>{$t("bk_create")}</h3>
  {#each PARTS as p (p.id)}
    <SwitchRow
      id={`bk-part-${p.id}`}
      title={$t(p.title)}
      sub={$t(p.sub)}
      checked={gewaehlt[p.id] && teilOk(p.id)}
      disabled={busy || !teilOk(p.id)}
      onchange={(v) => (gewaehlt[p.id] = v)}
    />
  {/each}
  {#if !tresor}
    <p class="note">{$t("bk_secrets_no_vault")}</p>
  {:else if !schutz}
    <p class="note">{$t("bk_secrets_need_pw")}</p>
  {/if}
  <SwitchRow
    id="bk-protect"
    title={$t("bk_protect")}
    sub={$t(schutz ? "bk_encrypted_hint" : "bk_unencrypted_hint")}
    checked={schutz}
    disabled={busy}
    onchange={(v) => (schutz = v)}
  />
  {#if schutz}
    <div class="field">
      <label for="bk-pw">{$t("bk_password")}</label>
      <input id="bk-pw" type="password" autocomplete="new-password" bind:value={pw} disabled={busy} />
    </div>
    <div class="field">
      <label for="bk-pw2">{$t("bk_password2")}</label>
      <input id="bk-pw2" type="password" autocomplete="new-password" bind:value={pw2} disabled={busy} />
    </div>
  {/if}
  {#if fehler}<p class="form-error" role="alert">{fehler}</p>{/if}
  {#if chinweis}<p class="note" role="status" data-bk-create-note>{chinweis}</p>{/if}
  <div>
    <button type="button" class="btn primary" data-bk-create disabled={busy} onclick={erstellen}>{$t("bk_create_btn")}</button>
  </div>
</div>

<div class="card">
  <h3>{$t("bk_restore")}</h3>
  <p class="note">{$t("bk_restore_warn")}</p>
  <div>
    <button type="button" class="btn" data-bk-pick disabled={rbusy} onclick={waehlen}>{$t("bk_pick")}</button>
  </div>
  {#if rpfad && braucht}
    <div class="field">
      <label for="bk-rpw">{$t("bk_password")}</label>
      <input id="bk-rpw" type="password" autocomplete="off" bind:value={rpw} disabled={rbusy} />
    </div>
    <div>
      <button type="button" class="btn" data-bk-inspect disabled={rbusy || rpw === ""} onclick={pruefenMitPw}
        >{$t("bk_inspect")}</button
      >
    </div>
  {/if}
  {#if info}
    <p class="note">
      {fill($t("bk_info"), { created: info.created.replace("T", " "), version: info.app_version })}
      {info.encrypted ? $t("bk_info_encrypted") : ""}
    </p>
    {#each PARTS.filter((p) => info!.parts.includes(p.id)) as p (p.id)}
      <SwitchRow
        id={`bk-rpart-${p.id}`}
        title={$t(p.title)}
        checked={rteile[p.id] && (!imTresor(p.id) || tresor)}
        disabled={rbusy || (imTresor(p.id) && !tresor)}
        onchange={(v) => (rteile[p.id] = v)}
      />
    {/each}
    <div>
      <button type="button" class="btn primary" data-bk-restore disabled={rbusy} onclick={einspielen}>{$t("bk_restore_btn")}</button>
    </div>
  {/if}
  {#if rfehler}<p class="form-error" role="alert">{rfehler}</p>{/if}
  {#if rhinweis}<p class="note" role="status" data-bk-restore-note>{rhinweis}</p>{/if}
</div>

<div class="card">
  <h3>{$t("bk_safety")}</h3>
  <p>{$t("bk_safety_desc")}</p>
  {#if sicherungen.length === 0}
    <p class="note">{$t("bk_safety_none")}</p>
  {:else}
    {#each sicherungen as s (s.path)}
      <div class="setrow" data-safety>
        <div class="lbl">
          <b>{s.created.replace("T", " ")}</b>
          <small>{groesse(s.size)}</small>
        </div>
        <button type="button" class="btn sm" disabled={rbusy} onclick={() => vonListe(s.path)}>{$t("bk_restore_btn")}</button>
      </div>
    {/each}
  {/if}
  <div>
    <button type="button" class="btn" data-bk-folder onclick={ordner}>{$t("bk_open_folder")}</button>
  </div>
</div>
