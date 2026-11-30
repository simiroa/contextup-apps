<script lang="ts">
  // One row per subtitle: times and text to edit in place, with the review flags.
  import type { Strings } from './strings';
  import { clock, type Segment } from './types';

  let {
    segments,
    t,
    selected = $bindable(-1),
    playing = -1,
    matches = [],
    disabled = false,
    onedit,
    onseek,
  }: {
    segments: Segment[];
    t: Strings;
    selected?: number;
    playing?: number;
    matches?: number[];
    disabled?: boolean;
    onedit: (edit: { kind: 'text' | 'start' | 'end'; index: number; value: string }) => void;
    onseek: (seconds: number) => void;
  } = $props();

  let list = $state<HTMLElement | null>(null);
  const matched = $derived(new Set(matches));

  export function reveal(index: number) {
    list?.querySelector(`[data-index="${index}"]`)?.scrollIntoView({ block: 'nearest' });
  }

  /** Follow the playback, but never while a field is being edited. */
  $effect(() => {
    if (playing >= 0 && list && !list.contains(document.activeElement)) reveal(playing);
  });

  function pick(index: number, seek: boolean) {
    selected = index;
    if (seek) onseek(segments[index].start);
  }

  type Field = HTMLInputElement | HTMLTextAreaElement;
  type Kind = 'text' | 'start' | 'end';

  /** Send a changed field once; `data-value` stays what the document holds. */
  function commit(input: Field) {
    if (input.value === input.dataset.value || input.value === input.dataset.sent) return;
    input.dataset.sent = input.value;
    onedit({ kind: input.dataset.kind as Kind, index: Number(input.dataset.row), value: input.value });
  }

  /** Every changed field, whether or not it ever lost focus: an unfocused window sends no blur. */
  export function commitAll() {
    list?.querySelectorAll<Field>('[data-kind]').forEach(commit);
  }

  function onkey(event: KeyboardEvent) {
    if (event.key === 'Enter' && !event.shiftKey && !event.isComposing) {
      event.preventDefault();
      (event.currentTarget as HTMLElement).blur();
    }
  }

  /** Put an edited value back when the change was refused. */
  export function restore() {
    list?.querySelectorAll<Field>('[data-kind]').forEach((field) => {
      field.value = field.dataset.value ?? '';
      delete field.dataset.sent;
    });
  }
</script>

<div class="segments" bind:this={list}>
  <ul>
    {#each segments as segment, index (index)}
      <!-- Clicking anywhere in a row selects it; the fields inside are the keyboard way in. -->
      <!-- svelte-ignore a11y_click_events_have_key_events -->
      <!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
      <li data-index={index} class:selected={selected === index} class:playing={playing === index} class:match={matched.has(index)} onclick={() => (selected = index)}>
        <button class="number" title={clock(segment.start)} onclick={() => pick(index, true)}>{index + 1}</button>
        <div class="times">
          {#each [['start', segment.start], ['end', segment.end]] as [kind, value] (kind)}
            <input
              class="time"
              aria-label="{kind === 'start' ? t.start : t.end} {index + 1}"
              value={clock(value as number)}
              data-value={clock(value as number)}
              data-kind={kind}
              data-row={index}
              {disabled}
              onfocus={() => (selected = index)}
              onkeydown={onkey}
              onblur={(e) => commit(e.currentTarget)}
            />
          {/each}
        </div>
        <div class="body">
          <textarea
            rows="1"
            aria-label="{t.line} {index + 1}"
            value={segment.text}
            data-value={segment.text}
            data-kind="text"
            data-row={index}
            {disabled}
            onfocus={() => (selected = index)}
            onkeydown={onkey}
            onblur={(e) => commit(e.currentTarget)}
          ></textarea>
          {#if segment.review_flags.length}
            <div class="flags">
              {#each segment.review_flags as flag (flag)}
                <span class="flag">{t.flags[flag] ?? flag}</span>
              {/each}
            </div>
          {/if}
        </div>
      </li>
    {/each}
  </ul>
</div>

<style>
  .segments {
    height: 100%;
    overflow: auto;
  }
  ul {
    list-style: none;
    margin: 0;
    padding: 4px;
  }
  li {
    display: flex;
    align-items: flex-start;
    gap: var(--inline-gap);
    padding: 4px;
    border-radius: var(--radius-inner);
    border-left: 2px solid transparent;
    content-visibility: auto;
    contain-intrinsic-size: auto 60px;
  }
  li.selected {
    background: var(--selected-bg);
  }
  li.playing {
    border-left-color: var(--accent);
  }
  li.match textarea {
    border-color: var(--accent-fore);
    background: var(--accent-soft);
  }
  .number {
    width: 36px;
    flex: none;
    padding: 4px 0;
    border: 0;
    border-radius: var(--radius-inner);
    background: transparent;
    color: var(--text-muted);
    font-variant-numeric: tabular-nums;
    cursor: pointer;
  }
  .number:hover {
    background: var(--hover-bg);
    color: var(--text);
  }
  .times {
    display: flex;
    flex-direction: column;
    gap: 2px;
    flex: none;
  }
  input,
  textarea {
    background: var(--field-bg);
    border: 1px solid var(--border);
    border-radius: var(--radius-inner);
    color: var(--text);
  }
  input:focus,
  textarea:focus {
    outline: none;
    border-color: var(--accent);
  }
  .time {
    width: 100px;
    padding: 2px 6px;
    font-family: var(--font-mono);
    font-size: var(--text-caption);
  }
  .body {
    flex: 1;
    min-width: 0;
    display: flex;
    flex-direction: column;
    gap: 2px;
  }
  textarea {
    width: 100%;
    min-height: 44px;
    resize: vertical;
    field-sizing: content;
    padding: 4px 8px;
    line-height: 1.4;
  }
  .flags {
    display: flex;
    flex-wrap: wrap;
    gap: 4px;
  }
  .flag {
    padding: 0 8px;
    border-radius: var(--radius-badge);
    background: var(--warning-soft);
    color: var(--warning-fore);
    font-size: var(--text-caption);
  }
</style>
