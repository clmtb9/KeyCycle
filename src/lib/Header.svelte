<script lang="ts">
  import type { Status } from "./api";
  import logo from "./keycycle-logo.png";
  let { status, port, busy, ontoggle }: { status: Status; port: number; busy: boolean; ontoggle: () => void } = $props();
  let copied = $state(false);
  const url = $derived(`http://localhost:${port}/v1`);
  const label: Record<Status, string> = { stopped: "Arrêté", starting: "Démarrage", running: "Actif", error: "Erreur" };

  async function copy() {
    await navigator.clipboard.writeText(url);
    copied = true;
    setTimeout(() => (copied = false), 1500);
  }
</script>

<header class="panel row">
  <img class="logo" src={logo} alt="" />
  <strong>KeyCycle V2</strong>
  <span class="badge {status}">● {label[status]}</span>
  <span class="mute">Port <code>{port}</code></span>
  <span style="flex:1"></span>
  <button onclick={copy}>{copied ? "✓ Copié" : `Copier ${url}`}</button>
  <button class="primary" disabled={busy || status === "starting"} onclick={ontoggle}>
    {status === "running" || status === "starting" ? "Arrêter" : "Démarrer"}
  </button>
</header>

<style>
  .logo { width: 36px; height: 36px; background: white; border-radius: 8px; }
  .badge { padding: 2px 10px; border-radius: 99px; font-weight: 600; border: 1px solid var(--line); }
  .stopped { color: var(--mute); }
  .starting { color: var(--warn); }
  .running { color: var(--ok); }
  .error { color: var(--err); }
</style>
