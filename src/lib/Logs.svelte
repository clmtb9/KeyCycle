<script lang="ts">
  import { tick } from "svelte";
  let { logs, onclear }: { logs: string[]; onclear: () => void } = $props();
  let auto = $state(true);
  let onlyErr = $state(false);
  let copied = $state(false);
  let copyError = $state("");
  let box: HTMLDivElement;

  const RE = /429|RateLimit|cooldown|fallback|Error/i;
  const shown = $derived(onlyErr ? logs.filter((l) => RE.test(l)) : logs);

  async function copyLogs() {
    copyError = "";
    try {
      await navigator.clipboard.writeText(logs.join("\n"));
      copied = true;
      setTimeout(() => (copied = false), 1500);
    } catch (e) {
      copyError = String(e);
    }
  }

  $effect(() => {
    shown.length;
    if (auto) tick().then(() => box && (box.scrollTop = box.scrollHeight));
  });
</script>

<section class="panel col">
  <div class="row">
    <h3>Console</h3><span style="flex:1"></span>
    <label class="row"><input type="checkbox" bind:checked={auto} /> Auto-scroll</label>
    <label class="row"><input type="checkbox" bind:checked={onlyErr} /> Erreurs &amp; bascules uniquement</label>
    <button onclick={copyLogs} disabled={!logs.length}>{copied ? "✓ Logs copiés" : "Copier les logs"}</button>
    <button onclick={onclear}>Effacer</button>
  </div>
  {#if copyError}<div class="bad">{copyError}</div>{/if}
  <div class="log" bind:this={box}>
    {#each shown as l}<div class:hl={RE.test(l)}>{l}</div>{/each}
    {#if !shown.length}<span class="mute">Aucun log.</span>{/if}
  </div>
</section>

<style>
  .col { display: flex; flex-direction: column; gap: 8px; min-height: 0; }
  h3 { margin: 0; font-size: 14px; }
  .log { flex: 1; overflow: auto; background: #0c0e13; border-radius: 6px; padding: 8px; font: 12px/1.35 ui-monospace, monospace; white-space: pre-wrap; word-break: break-all; }
  .hl { color: var(--warn); }
  .bad { color: var(--err); }
</style>
