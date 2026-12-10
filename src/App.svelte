<script lang="ts">
  import { onMount } from "svelte";
  import * as api from "./lib/api";
  import type { Observation, RouterConfig, Status } from "./lib/api";
  import Header from "./lib/Header.svelte";
  import Providers from "./lib/Providers.svelte";
  import Logs from "./lib/Logs.svelte";

  let config = $state<RouterConfig | null>(null);
  let hasKey = $state<Record<string, boolean>>({});
  let status = $state<Status>("stopped");
  let logs = $state<string[]>([]);
  let error = $state("");
  let busy = $state(false);
  let latest = $state<Observation | null>(null);
  let quotas = $state<Record<string, Record<string, string>>>({});
  let notice = $state("");

  const errorMessages: Record<string, string> = {
    quota: "Quota ou limite de débit atteint. LiteLLM peut réessayer ou basculer.",
    credentials: "Clé API refusée ou accès au modèle non autorisé.",
    reasoning: "Cerebras refuse le raisonnement présent dans l’historique. Démarrez une nouvelle conversation.",
    request: "Le fournisseur a refusé la requête. Consultez les logs pour le détail.",
    provider: "Le fournisseur rencontre une erreur. LiteLLM peut réessayer ou basculer.",
    timeout: "Le fournisseur ne répond pas à temps.",
    connection: "Connexion au fournisseur impossible.",
    unknown: "Échec de l’appel au fournisseur. Consultez les logs pour le détail.",
  };

  function observe(o: Observation) {
    if (!o.model) return;
    latest = o;
    if (o.quota && Object.keys(o.quota).length) quotas[o.model] = o.quota;
    if (o.event === "failure") notice = `${o.model} : ${errorMessages[o.kind ?? "unknown"] ?? errorMessages.unknown}`;
    if (o.event === "success") notice = "";
  }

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
      un.push(await api.onObservation(observe));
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
        latest = null;
        quotas = {};
        notice = "";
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
    <div class="panel activity">
      <div><strong>Dernier événement de modèle :</strong>
        {#if latest}
          <code>{latest.model}</code>
          <span class="mute">{latest.event === "attempt" ? "appel en cours" : latest.event === "success" ? "réponse reçue" : "échec de la tentative"}</span>
        {:else}<span class="mute">aucun appel observé</span>{/if}
      </div>
      {#if notice}<div class="notice">{notice}</div>{/if}
      <details>
        <summary>Quotas communiqués par les fournisseurs</summary>
        <div class="mute">Dernières valeurs reçues pendant cette session ; les limites non communiquées sont inconnues. Elles peuvent évoluer hors de KeyCycle.</div>
        {#each Object.entries(quotas) as [model, headers]}
          <div><code>{model}</code> : {Object.entries(headers).map(([name, value]) => `${name} = ${value}`).join(" · ")}</div>
        {:else}<div class="mute">Aucune information de quota reçue.</div>{/each}
      </details>
    </div>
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
  .activity { display: flex; flex-direction: column; gap: 5px; }
  .notice { color: var(--warn); }
  @media (max-width: 900px) { .grid { grid-template-columns: 1fr; grid-template-rows: 1fr 1fr; } }
</style>
