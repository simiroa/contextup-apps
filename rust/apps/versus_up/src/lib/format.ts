// Turning stored values into what the page shows.
import type { Label, ProductPageData, ServiceError, Spec, SpecValue, Template, Value, ComparisonPageData } from './api';
import type { Strings } from '../strings';

export function label(l: Label | null | undefined, t: Strings): string {
  if (!l) return '';
  if (typeof l === 'string') return l;
  return t.lang === 'ko' && l.ko ? l.ko : l.en;
}

export function optionLabel(spec: Spec, value: string, t: Strings): string {
  const found = spec.options?.find((o) => (typeof o === 'string' ? o : o.value) === value);
  if (!found) return value;
  return typeof found === 'string' ? found : label(found.label, t);
}

export const optionValue = (o: string | { value: string }) => (typeof o === 'string' ? o : o.value);

/** Units written after a number, by language. */
const UNITS: Record<string, [string, string]> = {
  in: [' in', '인치'],
  h: [' h', '시간'],
  min: [' min', '분'],
  x: ['×', '배'],
  stops: [' stops', '스톱'],
  shots: [' shots', '장'],
  '%': ['%', '%'],
};

/** The unit written beside an input. */
export const unitLabel = (unit: string, t: Strings) => (unit === '%' || unit === 'x' ? UNITS[unit][0] : (UNITS[unit]?.[t.lang === 'ko' ? 1 : 0].trim() ?? unit));

export function formatNumber(n: number, unit: string, t: Strings): string {
  // Stored values keep three decimals (unit conversion); two are enough to read.
  const text = (v: number) => v.toLocaleString('en-US', { maximumFractionDigits: 2 });
  if (unit === 'USD') return `$${text(n)}`;
  if (unit === 'GB' && n >= 1024) return `${text(n / 1024)} TB`;
  if (!unit) return text(n);
  const known = UNITS[unit];
  return known ? `${text(n)}${known[t.lang === 'ko' ? 1 : 0]}` : `${text(n)} ${unit}`;
}

export function formatValue(spec: Spec, value: Value | null | undefined, t: Strings): string {
  if (value === null || value === undefined) return '—';
  if (spec.type === 'number' && typeof value === 'number') return formatNumber(value, spec.unit ?? '', t);
  if (spec.type === 'bool') return value ? t.yes : t.no;
  if (spec.type === 'choice') return optionLabel(spec, String(value), t);
  return String(value);
}

/** What a spec row shows: the value, or what was typed when it could not be read. */
export function shown(spec: Spec, stored: SpecValue | undefined, t: Strings): string {
  if (stored && stored.value === null && stored.original) return `“${stored.original}”`;
  return formatValue(spec, stored?.value, t);
}

export const oneDecimal = (score: number | null | undefined) => (score === null || score === undefined ? '—' : score.toFixed(1));

export type Tone = 'none' | 'dim' | 'great' | 'good' | 'fair' | 'poor';

export function tone(score: number | null | undefined, incomplete = false): Tone {
  if (score === null || score === undefined) return 'none';
  if (incomplete) return 'dim';
  if (score >= 8) return 'great';
  if (score >= 6) return 'good';
  if (score >= 4) return 'fair';
  return 'poor';
}

export const spec = (template: Template, id: string) => template.specs.find((s) => s.id === id);

export function priceOf(template: Template, specs: Record<string, SpecValue>, t: Strings): string {
  const price = template.price_spec ? spec(template, template.price_spec) : undefined;
  const value = price ? specs[price.id]?.value : undefined;
  return price && value !== null && value !== undefined ? formatValue(price, value, t) : '';
}

/** The category name used inside sentences. An imported list is named after its project, not a kind of thing. */
export const categoryName = (template: Template, t: Strings) =>
  template.icon === 'imported' ? t.productWord : t.lang === 'ko' ? label(template.name, t) : label(template.name, t).toLowerCase();

export const usageText = (text: string, t: Strings) => (t.lang === 'ko' ? text : text.toLowerCase());

