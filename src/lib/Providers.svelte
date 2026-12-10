<script lang="ts">
  import * as api from "./api";
  import type { ModelCheck, RouterConfig } from "./api";

  let { config = $bindable(), hasKey = $bindable(), onchange, locked }:
    { config: RouterConfig; hasKey: Record<string, boolean>; onchange: () => void; locked: boolean } = $props();

  let keyInputs = $state<Record<string, string>>({});
  let msg = $state("");
  let newFb = $state<Record<string, string>>({});
  let checks = $state<Record<string, ModelCheck>>({});
  let recommendation = $state<string | null>(null);
  let verifying = $state(false);

  const aliases = $derived([...new Set(config.models.map((m) => m.model_name))]);

  async function saveKey(env: string) {
    const v = keyInputs[env];
    if (!v) return;
    try {
      hasKey[env] = await api.setApiKey(env, v);
      keyInputs[env] = "";
      msg = "";
    } catch (e) { msg = String(e); }
  }
  async function delKey(env: string) {
    try { hasKey[env] = await api.deleteApiKey(env); } catch (e) { msg = String(e); }
  }
  async function verifyModels() {
    verifying = true;
    msg = "";
    checks = {};
    recommendation = null;
    try {
      const snapshot = $state.snapshot(config) as RouterConfig;
      await api.saveConfig(snapshot);
      const result = await api.verifyModels(snapshot);
      checks = Object.fromEntries(result.models.map((check) => [check.id, check]));
      recommendation = result.recommended_model;
    } catch (e) {
      msg = String(e);
    } finally {
      verifying = false;
    }
  }
  function addModel() {
    config.models.push({
      id: crypto.randomUUID(), model_name: "code-gratuit", litellm_model: "provider/model",
      env_var: "NEW_API_KEY", rpm: 10, enabled: false,
    });
    onchange();
  }
  function removeModel(i: number) { config.models.splice(i, 1); onchange(); }

  function move(fi: number, ti: number, d: number) {
    const to = config.fallbacks[fi].to;
    const j = ti + d;
    if (j < 0 || j >= to.length) return;
    [to[ti], to[j]] = [to[j], to[ti]];
    onchange();
  }
  function rmTarget(fi: number, ti: number) {
    config.fallbacks[fi].to.splice(ti, 1);
    if (!config.fallbacks[fi].to.length) config.fallbacks.splice(fi, 1);
    onchange();
  }
  function addTarget(fi: number) {
    const t = newFb[config.fallbacks[fi].from];
    if (t && !config.fallbacks[fi].to.includes(t)) { config.fallbacks[fi].to.push(t); onchange(); }
  }
  function addFallback() {
    const from = aliases.find((a) => !config.fallbacks.some((f) => f.from === a));
    const to = aliases.find((a) => a !== from);
    if (from && to) { config.fallbacks.push({ from, to: [to] }); onchange(); }
  }
</script>

