<script lang="ts">
  // Bake in MONITOR: Absender, Ziel, Weg, Port und Text; einmal senden oder im Abstand wiederholen.
  import { beaconSend, beaconStop, renderTextPreview, type BeaconSettings } from "../lib/api";
  import { beacon, BEACON_DEFAULT, BEACON_MAX_BYTES, BEACON_MAX_MIN, BEACON_MIN_MIN, beaconBytes, beaconVia } from "../lib/beacon";
  import { dateStyle, fmtTime } from "../lib/datetime";
  import { engineText, errText } from "../lib/engineText";
  import { fill, lang, t } from "../lib/i18n";
  import { profilesOnPort } from "../lib/ownCalls";
  import { portOn } from "../lib/portStatus";
  import { changeSettings, settings } from "../lib/stores";

  let b = $derived<BeaconSettings>({ ...BEACON_DEFAULT, ...$settings?.beacon });
  // Ein externes Modem kann keine einzelnen Frames senden.
  let ports = $derived(
    ($settings?.ports ?? []).filter((p) => portOn(p) && p.kind.type !== "external_modem" && profilesOnPort($settings, p.id).length > 0),
  );
  /** Gespeicherter Port der Bake ist ein Modemport: nicht still auf einen anderen ausweichen. */
  let modemPort = $derived(($settings?.ports ?? []).find((p) => p.id === b.port && p.kind.type === "external_modem"));
  let port = $derived(ports.find((p) => p.id === b.port) ?? ports[0]);
  /** Absender auf dem Port: jede SSID jeder Unterkonfiguration. */
  let absender = $derived(
    port
      ? profilesOnPort($settings, port.id).flatMap(({ entry, profile }) =>
          [...profile.ssids]
            .sort((x, y) => x - y)
            .map((ssid) => ({
              key: `${profile.id}:${ssid}`,
              profile: profile.id,
              ssid,
              call: entry.call.trim(),
              name: ssid ? `${entry.call.trim()}-${ssid}` : entry.call.trim(),
            })),
        )
      : [],
  );
  let von = $derived(absender.find((a) => a.profile === b.profile && a.ssid === b.ssid) ?? absender[0]);

  let text = $state<string | null>(null);
  let aktText = $derived(text ?? b.text);
  let bytes = $state(0);
  let fehler = $state("");
  let gesendet = $state(false);
  let laeuft = $state(false);
  let status = $derived($beacon.status);
  let stil = $derived(dateStyle($settings?.ui.date_format, $lang));

  function aendern(f: Partial<BeaconSettings>): void {
    gesendet = false;
    void changeSettings((s) => ({ ...s, beacon: { ...BEACON_DEFAULT, ...s.beacon, ...f } }));
  }

  // Länge mit eingesetzten Platzhaltern, kurz nach der letzten Eingabe.
  $effect(() => {
    const vorlage = aktText;
    const call = von?.call;
    const utf8 = port?.tx_charset === "Utf8";
    let gilt = true;
    const z = setTimeout(() => {
      renderTextPreview(vorlage, false, call).then(
        (r) => gilt && (bytes = beaconBytes(r.text, utf8)),
        () => gilt && (bytes = beaconBytes(vorlage, utf8)),
      );
    }, 150);
    return () => {
      gilt = false;
      clearTimeout(z);
    };
  });

  let zuLang = $derived(bytes > BEACON_MAX_BYTES);
  let bereit = $derived(!modemPort && !!port && !!von && b.dest.trim() !== "" && aktText.trim() !== "" && !zuLang && !laeuft);

  async function senden(wiederholen: boolean): Promise<void> {
    if (!port || !von || laeuft) return;
    fehler = "";
    gesendet = false;
    laeuft = true;
    try {
      await beaconSend(
        { port: port.id, profile: von.profile, ssid: von.ssid, dest: b.dest.trim(), via: beaconVia(b.via), text: aktText },
        wiederholen ? b.interval_min : null,
      );
      gesendet = true;
    } catch (e) {
      fehler = errText(e);
    } finally {
      laeuft = false;
    }
  }

  function stoppen(): void {
    gesendet = false;
    beaconStop().catch((e) => (fehler = errText(e)));
  }

  function abstand(el: HTMLInputElement): void {
    const n = Math.round(Number(el.value));
    const ok = Number.isFinite(n) && el.value.trim() !== "" ? Math.min(BEACON_MAX_MIN, Math.max(BEACON_MIN_MIN, n)) : b.interval_min;
    el.value = String(ok);
    aendern({ interval_min: ok });
  }
