<script lang="ts">
  import { errText } from "../../lib/engineText";
  import SwitchRow from "./SwitchRow.svelte";
  import LegalNoticeDialog from "./LegalNoticeDialog.svelte";
  import GroupKeysPanel from "./GroupKeysPanel.svelte";
  import { t } from "../../lib/i18n";
  import { openUrl, type EmergencySettings, type Settings } from "../../lib/api";
  import { backupDone, changeSettings, lastError, settings, settingsPanel } from "../../lib/stores";

  // Offenlegung der Kompression (Protokollbeschreibung, Wörterbuch, Referenz-Entpacker).
  const PROTOKOLL_URL = "https://github.com/OE2WAO/hamterm-protokoll";

  let rechtshinweis = $state(false);
  let notfall = $derived($settings?.advanced?.emergency?.enabled ?? false);
  let ohneBackup = $derived(notfall && !backupDone());

  function emergency(s: Settings): EmergencySettings {
    return s.advanced?.emergency ?? { enabled: false, legal_ack_at: null, auto_accept_encryption: false };
  }

  function setzen(f: (e: EmergencySettings) => EmergencySettings): void {
    void changeSettings((s) => ({
      ...s,
      advanced: { hamterm_mode: true, ...s.advanced, emergency: f(emergency(s)) },
    }));
  }

  function notfallSchalten(an: boolean): void {
    if (an) {
      // Erst nach dem Rechtshinweis einschalten; bis dahin bleibt alles aus.
      rechtshinweis = true;
    } else {
      setzen((e) => ({ ...e, enabled: false, auto_accept_encryption: false }));
    }
  }

  function bestaetigt(): void {
    rechtshinweis = false;
    const jetzt = Math.floor(Date.now() / 1000);
    setzen((e) => ({ ...e, enabled: true, legal_ack_at: jetzt }));
  }
</script>

<div class="panel-h">
  <h2 class="page-h">{$t("set_advanced")}</h2>
  <p>{$t("adv_desc")}</p>
</div>

{#if $settings}
  <div class="card">
    <SwitchRow
      id="adv-hamterm"
      title={$t("adv_hamterm")}
      sub={$t("adv_hamterm_sub")}
      checked={$settings.advanced?.hamterm_mode ?? true}
      onchange={(v) => void changeSettings((s) => ({ ...s, advanced: { ...s.advanced, hamterm_mode: v } }))}
    />
    <p class="adv-note" data-testid="adv-comp-note">
      {$t("adv_comp_note")}
      <button type="button" class="lnk-btn" data-testid="adv-comp-link" onclick={() => openUrl(PROTOKOLL_URL).catch((e) => lastError.set(errText(e)))}>{PROTOKOLL_URL}</button>
    </p>
  </div>

  <h3 class="sub-h">{$t("emg_section")}</h3>
  <div class="card">
    <SwitchRow id="adv-emergency" title={$t("emg_enable")} sub={$t("emg_enable_sub")} checked={notfall} onchange={notfallSchalten} />
    {#if notfall}
      <SwitchRow
        id="adv-emergency-auto"
        title={$t("emg_auto")}
        sub={$t("emg_auto_sub")}
        checked={$settings.advanced?.emergency?.auto_accept_encryption ?? false}
        onchange={(v) => setzen((e) => ({ ...e, auto_accept_encryption: v }))}
      />
    {/if}
    {#if ohneBackup}
      <p class="emg-backup" data-testid="emg-backup-hint">
        {$t("emg_no_backup")}
        <button type="button" class="btn sm" data-testid="emg-backup-btn" onclick={() => settingsPanel.set("backup")}>{$t("emg_to_backup")}</button>
      </p>
    {/if}
  </div>
  {#if notfall}
    <GroupKeysPanel />
  {/if}
{/if}

{#if rechtshinweis}
  <LegalNoticeDialog
    onconfirm={bestaetigt}
    oncancel={() => {
      rechtshinweis = false;
      // Der Schalter springt auf den Stand der Einstellungen (aus) zurück.
      const el = document.getElementById("adv-emergency") as HTMLInputElement | null;
      if (el) el.checked = notfall;
    }}
  />
{/if}

<style>
  .sub-h { margin: 18px 0 8px; font-size: 14px; }
  .emg-backup { display: flex; gap: 10px; align-items: center; flex-wrap: wrap; margin: 10px 0 0; color: var(--muted); font-size: 12.5px; }
</style>
