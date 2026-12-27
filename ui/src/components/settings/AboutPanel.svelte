<script lang="ts">
  import { onMount } from "svelte";
  import Icon from "../Icon.svelte";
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

  /** Lizenztexte der Drittanbieter (ui/public, erzeugt mit tools/gen_third_party.py). */
  let lizenzen = $state<string | null>(null);
  let lizenzFehler = $state(false);

  async function lizenzenZeigen(): Promise<void> {
    if (lizenzen !== null) {
      lizenzen = null;
      return;
    }
    lizenzFehler = false;
    try {
      const r = await fetch("/third-party-licenses.txt");
      if (!r.ok) throw new Error(String(r.status));
      lizenzen = await r.text();
    } catch {
      lizenzFehler = true;
    }
  }
</script>

<div class="about-hero">
  <span class="about-logo"><Icon name="logo" /></span>
  <div>
    <div class="about-name">{$t("app_name")}</div>
    <div class="about-tag">{$t("ab_tag")}</div>
  </div>
</div>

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
<div class="card">
  <h3><Icon name="doc" small />{$t("ab_third")}</h3>
  <p>{$t("ab_third_text")}</p>
  <button type="button" class="btn" data-action="third-party" aria-expanded={lizenzen !== null} onclick={lizenzenZeigen}
    >{lizenzen === null ? $t("ab_third_show") : $t("ab_third_hide")}</button
  >
  {#if lizenzFehler}<p class="note" data-testid="third-error">{$t("ab_third_error")}</p>{/if}
  {#if lizenzen !== null}<pre class="third-text" data-testid="third-text">{lizenzen}</pre>{/if}
</div>
<p class="note" style="max-width:820px">{$t("ab_73")}</p>

<style>
  .third-text {
    margin-top: 10px;
    max-height: 420px;
    overflow: auto;
    padding: 10px;
    border: 1px solid var(--line);
    border-radius: 6px;
    font-family: var(--font-mono);
    font-size: 11.5px;
    white-space: pre-wrap;
    user-select: text;
  }
</style>
