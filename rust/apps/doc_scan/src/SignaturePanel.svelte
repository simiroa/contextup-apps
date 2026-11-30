<script lang="ts">
  import { Button, Field, Select } from '@contextup/web-shell';
  import ToolIcon from './ToolIcon.svelte';
  import type { Strings } from './strings';

  type Blend = 'multiply' | 'darken' | 'normal';

  let {
    t,
    name,
    blend,
    opacity,
    onload,
    onremove,
    onblend,
    onopacity,
    onopacitydone,
    onreset,
  }: {
    t: Strings;
    /** File name of the loaded signature, empty when there is none. */
    name: string;
    blend: Blend;
    opacity: number;
    onload: () => void;
    onremove: () => void;
    onblend: (blend: Blend) => void;
    /** While the slider moves. */
    onopacity: (opacity: number) => void;
    /** When it is let go. */
    onopacitydone: () => void;
    onreset: () => void;
  } = $props();

  const blends = $derived<{ key: Blend; label: string }[]>([
    { key: 'multiply', label: t.blendMultiply },
    { key: 'darken', label: t.blendDarken },
    { key: 'normal', label: t.blendNormal },
  ]);
</script>

<aside aria-label={t.signature}>
  <h2>{t.signature}</h2>
  <div class="source">
    <Button onclick={onload}><ToolIcon name="upload" />{t.loadSignature}</Button>
    {#if name}
      <div class="file">
        <span title={name}>{name}</span>
        <button title={t.removeSignature} aria-label={t.removeSignature} onclick={onremove}><ToolIcon name="trash" /></button>
      </div>
      <div class="muted hint">{t.signatureHint}</div>
    {:else}
      <div class="muted hint">{t.noSignature}</div>
    {/if}
  </div>
  <hr />
  <Field label={t.blend}>
    <Select
      options={blends.map((b) => b.label)}
      value={blends.find((b) => b.key === blend)?.label ?? ''}
      onchange={(label) => onblend(blends.find((b) => b.label === label)?.key ?? 'multiply')}
    />
  </Field>
  <label class="opacity">
    <span class="head"><span>{t.opacity}</span><span class="value">{Math.round(opacity)}%</span></span>
    <input type="range" min="0" max="100" step="1" list="opacity-ticks" value={opacity}
      oninput={(e) => onopacity(Number(e.currentTarget.value))} onchange={onopacitydone} />
    <datalist id="opacity-ticks">
      {#each [0, 25, 50, 75, 100] as tick}<option value={tick}></option>{/each}
    </datalist>
  </label>
  <hr />
  <Button onclick={onreset}><ToolIcon name="refresh" />{t.resetPosition}</Button>
</aside>

<style>
  aside {
    width: 248px;
    flex: none;
    display: flex;
    flex-direction: column;
    gap: var(--row-gap);
    padding: var(--group-padding);
    background: var(--surface-bg);
    border-radius: var(--radius-panel);
    overflow: auto;
  }
  h2 {
    margin: 0;
    font-size: var(--text-strong);
  }
  .source {
    display: flex;
    flex-direction: column;
    gap: var(--label-gap);
  }
  .file {
    display: flex;
    align-items: center;
    gap: var(--inline-gap);
  }
  .file span {
    flex: 1;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .file button {
    width: var(--title-button);
    height: var(--title-button);
    display: inline-flex;
    align-items: center;
    justify-content: center;
    border: 0;
    border-radius: 6px;
    background: transparent;
    color: var(--text-secondary);
    cursor: pointer;
  }
  .file button:hover {
    background: var(--hover-bg);
    color: var(--text);
  }
  .hint {
    font-size: var(--text-label);
  }
  hr {
    width: 100%;
    height: 1px;
    margin: 0;
    border: 0;
    background: var(--divider);
    flex: none;
  }
  .opacity {
    display: flex;
    flex-direction: column;
    gap: var(--label-gap);
  }
  .head {
    display: flex;
    justify-content: space-between;
    font-size: var(--text-label);
    color: var(--text-secondary);
  }
  .value {
    color: var(--text);
  }
  input[type='range'] {
    width: 100%;
    margin: 0;
    accent-color: var(--accent);
  }
</style>
