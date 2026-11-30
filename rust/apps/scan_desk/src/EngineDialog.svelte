<script lang="ts">
  import { untrack } from 'svelte';
  import { invoke } from '@tauri-apps/api/core';
  import { Button, Modal } from '@contextup/web-shell';
  import { explain, type Strings } from './strings';
  import { preferred, type Engine, type Health, type Settings } from './types';

  let { t, settings, onclose, onsave }: {
    t: Strings;
    settings: Settings;
    onclose: () => void;
    onsave: (settings: Settings) => void;
  } = $props();

  const start = untrack(() => structuredClone($state.snapshot(settings)) as Settings);
  let engine = $state<Engine>(start.engine);
  let second = $state<Engine>(start.second ?? { kind: 'windows', model: '', url: '' });
  let compare = $state(start.second !== null);
  let health = $state<(Health | null)[]>([null, null]);

  async function check(which: 0 | 1) {
    const target = which === 0 ? engine : second;
    health[which] = null;
    const result = await invoke<Health>('engine_health', { engine: $state.snapshot(target) });
    health[which] = result;
    if (!result.models.includes(target.model)) target.model = preferred(result.models, target.kind);
  }

  function changed(which: 0 | 1) {
    const target = which === 0 ? engine : second;
    target.model = '';
    target.url = '';
    check(which);
  }

  untrack(() => {
    check(0);
    check(1);
  });

  const submit = () => onsave({ engine: $state.snapshot(engine), second: compare ? $state.snapshot(second) : null });
</script>

{#snippet form(target: Engine, which: 0 | 1)}
  <label>
    {t.engine}
    <select bind:value={target.kind} onchange={() => changed(which)}>
      <option value="ollama">{t.ollama}</option>
      <option value="openai">{t.openai}</option>
      <option value="ppocr">{t.ppocr}</option>
      <option value="windows">{t.windowsOcr}</option>
    </select>
  </label>
  {#if target.kind === 'ollama' || target.kind === 'openai'}
    <label>
      {t.address}
      <input class="field" bind:value={target.url} placeholder={target.kind === 'ollama' ? 'http://127.0.0.1:11434' : 'http://127.0.0.1:1234'} onchange={() => check(which)} />
    </label>
  {/if}
  <label>
    {target.kind === 'windows' || target.kind === 'ppocr' ? t.language : t.model}
    <select bind:value={target.model}>
      {#each health[which]?.models ?? [] as name (name)}<option value={name}>{name}</option>{/each}
    </select>
  </label>
  {#if health[which]?.problem}<p class="bad">{explain(t, health[which]?.problem)}</p>{/if}
  {#if target.kind === 'windows'}<p class="muted">{t.windowsLimit}</p>{/if}
  <div><Button label={t.recheck} onclick={() => check(which)} /></div>
{/snippet}

<Modal title={t.engineSettings} {onclose} closeLabel={t.close} width={520}>
  {@render form(engine, 0)}
  <label class="line"><input type="checkbox" bind:checked={compare} /> {t.secondEngine}</label>
  <p class="muted">{t.secondHint}</p>
  {#if compare}{@render form(second, 1)}{/if}
  {#snippet actions()}
    <Button label={t.cancel} onclick={onclose} />
    <Button label={t.save} role="primary" onclick={submit} />
  {/snippet}
</Modal>

<style>
  label {
    display: flex;
    flex-direction: column;
    gap: var(--label-gap);
  }
  label.line {
    flex-direction: row;
    align-items: center;
  }
  select {
    height: var(--control-height);
    padding: 0 8px;
    background: var(--field-bg);
    border: 1px solid var(--border);
    border-radius: var(--radius-field);
  }
  p {
    margin: 0;
  }
  .bad {
    color: var(--error-fore);
  }
</style>
