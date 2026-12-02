<script lang="ts">
  // Photoshop-like layer list, top layer first: a checkbox per layer, a group checkbox for
  // everything inside it, and a click on the name to preview only that item.
  import type { TreeNode } from './types';
  import type { Strings } from './strings';

  let {
    nodes,
    checked,
    collapsed,
    focus,
    disabled = false,
    t,
    oncheck,
    oncollapse,
    onfocus,
  }: {
    nodes: TreeNode[];
    checked: Set<number>;
    collapsed: Set<number>;
    focus: number | null;
    disabled?: boolean;
    t: Strings;
    oncheck: (ids: number[], on: boolean) => void;
    oncollapse: (id: number) => void;
    onfocus: (id: number | null) => void;
  } = $props();

  /** The exportable layers a node stands for. */
  function leaves(node: TreeNode): number[] {
    if (node.kind !== 'group') return node.enabled ? [node.id] : [];
    return node.children.flatMap(leaves);
  }

  function indeterminate(box: HTMLInputElement, value: boolean) {
    box.indeterminate = value;
    return { update: (next: boolean) => (box.indeterminate = next) };
  }
</script>

{#snippet row(node: TreeNode, depth: number)}
  {@const ids = leaves(node)}
  {@const on = ids.filter((id) => checked.has(id)).length}
  <li role="treeitem" aria-selected={focus === node.id} aria-expanded={node.kind === 'group' ? !collapsed.has(node.id) : undefined}>
    <div class="row" class:focused={focus === node.id} class:dim={!node.visible} style:padding-left="{depth * 14 + 2}px">
      {#if node.kind === 'group'}
        <button class="twist" aria-label={collapsed.has(node.id) ? t.expand : t.collapse} onclick={() => oncollapse(node.id)}>
          <svg width="10" height="10" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="3" class:closed={collapsed.has(node.id)}><path d="m6 9 6 6 6-6" /></svg>
        </button>
      {:else}
        <span class="twist">{#if node.clipping}<span class="clip" title={t.clipped}>↳</span>{/if}</span>
      {/if}
      <input
        type="checkbox"
        data-layer={node.id}
        aria-label={node.name}
        disabled={disabled || !node.enabled}
        checked={ids.length > 0 && on === ids.length}
        use:indeterminate={on > 0 && on < ids.length}
        onchange={(e) => oncheck(ids, e.currentTarget.checked)}
      />
      <button class="name" title="{node.name} — {t.showOnly}" disabled={!node.enabled} onclick={() => onfocus(focus === node.id ? null : node.id)}>
        <span class="text" class:group={node.kind === 'group'}>{node.name}</span>
        {#if t.kind[node.kind]}<span class="tag">{t.kind[node.kind]}</span>{/if}
        {#if !node.visible}<span class="eye" title={t.hiddenLayer}>
            <svg width="13" height="13" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round"><path d="M2 2l20 20M6.7 6.7C4 8.4 2 12 2 12s3.6 7 10 7c1.9 0 3.6-.6 5-1.4M10 5.1A9.5 9.5 0 0 1 12 5c6.4 0 10 7 10 7a17 17 0 0 1-2.2 3.1" /></svg>
          </span>{/if}
      </button>
    </div>
    {#if node.kind === 'group' && !collapsed.has(node.id) && node.children.length}
      <ul role="group">
        {#each node.children as child (child.id)}{@render row(child, depth + 1)}{/each}
      </ul>
    {/if}
  </li>
{/snippet}

<ul class="tree" role="tree">
  {#each nodes as node (node.id)}{@render row(node, 0)}{/each}
</ul>

<style>
  ul {
    list-style: none;
    margin: 0;
    padding: 0;
  }
  .row {
    display: flex;
    align-items: center;
    gap: 4px;
    min-height: 26px;
    padding-right: 4px;
    border-radius: var(--radius-inner);
  }
  .row:hover {
    background: var(--hover-bg);
  }
  .focused,
  .focused:hover {
    background: var(--selected-bg);
  }
  .twist {
    width: 16px;
    flex: none;
    display: inline-flex;
    justify-content: center;
    align-items: center;
    border: 0;
    padding: 0;
    background: transparent;
    color: var(--text-muted);
  }
  button.twist {
    cursor: pointer;
    height: 20px;
  }
  .closed {
    transform: rotate(-90deg);
  }
  .clip {
    font-size: var(--text-label);
  }
  input {
    margin: 0;
    width: 14px;
    height: 14px;
    flex: none;
    accent-color: var(--accent);
  }
  .name {
    flex: 1;
    min-width: 0;
    display: flex;
    align-items: center;
    gap: 6px;
    border: 0;
    padding: 0 2px;
    height: 26px;
    background: transparent;
    text-align: left;
    cursor: pointer;
  }
  .name:disabled {
    cursor: default;
    color: var(--text-tertiary);
  }
  .text {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .group {
    font-weight: 600;
  }
  .tag {
    flex: none;
    font-size: var(--text-caption);
    color: var(--text-muted);
    border: 1px solid var(--border);
    border-radius: var(--radius-badge);
    padding: 0 6px;
  }
  .eye {
    margin-left: auto;
    flex: none;
    display: inline-flex;
    color: var(--text-muted);
  }
  .dim .text {
    color: var(--text-muted);
  }
</style>
