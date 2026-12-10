<script lang="ts">
  import { onMount } from "svelte";
  import * as api from "./lib/api";
  import type { RouterConfig, Status } from "./lib/api";
  import Header from "./lib/Header.svelte";
  import Providers from "./lib/Providers.svelte";
  import Logs from "./lib/Logs.svelte";

  let config = $state<RouterConfig | null>(null);
  let hasKey = $state<Record<string, boolean>>({});
  let status = $state<Status>("stopped");
  let logs = $state<string[]>([]);
  let error = $state("");
  let busy = $state(false);

  const MAX_LOGS = 2000;
  function pushLog(l: string) {
    logs.push(l);
    if (logs.length > MAX_LOGS) logs.splice(0, logs.length - MAX_LOGS);
  }

  onMount(() => {
    const un: Array<() => void> = [];
    (async () => {
      un.push(await api.onLog(pushLog));
      un.push(await api.onStatus((s) => (status = s)));
      const v = await api.getConfig();
      config = v.config;
      hasKey = v.has_key;
      status = v.status;
    })().catch((e) => (error = String(e)));
    return () => un.forEach((u) => u());
  });

  async function persist() {
    if (config) await api.saveConfig($state.snapshot(config) as RouterConfig).catch((e) => (error = String(e)));
  }

  async function toggle() {
    error = "";
    busy = true;
    try {
      if (status === "stopped" || status === "error") {
        await persist();
        await api.startProxy();
      } else {
        await api.stopProxy();
      }
    } catch (e) {
      error = String(e);
    } finally {
      busy = false;
    }
  }
</script>

<main>
  {#if config}
    <Header {status} port={config.port} {busy} ontoggle={toggle} />
    {#if error}<div class="err panel">{error} <button class="icon" onclick={() => (error = "")}>×</button></div>{/if}
    <div class="grid">
      <Providers bind:config bind:hasKey onchange={persist} locked={status === "starting" || status === "running"} />
      <Logs {logs} onclear={() => (logs = [])} />
    </div>
  {:else}
    <p class="mute" style="padding:16px">{error || "Chargement…"}</p>
  {/if}
</main>

<style>
  main { display: flex; flex-direction: column; height: 100%; padding: 12px; gap: 10px; }
  .grid { display: grid; grid-template-columns: 1fr 1fr; gap: 10px; flex: 1; min-height: 0; }
  .err { color: var(--err); border-color: var(--err); }
  @media (max-width: 900px) { .grid { grid-template-columns: 1fr; grid-template-rows: 1fr 1fr; } }
</style>
