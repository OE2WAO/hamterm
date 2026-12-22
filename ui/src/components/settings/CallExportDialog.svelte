<script lang="ts">
  // Rufzeichen exportieren: Passwort (zweimal) wählen, Datei speichern, Zahlen melden.
  import { t, fill } from "../../lib/i18n";
  import { MIN_FILE_PW } from "../../lib/ownCalls";
  import { save } from "@tauri-apps/plugin-dialog";
  import { exportCall, type CallMoveCounts } from "../../lib/api";
  import { errText } from "../../lib/engineText";

  /** Gespeichertes Rufzeichen; `unsaved` = neu oder mit ungespeicherten Änderungen (gesperrt). */
  let { call, unsaved }: { call: string; unsaved: boolean } = $props();

  const EXT = "hamterm-call";
  const MIN_PW = MIN_FILE_PW;
  let offen = $state(false);
  let pw = $state("");
  let pw2 = $state("");
  let fehler = $state("");
  let ergebnis = $state("");
  let busy = $state(false);

  function zahlenText(c: CallMoveCounts): string {
    const teile: string[] = [];
    teile.push(c.station_key ? $t("cm_part_key") : $t("cm_part_nokey"));
    teile.push(
      fill($t("cm_part_logins"), { n: String(c.logins) }),
      fill($t("cm_part_contacts"), { n: String(c.contacts) }),
      fill($t("cm_part_log"), { n: String(c.log) }),
      fill($t("cm_part_mails"), { n: String(c.mails) }),
    );
    return teile.join(", ");
  }

  function umschalten(): void {
    offen = !offen;
    if (!offen) {
      pw = "";
      pw2 = "";
      fehler = "";
    }
  }

  async function exportieren(): Promise<void> {
    fehler = "";
    ergebnis = "";
    if ([...pw].length < MIN_PW) {
      fehler = $t("cm_pw_short");
      return;
    }
    if (pw !== pw2) {
      fehler = $t("cm_pw_mismatch");
      return;
    }
    busy = true;
    try {
      const pfad = await save({ defaultPath: `${call}.${EXT}`, filters: [{ name: $t("cm_file"), extensions: [EXT] }] });
      if (!pfad) return;
      const z = await exportCall(call, pfad, pw);
      ergebnis = fill($t("cm_exported"), { parts: zahlenText(z) });
      pw = "";
      pw2 = "";
      offen = false;
    } catch (e) {
      fehler = errText(e);
    } finally {
      busy = false;
    }
  }
</script>

<div class="call-move" data-call-export>
  <p class="muted">{$t("cm_export_sub")}</p>
  <div class="actions">
    <button type="button" class="btn sm" data-cm-export disabled={unsaved || busy} onclick={umschalten}>{$t("cm_export")}</button>
    {#if unsaved}<small data-cm-unsaved>{$t("cm_export_unsaved")}</small>{/if}
  </div>
  {#if offen && !unsaved}
    <div class="form-grid">
      <label class="field" for="cm-pw"
        ><span>{$t("cm_pw")}</span><input id="cm-pw" type="password" autocomplete="new-password" bind:value={pw} disabled={busy} /><small>{$t("st_key_pw_hint")}</small></label
      >
      <label class="field" for="cm-pw2"
        ><span>{$t("cm_pw2")}</span><input id="cm-pw2" type="password" autocomplete="new-password" bind:value={pw2} disabled={busy} /></label
      >
    </div>
    <div class="actions">
      <button type="button" class="btn sm primary" data-cm-export-go disabled={busy} onclick={exportieren}>{$t("cm_export_go")}</button>
    </div>
  {/if}
  {#if fehler}<p class="form-error" role="alert" data-cm-error>{fehler}</p>{/if}
  {#if ergebnis}<p class="chip acc" role="status" data-cm-result>{ergebnis}</p>{/if}
</div>
