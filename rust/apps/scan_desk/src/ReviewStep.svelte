<script lang="ts">
  // Looking at a page beside its text. Pages the app is unsure of are marked; a page without a
  // mark is not promised to be right.
  import { invoke } from '@tauri-apps/api/core';
  import { Button } from '@contextup/web-shell';
  import Picture from './Picture.svelte';
  import { marked, type Piece } from './diff';
  import { explain, type Strings } from './strings';
  import { needsCheck, type Page } from './types';

  let { t, page, pages, say, onselect }: {
    t: Strings;
    page: Page;
    pages: Page[];
    say: (message: string) => void;
    onselect: (id: number) => void;
  } = $props();

  let part = $state(0);
  let text = $state('');
  let loaded = $state('');
  let other = $state<Piece[] | null>(null);

  const key = $derived(page.status === 'done' ? `${page.id} ${page.revision} ${page.seconds} ${Math.min(part, page.parts.length - 1)}` : '');
  const flagText: Record<string, keyof Strings> = { no_corners: 'noCorners', maybe_two: 'maybeTwo', one_side: 'oneSide', looped: 'looped', truncated: 'truncated', empty: 'emptyText', differs: 'differs', unarranged: 'unarranged' };
  const flags = $derived([...new Set([...page.flags, ...(page.parts[part]?.flags ?? [])])].map((f) => String(t[flagText[f]] ?? f)));

  $effect(() => {
    void page.id;
    part = 0;
  });

  $effect(() => {
    if (!key) {
      text = loaded = '';
      other = null;
      return;
    }
    const [id, , , index] = key.split(' ').map(Number);
    let gone = false;
    invoke<{ text: string; other: string | null }>('page_text', { id, part: index })
      .then((r) => {
        if (gone) return;
        text = loaded = r.text;
        other = r.other === null ? null : marked(r.text, r.other);
      })
      .catch((e) => say(explain(t, e)));
    return () => (gone = true);
  });

  async function save() {
    if (text === loaded) return true;
    try {
      await invoke('save_text', { id: page.id, part, text });
      loaded = text;
      say(t.saved);
      return true;
    } catch (e) {
      say(explain(t, e));
      return false;
    }
  }

  async function checked() {
    if (!(await save())) return;
    await invoke('set_reviewed', { id: page.id });
    const next = pages.find((p) => p.id !== page.id && needsCheck(p) && p.id > page.id) ?? pages.find((p) => p.id !== page.id && needsCheck(p));
    if (next) onselect(next.id);
  }

  async function choose(index: number) {
    if (await save()) part = index;
  }
</script>

<div class="sheet">
  <Picture command="page_picture" args={{ id: page.id, corrected: true }} version={`${page.id} ${page.revision}`} />
</div>
<aside>
  {#if page.status !== 'done'}
    <div class="muted">{page.error ? explain(t, page.error) : t.noOutput}</div>
    {#if page.status === 'failed'}<Button label={t.rescan} onclick={() => invoke('rescan', { ids: [page.id] })} />{/if}
  {:else}
    <div class="row">
      <span class="muted grow">{t.editable} · {page.parts[part]?.file}</span>
      {#if page.parts.length > 1}
        {#each page.parts as _, i (i)}<Button label={t.side(i + 1)} role={part === i ? 'secondary' : 'ghost'} onclick={() => choose(i)} />{/each}
      {/if}
    </div>
    {#each flags as flag (flag)}<div class="flag">{flag}</div>{/each}
    <textarea bind:value={text} spellcheck="false" aria-label={t.editable}></textarea>
    {#if other}
      <div class="muted">{t.otherReading}</div>
      <div class="other">{#each other as piece, i (i)}{#if piece.differs}<mark>{piece.text}</mark>{:else}{piece.text}{/if}{/each}</div>
    {/if}
    <div class="muted small">{needsCheck(page) ? t.rescanNote : t.markNote}</div>
    <div class="row">
      <Button label={t.rescan} title={t.rescanNote} onclick={() => invoke('rescan', { ids: [page.id] })} />
      <span class="grow"></span>
      <Button label={t.saveText} disabled={text === loaded} onclick={save} />
      <Button label={t.reviewed} role="primary" onclick={checked} />
    </div>
  {/if}
</aside>

<style>
  .sheet {
    flex: 1;
    min-width: 0;
    padding: 14px;
    background: var(--inset-bg);
    border-radius: var(--radius-panel);
  }
  aside {
    width: 48%;
    min-width: 300px;
    min-height: 0;
    display: flex;
    flex-direction: column;
    gap: var(--label-gap);
  }
  .row {
    display: flex;
    align-items: center;
    gap: var(--inline-gap);
  }
  .grow {
    flex: 1;
    min-width: 0;
  }
  .small {
    font-size: var(--text-caption);
  }
  .flag {
    padding: 6px 10px;
    border-radius: var(--radius-inner);
    background: var(--warning-soft);
    color: var(--warning-fore);
  }
  textarea,
  .other {
    flex: 1;
    min-height: 80px;
    padding: var(--group-padding);
    background: var(--surface-bg);
    border: 1px solid var(--border);
    border-radius: var(--radius-panel);
    font-family: var(--font-mono);
    font-size: var(--text-body);
    line-height: 1.7;
  }
  textarea {
    resize: none;
  }
  .other {
    overflow: auto;
    white-space: pre-wrap;
    overflow-wrap: anywhere;
    user-select: text;
  }
  mark {
    background: var(--warning-soft);
    color: var(--warning-fore);
  }
</style>
