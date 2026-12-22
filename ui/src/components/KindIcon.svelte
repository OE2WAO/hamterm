<script lang="ts">
  // Symbol je Stationstyp (User/Mailbox/Digi); unbekannte Stationen zeigen das User-Symbol.
  import Icon from "./Icon.svelte";
  import { infoFor } from "../lib/stationCache";
  import { KIND_ICON } from "../lib/stationKind";
  import type { StationKind } from "../lib/api";

  let { call, small = false }: { call: string; small?: boolean } = $props();

  let kind: StationKind = $state("User");

  $effect(() => {
    return infoFor(call).subscribe((i) => (kind = i?.station?.kind ?? "User"));
  });
</script>

<span class="kind-ic" data-kind={kind}><Icon name={KIND_ICON[kind]} {small} /></span>
