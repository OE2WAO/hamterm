<script lang="ts">
  import TransferBarItem from "./TransferBarItem.svelte";
  import { transfers, transfersAlt } from "../lib/stores";
  import type { SessionId } from "../lib/api";

  let { id }: { id: SessionId } = $props();

  let erste = $derived($transfers[id]);
  let zweite = $derived($transfersAlt[id]);
</script>

<!-- Jede laufende Leiste hat ihr eigenes „Abbrechen“ (nur diese Richtung). -->
{#if erste}<TransferBarItem {id} />{/if}
{#if zweite}<TransferBarItem {id} alt />{/if}
