<script lang="ts">
  // TRACE: mitgelesene Verbindung als Unterhaltung, im Stil des Terminals.
  import { tick } from "svelte";
  import { t, fill } from "../lib/i18n";
  import { settings, normalizeTermStyle } from "../lib/stores";
  import { timeOf } from "../lib/monitorFormat";
  import { toggleTraceStyle, traceStyleOverride, type Trace, type TraceBlock } from "../lib/trace";
  import Icon from "./Icon.svelte";

  let { trace }: { trace: Trace } = $props();

  let liste: HTMLDivElement | undefined = $state();
  let unten = true;
  let stilGlobal = $derived(normalizeTermStyle($settings?.ui?.term_style));
  let stil = $derived($traceStyleOverride[trace.id] ?? stilGlobal);
  let leer = $derived(!trace.blocks.some((b) => b.kind === "text"));

  const zeit = (ms: number): string => timeOf({ time_ms: ms } as never);
  const own = (b: TraceBlock): boolean => b.kind === "text" && b.from === trace.caller;

  function sysText(b: TraceBlock): string {
    if (b.kind !== "sys") return "";
    const from = b.from ?? "";
    switch (b.sys) {
      case "start":
        return fill($t("trace_sys_start"), { time: zeit(b.time_ms) });
      case "connect":
        return fill($t("trace_sys_connect"), { from, to: from === trace.a ? trace.b : trace.a });
      case "disconnect":
        return fill($t("trace_sys_disconnect"), { from });
      case "gap":
        return $t("trace_sys_gap");
      default:
        return fill($t("trace_sys_packed"), { from });
    }
  }

  // Am Ende mitlaufen, solange nicht hochgescrollt wurde.
  function gescrollt(): void {
    if (liste) unten = liste.scrollHeight - liste.scrollTop - liste.clientHeight < 40;
  }
  $effect(() => {
    void trace.blocks.length;
    void trace.blocks[trace.blocks.length - 1];
    if (unten) tick().then(() => liste && (liste.scrollTop = liste.scrollHeight));
  });
</script>

<div class="trace-wrap">
<div class="mon-head trace-head">
  <span class="trace-title">TRACE {trace.a} ↔ {trace.b}</span>
  <span class="sp"></span>
  <button
    type="button"
    class="icon-btn"
    data-testid="trace-style"
    title={$t(stil === "simple" ? "trace_style_to_messenger" : "trace_style_to_simple")}
    aria-label={$t(stil === "simple" ? "trace_style_to_messenger" : "trace_style_to_simple")}
    onclick={() => toggleTraceStyle(trace.id, stilGlobal)}
  >
    <Icon name={stil === "simple" ? "bubble" : "lines"} />
  </button>
</div>
<div class="trace-view term-scroll" class:simple={stil === "simple"} bind:this={liste} onscroll={gescrollt} data-trace-id={trace.id}>
  {#each trace.blocks as b, i (i)}
    {#if b.kind === "sys" && b.sys === "gap" && stil === "simple"}
      <div class="tl gap" data-gap title={$t("trace_sys_gap")}>…</div>
    {:else if b.kind === "sys"}
      <div class="e-sys" data-gap={b.sys === "gap" ? "" : undefined}><span>{sysText(b)}</span></div>
    {:else if stil === "simple"}
      <div class="tl" class:own={own(b)} class:peer={!own(b)}><span class="tm">{zeit(b.time_ms)}</span>  <span class="who">{b.from}</span>  {b.text.replace(/\n+$/, "")}</div>
    {:else}
      <div class="bub" class:own={own(b)} class:peer={!own(b)}>
        <div class="who">{b.from} · {zeit(b.time_ms)}</div>
        <div class="txt">{b.text.replace(/\n+$/, "")}</div>
      </div>
    {/if}
  {/each}
  {#if leer}
    <div class="e-sys"><span>{$t("trace_empty")}</span></div>
  {/if}
</div>
</div>

<style>
  .trace-wrap { display: grid; grid-template-rows: auto minmax(0, 1fr); min-height: 0; min-width: 0; }
  .trace-title { font-size: 12px; font-weight: 600; color: var(--muted); }
  .trace-view { flex: 1; min-height: 0; user-select: text; }
  .txt, .tl { white-space: pre-wrap; word-break: break-word; user-select: text; }
  .tl.own { color: var(--t-own); }
  .tl.peer { color: var(--t-peer); }
  .tl .tm, .tl .who { color: var(--t-sys); }
  .tl.gap { color: var(--t-sys); }
</style>
