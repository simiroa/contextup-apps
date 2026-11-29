<script lang="ts">
  // The last lines of an entry's log, followed while the dialog is open.
  import { invoke } from '@tauri-apps/api/core';
  import { Button, Modal, Well } from '@contextup/web-shell';
  import type { Strings } from './strings';
  import type { Message } from './types';

  let { t, title, id, onclose, onerror }: { t: Strings; title: string; id: string; onclose: () => void; onerror: (why: string) => void } = $props();

  let text = $state('');
  let loaded = $state(false);
  let view = $state<HTMLElement | null>(null);
  /** Stay at the end unless the user scrolled up to read. */
  let follow = true;

  function scrolled(event: Event) {
    const el = event.currentTarget as HTMLElement;
    follow = el.scrollHeight - el.scrollTop - el.clientHeight < 24;
  }

  $effect(() => {
    let alive = true;
    const read = async () => {
      const next = await invoke<string>('read_log', { id });
      if (!alive) return;
      if (next !== text || !loaded) {
        text = next;
        loaded = true;
      }
    };
    read();
    const timer = setInterval(read, 1000);
    return () => {
      alive = false;
      clearInterval(timer);
    };
  });

  $effect(() => {
    void text;
    if (view && follow) view.scrollTop = view.scrollHeight;
  });
</script>

<Modal {title} {onclose} width={760} closeLabel={t.close}>
  <Well padded={false}>
    <pre bind:this={view} onscroll={scrolled}>{text || (loaded ? t.emptyLog : '')}</pre>
  </Well>

  {#snippet actions()}
    <Button label={t.openLogFile} onclick={() => invoke('open_log', { id }).catch((e) => onerror(t.message(e as Message)))} />
    <Button role="primary" label={t.close} onclick={onclose} />
  {/snippet}
</Modal>

<style>
  pre {
    margin: 0;
    padding: var(--group-padding);
    height: min(420px, 60vh);
    overflow: auto;
    white-space: pre-wrap;
    overflow-wrap: anywhere;
    user-select: text;
    font-family: var(--font-mono);
    font-size: var(--text-label);
    color: var(--text-secondary);
  }
</style>
