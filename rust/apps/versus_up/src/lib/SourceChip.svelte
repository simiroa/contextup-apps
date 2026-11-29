<script lang="ts">
  import type { SpecValue } from './api';
  import type { Strings } from '../strings';

  let { stored, t }: { stored: SpecValue | undefined; t: Strings } = $props();

  const missing = $derived(!stored || stored.value === null);
  const text = $derived.by(() => {
    if (missing || !stored) return t.missing;
    const name = t.sourceName[stored.source];
    return stored.source === 'you' ? name : `${name} ${Math.round(stored.confidence * 100)}%`;
  });
  const title = $derived.by(() => {
    if (!stored) return t.missing;
    if (stored.value === null) return t.unreadable(stored.original);
    return `${t.sourceText[stored.source]} · ${stored.source === 'you' ? t.typedAs(stored.original) : t.readAs(stored.original)}`;
  });
</script>

<span class="chip-source {missing ? 'missing' : stored?.source}" class:sure={!missing && (stored?.confidence ?? 0) >= 0.85} {title}>{text}</span>