<section class="panel col">
  <div class="row"><h3>Fournisseurs</h3><span style="flex:1"></span><button onclick={verifyModels} disabled={verifying}>{verifying ? "Vérification…" : "Vérifier les modèles"}</button><button onclick={addModel} disabled={locked}>+ Ajouter</button></div>
  <div class="mute">La suggestion privilégie les modèles orientés code, puis les variantes récentes et puissantes. Elle ne modifie pas la configuration.</div>
  {#if msg}<div class="bad">{msg}</div>{/if}
  {#if recommendation}
    <div class="recommendation">Meilleure recommandation disponible pour la programmation : <code>{recommendation}</code></div>
  {/if}
  <div class="scroll">
    {#each config.models as m, i (m.id)}
      {@const check = checks[m.id]}
      <div class="item" class:off={!m.enabled}>
        <div class="row">
          <label class="row"><input type="checkbox" bind:checked={m.enabled} onchange={onchange} disabled={locked} />
            {m.enabled ? "Actif" : "Inactif"}</label>
          <input class="grow" bind:value={m.model_name} onchange={onchange} disabled={locked} title="Alias" />
          <span class="mute">rpm</span>
          <input type="number" min="1" bind:value={m.rpm} onchange={onchange} disabled={locked} />
          <button class="icon danger" onclick={() => removeModel(i)} disabled={locked} title="Supprimer">🗑</button>
        </div>
        <div class="row">
          <input class="grow" bind:value={m.litellm_model} onchange={onchange} disabled={locked} title="Modèle LiteLLM" />
          <input class="grow" bind:value={m.env_var} onchange={onchange} disabled={locked} title="Variable d'env" />
        </div>
        <div class="row">
          {#if hasKey[m.env_var]}<span class="ok">🔑 Clé enregistrée</span>{:else}<span class="mute">Aucune clé</span>{/if}
          <input class="grow" type="password" autocomplete="off" placeholder={hasKey[m.env_var] ? "Remplacer la clé…" : "Clé API…"}
            bind:value={keyInputs[m.env_var]} onkeydown={(e) => e.key === "Enter" && saveKey(m.env_var)} />
          <button onclick={() => saveKey(m.env_var)} disabled={!keyInputs[m.env_var]}>Enregistrer</button>
          {#if hasKey[m.env_var]}<button class="danger" onclick={() => delKey(m.env_var)}>Supprimer</button>{/if}
        </div>
        {#if check}
          <div class="validation" class:valid={check.valid === true} class:invalid={check.valid === false} class:unknown={check.valid === null}>
            <span>{check.valid === true ? "✓ Modèle disponible" : check.valid === false ? "✗ Vérification échouée" : "⚠ Non vérifié"}</span>
            <span>{check.message}</span>
          </div>
        {/if}
      </div>
    {/each}

    <div class="row"><h3>Fallbacks</h3><span style="flex:1"></span><button onclick={addFallback} disabled={locked}>+ Règle</button></div>
    {#each config.fallbacks as f, fi}
      <div class="item">
        <div class="row"><code>{f.from}</code> <span class="mute">→ essayer dans l'ordre :</span></div>
        {#each f.to as t, ti}
          <div class="row">
            <span class="mute">{ti + 1}.</span><code class="grow">{t}</code>
            <button class="icon" onclick={() => move(fi, ti, -1)} disabled={locked || ti === 0}>↑</button>
            <button class="icon" onclick={() => move(fi, ti, 1)} disabled={locked || ti === f.to.length - 1}>↓</button>
            <button class="icon danger" onclick={() => rmTarget(fi, ti)} disabled={locked}>×</button>
          </div>
        {/each}
        <div class="row">
          <select bind:value={newFb[f.from]} disabled={locked}>
            <option value="">+ alias…</option>
            {#each aliases.filter((a) => a !== f.from && !f.to.includes(a)) as a}<option value={a}>{a}</option>{/each}
          </select>
          <button onclick={() => addTarget(fi)} disabled={locked || !newFb[f.from]}>Ajouter</button>
        </div>
      </div>
    {/each}
  </div>
</section>

<style>
  .col { display: flex; flex-direction: column; gap: 8px; min-height: 0; }
  .scroll { overflow: auto; display: flex; flex-direction: column; gap: 8px; }
  h3 { margin: 0; font-size: 14px; }
  .item { border: 1px solid var(--line); border-radius: 6px; padding: 8px; display: flex; flex-direction: column; gap: 6px; }
  .off { opacity: .75; }
  .grow { flex: 1; min-width: 0; }
  .ok { color: var(--ok); white-space: nowrap; }
  .bad { color: var(--err); }
  .validation { display: flex; flex-wrap: wrap; gap: 8px; font-size: 12px; }
  .valid { color: var(--ok); }
  .invalid { color: var(--err); }
  .unknown { color: var(--warn); }
  .recommendation { padding: 8px; border: 1px solid var(--ok); border-radius: 6px; color: var(--ok); }
</style>