export function autoRemarkText(template: Template, specs: Record<string, SpecValue>, specId: string, score: number, pro: boolean, t: Strings): string {
  const s = spec(template, specId);
  if (!s) return specId;
  const head = s.type === 'bool' ? `${label(s.label, t)}: ${formatValue(s, specs[specId]?.value, t)}` : `${label(s.label, t)} ${formatValue(s, specs[specId]?.value, t)}`;
  if (s.type === 'bool') return head;
  const cat = categoryName(template, t);
  const why =
    template.icon === 'imported'
      ? pro ? t.nearTop : t.nearBottom
      : pro ? (score >= 9.5 ? t.proTop(cat) : score >= 8.5 ? t.proExcellent(cat) : t.proGood(cat)) : score <= 1 ? t.conBottom(cat) : t.conWeak(cat);
  return `${head}, ${why}`;
}

export function autoVerdict(page: ProductPageData, t: Strings): string {
  const ranked = page.usages.filter((u) => u.complete && u.score !== null).sort((a, b) => b.score! - a.score!);
  if (!ranked.length) return t.autoVerdictNone;
  const best = ranked[0];
  const worst = ranked[ranked.length - 1];
  if (ranked.length === 1 || best.score! - worst.score! < 0.05) return t.autoVerdictOne(label(best.label, t), oneDecimal(best.score));
  return t.autoVerdictBoth(label(best.label, t), oneDecimal(best.score), label(worst.label, t), oneDecimal(worst.score));
}

export function comparisonVerdict(page: ComparisonPageData, usageName: string, t: Strings): string {
  const { verdict, columns, template } = page;
  if (!columns.length) return t.vAdd;
  const name = (id: string) => columns.find((c) => c.id === id)?.name ?? id;
  const parts: string[] = [];
  const [top, second] = verdict.ranking;
  const usage = usageText(usageName, t);
  if (!top) {
    parts.push(t.vNone);
  } else if (verdict.tied > 1) {
    parts.push(t.vTie(usage, verdict.ranking.slice(0, verdict.tied).map((r) => name(r.product)).join(t.and), oneDecimal(top.score)));
  } else {
    parts.push(t.vTop(usage, name(top.product), oneDecimal(top.score)));
    if (second) {
      const edges = verdict.edges.map((id) => {
        const s = spec(template, id)!;
        const value = (product: string) => formatValue(s, columns.find((c) => c.id === product)?.specs[id]?.value, t);
        return t.vEdge(usageText(label(s.label, t), t), value(top.product), value(second.product));
      });
      parts.push(t.vBeats(name(second.product), oneDecimal(second.score), edges.join(t.and)));
    }
  }
  for (const missing of verdict.incomplete) {
    const labels = missing.missing.map((id) => usageText(label(spec(template, id)?.label, t), t));
    parts.push(t.vIncomplete(name(missing.product), labels.slice(0, 3).join(', ') + (labels.length > 3 ? '…' : '')));
  }
  return parts.join(' ');
}

export function errorText(e: unknown, t: Strings): string {
  const error = e as Partial<ServiceError>;
  if (error && typeof error.code === 'string') {
    const known = t.errors[error.code as keyof Strings['errors']];
    return known ? known(error.detail ?? '') : t.errors.other(`${error.code} ${error.detail ?? ''}`.trim());
  }
  return t.errors.other(String(e));
}

export function relativeTime(iso: string, t: Strings): string {
  const then = Date.parse(iso);
  if (Number.isNaN(then)) return '';
  const seconds = (then - Date.now()) / 1000;
  const format = new Intl.RelativeTimeFormat(t.lang, { numeric: 'auto' });
  const steps: [Intl.RelativeTimeFormatUnit, number][] = [['minute', 60], ['hour', 3600], ['day', 86400]];
  if (Math.abs(seconds) < 60) return format.format(0, 'minute');
  for (let i = steps.length - 1; i >= 0; i--) {
    const [unit, size] = steps[i];
    if (Math.abs(seconds) >= size) {
      if (unit === 'day' && Math.abs(seconds) > 30 * 86400) return new Date(then).toLocaleDateString(t.lang);
      return format.format(Math.round(seconds / size), unit);
    }
  }
  return '';
}