</script>

<div class="beacon" data-testid="beacon-bar">
  {#if !port}
    <p class="note">{$t("bc_no_port")}</p>
  {:else}
    <div class="bc-row">
      <label
        ><span>{$t("bc_port")}</span><select id="bc-port" value={modemPort?.id ?? port.id} onchange={(e) => aendern({ port: Number(e.currentTarget.value) })}
          >{#if modemPort}<option value={modemPort.id} disabled>{fill($t("bc_port_invalid"), { name: modemPort.name })}</option>{/if}{#each ports as p (p.id)}<option value={p.id}>{p.name}</option>{/each}</select
        ></label
      >
      <label
        ><span>{$t("bc_from")}</span><select
          id="bc-from"
          disabled={!!modemPort}
          value={von?.key}
          onchange={(e) => {
            const a = absender.find((x) => x.key === e.currentTarget.value);
            if (a) aendern({ port: port.id, profile: a.profile, ssid: a.ssid });
          }}>{#each absender as a (a.key)}<option value={a.key}>{a.name}</option>{/each}</select
        ></label
      >
      <label
        ><span>{$t("bc_to")}</span><input
          id="bc-dest"
          class="mono"
          type="text"
          list="bc-dests"
          maxlength="9"
          autocomplete="off"
          spellcheck="false"
          value={b.dest}
          onchange={(e) => aendern({ dest: (e.currentTarget.value = e.currentTarget.value.trim().toUpperCase()) })}
        /></label
      >
      <datalist id="bc-dests"><option value="BEACON"></option><option value="CQ"></option><option value="QST"></option><option value="MAIL"></option></datalist>
      <label class="wide"
        ><span>{$t("bc_via")}</span><input
          id="bc-via"
          class="mono"
          type="text"
          autocomplete="off"
          spellcheck="false"
          placeholder={$t("bc_via_ph")}
          value={b.via}
          onchange={(e) => aendern({ via: (e.currentTarget.value = beaconVia(e.currentTarget.value).join(" ")) })}
        /></label
      >
    </div>
    {#if modemPort}<p class="note" role="alert" data-hint="bc-port-modem">{fill($t("bc_port_modem"), { name: modemPort.name })}</p>{/if}
    <div class="bc-row">
      <input
        id="bc-text"
        class="bc-text"
        type="text"
        autocomplete="off"
        aria-label={$t("bc_text")}
        placeholder={$t("bc_text")}
        title={$t("bc_text_tip")}
        value={aktText}
        oninput={(e) => {
          text = e.currentTarget.value;
          gesendet = false;
        }}
        onchange={() => aendern({ text: aktText })}
      /><span class="bc-len mono" class:err={zuLang} title={$t("bc_len_tip")}>{bytes}/{BEACON_MAX_BYTES}</span>
    </div>
    <div class="bc-row">
      <button type="button" class="btn sm" data-action="beacon-once" disabled={!bereit} onclick={() => void senden(false)}>{$t("bc_once")}</button>
      <span class="vsep"></span>
      {#if status}
        <button type="button" class="btn sm" data-action="beacon-stop" onclick={stoppen}>{$t("bc_stop")}</button>
        <span class="bc-state" role="status"
          >{fill($t("bc_active"), { from: status.from, dest: status.dest, n: String(status.every_min), time: fmtTime(status.next_ms, stil) })}</span
        >
      {:else}
        <button type="button" class="btn sm" data-action="beacon-repeat" disabled={!bereit} onclick={() => void senden(true)}>{$t("bc_repeat")}</button>
        <label class="bc-min"
          ><span>{$t("bc_every")}</span><input
            id="bc-min"
            type="number"
            min={BEACON_MIN_MIN}
            max={BEACON_MAX_MIN}
            value={b.interval_min}
            onchange={(e) => abstand(e.currentTarget)}
          /><span>min</span></label
        >
        {#if gesendet}<span class="bc-state" role="status">{$t("bc_sent")}</span>{/if}
      {/if}
      {#if fehler || $beacon.error}<span class="bc-state err" role="alert">{fehler || engineText($beacon.error, $t)}</span>{/if}
    </div>
  {/if}
</div>
