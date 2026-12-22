<script lang="ts">
  // APRS-Symbol aus der Symbolzeile (Listen, Detail, Optionen).
  import type { AprsSymbol } from "../../lib/api";
  import { symbolHtml } from "../../lib/aprs";

  let { sym, size = 20 }: { sym: AprsSymbol | null; size?: number } = $props();
</script>

<!-- symbolHtml erzeugt nur Zahlen und ein geprüftes Überlagerungszeichen [0-9A-Z]. -->
{@html symbolHtml(sym, size)}
