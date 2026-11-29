// The shapes the library service sends (src-tauri/src/library).
import { invoke } from '@tauri-apps/api/core';

export type Label = string | { en: string; ko?: string };
export type Source = 'you' | 'capture' | 'ai';
export type SpecType = 'number' | 'bool' | 'choice' | 'text';
export type ChoiceOption = string | { value: string; label: Label };
export type Spec = { id: string; group: string; label: Label; type: SpecType; unit?: string; scale?: [number, number]; options?: ChoiceOption[]; better?: boolean };
export type Template = {
  id: string;
  name: Label;
  icon: string;
  price_spec?: string;
  my_specs?: string[];
  groups: { id: string; label: Label }[];
  specs: Spec[];
  usages: { id: string; label: Label; weights: Record<string, number> }[];
  builtin: boolean;
};
export type Value = string | number | boolean;
/** A price typed in won into a dollar spec; `value` is it in dollars at the current rate. */
export type Amount = { value: number; currency: Currency };
export type SpecValue = { value: Value | null; source: Source; confidence: number; original: string; amount?: Amount | null };
export type Remark = { text: string; source: Source };
export type Product = {
  id: string;
  name: string;
  template: string;
  image: string | null;
  specs: Record<string, SpecValue>;
  verdict: Remark | null;
  pros: Remark[];
  cons: Remark[];
  notes: string;
};
export type Comparison = { id: string; name: string; template: string; products: string[]; usage: string; my_weights: Record<string, number> };

export type ProductCard = {
  id: string;
  name: string;
  template: string;
  image: string | null;
  specs: Record<string, SpecValue>;
  keys: string[];
  known: number;
  total: number;
  sources: Partial<Record<Source, number>>;
};
export type ComparisonCard = {
  id: string;
  name: string;
  template: string;
  updated_at: string;
  products: string[];
  leader: { product: string; score: number } | null;
  usage: Label | null;
};
export type Home = { templates: Template[]; products: ProductCard[]; comparisons: ComparisonCard[]; problems: string[] };

export type UsageResult = { score: number | null; have: number; count: number; complete: boolean; missing: string[] };
export type ProductPageData = {
  product: Product;
  template: Template;
  image: string | null;
  scores: Record<string, number>;
  usages: (UsageResult & { id: string; label: Label })[];
  remarks: { pros: { spec: string; score: number }[]; cons: { spec: string; score: number }[]; unknown: string[] };
};
export type Column = { id: string; name: string; image: string | null; specs: Record<string, SpecValue>; result: UsageResult; rank: number | null };
export type ComparisonPageData = {
  comparison: Comparison;
  template: Template;
  usage: string;
  weights: Record<string, number>;
  my_specs: string[];
  columns: Column[];
  rows: { spec: string; cells: { score: number | null; win: boolean }[]; same: boolean; counted: boolean }[];
  verdict: { ranking: { product: string; score: number }[]; tied: number; edges: string[]; incomplete: { product: string; missing: string[] }[] };
  addable: { id: string; name: string }[];
};

export type Currency = 'USD' | 'KRW';
export type Settings = { output_dir: string; currency: Currency | null; krw_per_usd: number };
/** The rates the service accepts (units::KRW_PER_USD_RANGE). */
export const RATE_RANGE: [number, number] = [100, 10000];
export type VisionModel = { name: string; size: number };
export type Reading = {
  spec: string;
  quote: string;
  input: string;
  value: Value | null;
  amount: Amount | null;
  error: ServiceError | null;
  warning: 'unit_assumed' | 'not_in_quote' | 'differs' | null;
  confidence: number;
};
export type Capture = { readings: Reading[]; image: string; model: string; seconds: number };
export type Accepted = { spec: string; input: string; quote: string; confidence: number; expected: SpecValue | null };
export type AppInfo = { version: string; lang: string | null; manual: string; downloads_dir: string; settings: Settings; old_projects: number; open: string | null };
export type ServiceError = { code: string; detail: string };
export type ExportPage = { title: string; lang: string; css: string; body: string };

export const api = {
  appInfo: () => invoke<AppInfo>('app_info'),
  home: () => invoke<Home>('home'),
  productPage: (id: string) => invoke<ProductPageData>('product_page', { id }),
  comparisonPage: (id: string) => invoke<ComparisonPageData>('comparison_page', { id }),
  createProduct: (template: string, name: string) => invoke<Product>('create_product', { template, name }),
  renameProduct: (id: string, name: string) => invoke<Product>('rename_product', { id, name }),
  setSpec: (id: string, spec: string, input: string) => invoke<Product>('set_spec', { id, spec, input }),
  captureModels: () => invoke<{ models: VisionModel[]; chosen: string | null }>('capture_models'),
  captureRead: (id: string, path: string, model: string) => invoke<Capture>('capture_read', { id, path, model }),
  captureCancel: () => invoke<void>('capture_cancel'),
  captureApply: (id: string, accepted: Accepted[]) => invoke<Product>('capture_apply', { id, accepted }),
  setNotes: (id: string, notes: string) => invoke<Product>('set_notes', { id, notes }),
  setVerdict: (id: string, text: string) => invoke<Product>('set_verdict', { id, text }),
  addRemark: (id: string, kind: 'pro' | 'con', text: string) => invoke<Product>('add_remark', { id, kind, text }),
  removeRemark: (id: string, kind: 'pro' | 'con', index: number, text: string) => invoke<Product>('remove_remark', { id, kind, index, text }),
  setImage: (id: string, path: string) => invoke<Product>('set_image', { id, path }),
  removeImage: (id: string) => invoke<Product>('remove_image', { id }),
  deleteProduct: (id: string) => invoke<void>('delete_product', { id }),
  createComparison: (template: string, name: string, products: string[]) => invoke<Comparison>('create_comparison', { template, name, products }),
  updateComparison: (id: string, patch: Partial<Pick<Comparison, 'name' | 'products' | 'usage' | 'my_weights'>>) =>
    invoke<Comparison>('update_comparison', { id, patch }),
  deleteComparison: (id: string) => invoke<void>('delete_comparison', { id }),
  importOldProjects: () => invoke<{ projects: number; products: number; failed: string[] }>('import_old_projects'),
  dismissImport: () => invoke<void>('dismiss_import'),
  saveSettings: (settings: Settings) => invoke<void>('save_settings', { settings }),
  exportPage: (name: string, page: ExportPage, dir: string) => invoke<string>('export_page', { name, page, dir }),
  openInBrowser: (name: string, page: ExportPage) => invoke<void>('open_in_browser', { name, page }),
  revealFolder: (path: string) => invoke<void>('reveal_folder', { path }),
  revealTemplates: () => invoke<void>('reveal_templates'),
};
