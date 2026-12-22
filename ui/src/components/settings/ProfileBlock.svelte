<script lang="ts">
  // Ein Block „SSID-Unterkonfiguration“ im Rufzeichen-Formular: Bezeichnung,
  // SSID-Pool, Ports, Standard, Löschen. Änderungen gehen als neues Objekt an `onchange`.
  import { t, fill } from "../../lib/i18n";
  import type { CallSettings, PortSettings, SsidProfile } from "../../lib/api";
  import { outgoingCall, profileLabel, selectAllSsids, takenSsids } from "../../lib/ownCalls";

  let {
    entry,
    profile,
    ports,
    isDefault,
    canDelete,
    onchange,
    onmakedefault,
    ondelete,
  }: {
    /** Entwurf des Rufzeichens (für belegte SSIDs und Anzeige). */
    entry: CallSettings;
    profile: SsidProfile;
    ports: PortSettings[];
    isDefault: boolean;
    canDelete: boolean;
    onchange: (p: SsidProfile) => void;
    onmakedefault: () => void;
    ondelete: () => void;
  } = $props();

  const SSIDS = Array.from({ length: 16 }, (_, i) => i);

  let belegt = $derived(takenSsids(entry, profile.id));

  /** Bezeichnung der Unterkonfiguration, die SSID `n` hält. */
  function halter(n: number): string {
    const p = entry.profiles.find((x) => x.id !== profile.id && x.ssids.includes(n));
    return p ? profileLabel(entry, p) : "";
  }

  const sortiert = (xs: number[]): number[] => [...new Set(xs)].sort((a, b) => a - b);

  function ssidSetzen(n: number, an: boolean): void {
    const rest = profile.ssids.filter((x) => x !== n);
    onchange({ ...profile, ssids: sortiert(an ? [...rest, n] : rest) });
  }

  function portSetzen(id: number, an: boolean): void {
    const rest = profile.ports.filter((x) => x !== id);
    onchange({ ...profile, ports: an ? [...rest, id] : rest });
  }
</script>

<fieldset class="prof-block" data-profile={profile.id} data-default={isDefault ? "" : undefined}>
  <legend class="mono"
    >{profileLabel(entry, profile)}{#if isDefault}
      <span class="chip acc">★ {$t("st_is_default")}</span>{/if}</legend
  >
  <label class="field" for={`pr-label-${profile.id}`}
    ><span>{$t("st_profile_label")}</span><input
      type="text"
      id={`pr-label-${profile.id}`}
      data-profile-label
      autocomplete="off"
      value={profile.label}
      oninput={(e) => onchange({ ...profile, label: e.currentTarget.value })}
    /></label
  >
  <div class="prof-sec">
    <div class="prof-head">
      <span>{$t("st_ssids")}</span>
      <button type="button" class="btn sm" data-ssid-all onclick={() => onchange({ ...profile, ssids: selectAllSsids(entry, profile.id) })}
        >{$t("st_ssid_all")}</button
      >
      <button type="button" class="btn sm" data-ssid-none onclick={() => onchange({ ...profile, ssids: [] })}>{$t("st_sel_none")}</button>
    </div>
    <div class="ssid-grid">
      {#each SSIDS as n (n)}
        {@const weg = belegt.has(n)}
        <label class="ssid-chk mono" class:taken={weg} title={weg ? fill($t("st_ssid_taken"), { label: halter(n) }) : undefined}
          ><input
            type="checkbox"
            data-ssid={n}
            checked={profile.ssids.includes(n)}
            disabled={weg}
            title={weg ? fill($t("st_ssid_taken"), { label: halter(n) }) : undefined}
            onchange={(e) => ssidSetzen(n, e.currentTarget.checked)}
          />{n}</label
        >
      {/each}
    </div>
    {#if profile.ssids.length}<small class="prof-out" data-out-hint
        >{fill($t("st_out_hint"), { call: outgoingCall(entry, profile) })}</small
      >{/if}
  </div>
  <div class="prof-sec">
    <div class="prof-head">
      <span>{$t("st_ports")}</span>
      <button type="button" class="btn sm" data-port-all onclick={() => onchange({ ...profile, ports: ports.map((p) => p.id) })}
        >{$t("st_port_all")}</button
      >
      <button type="button" class="btn sm" data-port-none onclick={() => onchange({ ...profile, ports: [] })}>{$t("st_sel_none")}</button>
    </div>
    <div class="port-chks">
      {#each ports as p (p.id)}
        <label class="ssid-chk"
          ><input
            type="checkbox"
            data-port={p.id}
            checked={profile.ports.includes(p.id)}
            onchange={(e) => portSetzen(p.id, e.currentTarget.checked)}
          />{p.name}</label
        >
      {:else}
        <small class="prof-out">{$t("st_no_ports")}</small>
      {/each}
    </div>
  </div>
  <div class="actions">
    {#if !isDefault}<button type="button" class="btn sm" data-make-default onclick={onmakedefault}>{$t("st_make_default")}</button>{/if}
    <button type="button" class="btn sm danger" data-delete-profile disabled={!canDelete} onclick={ondelete}>{$t("st_delete_profile")}</button>
  </div>
</fieldset>
