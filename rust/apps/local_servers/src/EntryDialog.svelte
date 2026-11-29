<script lang="ts">
  // Add, pin or edit a pinned entry.
  import { invoke } from '@tauri-apps/api/core';
  import { open as openDialog } from '@tauri-apps/plugin-dialog';
  import { Button, Field, Modal } from '@contextup/web-shell';
  import type { Strings } from './strings';
  import type { Entry, Message } from './types';

  let { t, title, entry, onsaved, onclose }: { t: Strings; title: string; entry: Entry; onsaved: () => void; onclose: () => void } = $props();

  // A draft: nothing changes until Save.
  // svelte-ignore state_referenced_locally
  let name = $state(entry.name);
  // svelte-ignore state_referenced_locally
  let command = $state(entry.command);
  // svelte-ignore state_referenced_locally
  let cwd = $state(entry.cwd);
  // svelte-ignore state_referenced_locally
  let port = $state(entry.port ? String(entry.port) : '');
  // svelte-ignore state_referenced_locally
  let match = $state(entry.match.join('; '));
  let error = $state('');
  let saving = $state(false);

  async function browse() {
    const picked = await openDialog({ directory: true, defaultPath: cwd || undefined, title: t.folder });
    if (typeof picked === 'string' && picked) cwd = picked;
  }

  // Enter in a field saves; not while an input method (Hangul) is still composing.
  function enter(event: KeyboardEvent) {
    if (event.key === 'Enter' && !event.isComposing && event.target instanceof HTMLInputElement) {
      event.preventDefault();
      save();
    }
  }

  async function save() {
    if (saving) return;
    saving = true;
    const number = Math.trunc(Number(port));
    const draft: Entry = {
      ...entry,
      name,
      command,
      cwd,
      port: Number.isFinite(number) && number > 0 && number <= 65535 ? number : 0,
      match: match.split(';').map((s) => s.trim()).filter(Boolean),
    };
    try {
      await invoke('save_entry', { entry: draft });
      onsaved();
    } catch (e) {
      error = t.message(e as Message);
    } finally {
      saving = false;
    }
  }
</script>

<Modal {title} {onclose} width={600} closeLabel={t.close}>
  <div class="form" role="presentation" onkeydown={enter}>
    <Field label={t.name}>
      <input class="field" bind:value={name} data-autofocus />
    </Field>
    <div>
      <Field label={t.command}>
        <input class="field mono" bind:value={command} placeholder={t.commandPlaceholder} spellcheck="false" />
      </Field>
      <p class="hint">{t.commandHint}</p>
    </div>
    <Field label={t.folder}>
      <div class="inline">
        <input class="field" bind:value={cwd} spellcheck="false" aria-label={t.folder} />
        <Button label={t.browse} onclick={browse} />
      </div>
    </Field>
    <Field label={t.port}>
      <input class="field port" inputmode="numeric" pattern="[0-9]*" maxlength="5" bind:value={port} placeholder={t.anyPort} />
    </Field>
    <div>
      <Field label={t.match}>
        <input class="field" bind:value={match} placeholder={t.matchPlaceholder} spellcheck="false" />
      </Field>
      <p class="hint">{t.matchHint}</p>
    </div>
    {#if error}<p class="error" role="alert">{error}</p>{/if}
  </div>

  {#snippet actions()}
    <Button role="ghost" label={t.cancel} onclick={onclose} />
    <Button role="primary" label={t.save} disabled={saving} onclick={save} />
  {/snippet}
</Modal>

<style>
  .form {
    display: flex;
    flex-direction: column;
    gap: var(--row-gap);
  }
  .inline {
    display: flex;
    gap: var(--inline-gap);
  }
  .mono {
    font-family: var(--font-mono);
    font-size: var(--text-label);
  }
  .port {
    max-width: 140px;
  }
  .hint {
    margin: var(--label-gap) 0 0;
    color: var(--text-muted);
    font-size: var(--text-label);
  }
  .error {
    margin: 0;
    color: var(--error-fore);
  }
</style>
