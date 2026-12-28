<script lang="ts">
  import { onMount } from "svelte";
  import Icon from "../Icon.svelte";
  import UpdateCard from "./UpdateCard.svelte";
  import LicenseText from "./LicenseText.svelte";
  import { lang, t } from "../../lib/i18n";
  import { helpUrl, HANDBOOK_URL, openHelp } from "../../lib/help";
  import { appVersion, loadVersion } from "../../lib/version";
  import { openUrl } from "../../lib/api";
  import { errText } from "../../lib/engineText";
  import { lastError } from "../../lib/stores";

  /** Öffentliches Repository: Quelltext, Releases, Fehlermeldungen. */
  const REPO_URL = "https://github.com/OE2WAO/hamterm";
  const ISSUES_URL = `${REPO_URL}/issues`;
  const oeffnen = (url: string) => openUrl(url).catch((e) => lastError.set(errText(e)));

  onMount(() => {
    void loadVersion();
  });
</script>

<div class="about-hero">
  <span class="about-logo"><Icon name="logo" /></span>
  <div>
    <div class="about-name">{$t("app_name")}</div>
    <div class="about-tag">{$t("ab_tag")}</div>
    <p class="about-focus">{$t("ab_focus")}</p>
  </div>
</div>

<UpdateCard />

<div class="card">
  <dl class="kv about-kv">
    <dt>{$t("ab_version")}</dt>
    <dd>{$appVersion}</dd>
    <dt>{$t("ab_dev")}</dt>
    <dd>{$t("ab_dev_val")}</dd>
    <dt>{$t("ab_license")}</dt>
    <dd>{$t("ab_license_val")}</dd>
    <dt>{$t("ab_tech")}</dt>
    <dd>{$t("ab_tech_val")}</dd>
    <dt>{$t("ab_platforms")}</dt>
    <dd>{$t("ab_platforms_val")}</dd>
    <dt>{$t("ab_handbook")}</dt>
    <dd><button type="button" class="lnk-btn" data-testid="ab-handbook" title={helpUrl("", $lang)} onclick={() => openHelp("", $lang)}>{HANDBOOK_URL}</button></dd>
    <dt>{$t("ab_source")}</dt>
    <dd><button type="button" class="lnk-btn" data-testid="ab-source" onclick={() => oeffnen(REPO_URL)}>{REPO_URL}</button></dd>
    <dt>{$t("ab_issues")}</dt>
    <dd><button type="button" class="lnk-btn" data-testid="ab-issues" onclick={() => oeffnen(ISSUES_URL)}>{$t("ab_issues_val")}</button></dd>
  </dl>
</div>

<div class="card">
  <h3><Icon name="users" small />{$t("ab_thanks")}</h3>
  <p>{$t("ab_thanks_text")}</p>
</div>
<div class="card" data-testid="ab-legal">
  <h3><Icon name="doc" small />{$t("ab_legal")}</h3>
  <p>{$t("ab_legal_copyright")}</p>
  <p>{$t("ab_legal_free")}</p>
  <p>{$t("ab_legal_warranty")}</p>
  <p>{$t("ab_legal_transmit")}</p>
  <p>{$t("ab_legal_emergency")}</p>
  <LicenseText url="/gpl-3.0.txt" name="gpl" action="gpl" show={$t("ab_gpl_show")} hide={$t("ab_gpl_hide")} />
</div>
<div class="card">
  <h3><Icon name="doc" small />{$t("ab_third")}</h3>
  <p>{$t("ab_third_text")}</p>
  <!-- erzeugt mit tools/gen_third_party.py -->
  <LicenseText url="/third-party-licenses.txt" name="third" action="third-party" show={$t("ab_third_show")} hide={$t("ab_third_hide")} />
</div>
<p class="note" style="max-width:820px">{$t("ab_73")}</p>
