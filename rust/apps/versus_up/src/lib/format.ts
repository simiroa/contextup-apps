// Turning stored values into what the page shows.
import type { Amount, Currency, Label, ProductPageData, ServiceError, Spec, SpecValue, Template, Value, ComparisonPageData } from './api';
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

/** Price specs are stored in dollars, the unit of every template price scale. */
export const isPrice = (spec: Spec) => spec.type === 'number' && spec.unit === 'USD';

/** The unit written beside an input. A price field reads a bare number in the chosen currency. */
export function unitLabel(spec: Spec, t: Strings): string {
  const unit = spec.unit ?? '';
  if (isPrice(spec)) return t.money.currency === 'KRW' ? t.wonUnit : 'USD';
  return unit === '%' || unit === 'x' ? UNITS[unit][0] : (UNITS[unit]?.[t.lang === 'ko' ? 1 : 0].trim() ?? unit);
}

const plain = (v: number, digits = 2) => v.toLocaleString('en-US', { maximumFractionDigits: digits });

export function formatNumber(n: number, unit: string, t: Strings): string {
  // Stored values keep three decimals (unit conversion); two are enough to read.
  if (unit === 'GB' && n >= 1024) return `${plain(n / 1024)} TB`;
  if (!unit) return plain(n);
  const known = UNITS[unit];
  return known ? `${plain(n)}${known[t.lang === 'ko' ? 1 : 0]}` : `${plain(n)} ${unit}`;
}

/** An amount in its currency; a converted one is an estimate, rounded and marked ≈ unless the
 * sentence around it already says so. */
function money(n: number, currency: Currency, t: Strings, converted: boolean, marked = converted): string {
  const mark = marked ? '≈' : '';
  if (currency === 'KRW') {
    const won = plain(converted ? Number(n.toPrecision(4)) : n, 0);
    return t.lang === 'ko' ? `${mark}${won}원` : `${mark}₩${won}`;
  }
  return `${mark}$${plain(converted ? Math.round(n) : n)}`;
}

/** A price in the chosen currency: as typed when it was typed in that currency, else converted. */
export function formatPrice(dollars: number, amount: Amount | null | undefined, t: Strings): string {
  const { currency, rate } = t.money;
  if (amount && amount.currency === currency) return money(amount.value, currency, t, false);
  if (currency === 'KRW') return money(dollars * rate, 'KRW', t, true);
  return money(dollars, 'USD', t, !!amount);
}

/** For the note under a price input: what was typed, read in its own currency, then the other. */
export function priceReading(stored: SpecValue, t: Strings): [string, string] | null {
  if (typeof stored.value !== 'number') return null;
  const { currency, rate } = t.money;
  // Dollars typed and shown in dollars: nothing to explain.
  if (!stored.amount && currency === 'USD') return null;
  // t.priceRead puts the ≈ between the two.
  if (stored.amount?.currency === 'KRW') return [money(stored.amount.value, 'KRW', t, false), money(stored.value, 'USD', t, true, false)];
  return [money(stored.value, 'USD', t, false), money(stored.value * rate, 'KRW', t, true, false)];
}

/** What a price input starts from, with its currency written out so saving it again never
 * changes what it means. */
export function priceDraft(stored: SpecValue): string {
  if (stored.amount?.currency === 'KRW') return `${stored.amount.value}원`;
  return `$${stored.value}`;
}

export function formatValue(spec: Spec, value: Value | null | undefined, t: Strings, amount?: Amount | null): string {
  if (value === null || value === undefined) return '—';
  if (isPrice(spec) && typeof value === 'number') return formatPrice(value, amount, t);
  if (spec.type === 'number' && typeof value === 'number') return formatNumber(value, spec.unit ?? '', t);
  if (spec.type === 'bool') return value ? t.yes : t.no;
  if (spec.type === 'choice') return optionLabel(spec, String(value), t);
  return String(value);
}

/** A stored spec as the page shows it. */
export const formatStored = (spec: Spec, stored: SpecValue | undefined, t: Strings) => formatValue(spec, stored?.value, t, stored?.amount);

/** What a spec row shows: the value, or what was typed when it could not be read. */
export function shown(spec: Spec, stored: SpecValue | undefined, t: Strings): string {
  if (stored && stored.value === null && stored.original) return `“${stored.original}”`;
  return formatStored(spec, stored, t);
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
  return price && value !== null && value !== undefined ? formatStored(price, specs[price.id], t) : '';
}

/** The category name used inside sentences. An imported list is named after its project, not a kind of thing. */
export const categoryName = (template: Template, t: Strings) =>
  template.icon === 'imported' ? t.productWord : t.lang === 'ko' ? label(template.name, t) : label(template.name, t).toLowerCase();

export const usageText = (text: string, t: Strings) => (t.lang === 'ko' ? text : text.toLowerCase());

export function autoRemarkText(template: Template, specs: Record<string, SpecValue>, specId: string, score: number, pro: boolean, t: Strings): string {
  const s = spec(template, specId);
  if (!s) return specId;
  const head = s.type === 'bool' ? `${label(s.label, t)}: ${formatStored(s, specs[specId], t)}` : `${label(s.label, t)} ${formatStored(s, specs[specId], t)}`;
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
        const value = (product: string) => formatStored(s, columns.find((c) => c.id === product)?.specs[id], t);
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
