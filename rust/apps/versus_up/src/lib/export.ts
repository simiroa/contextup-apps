// "Export page" and "Open in browser": the page exactly as it is on screen, with the app's own
// styles and the pictures inline, as one file that runs no script.
import type { ExportPage } from './api';

function styles(): string {
  const rules: string[] = [];
  for (const sheet of Array.from(document.styleSheets)) {
    try {
      for (const rule of Array.from(sheet.cssRules)) rules.push(rule.cssText);
    } catch {
      // A sheet we may not read (none of ours).
    }
  }
  // The window never scrolls as a whole; a page in a browser must.
  rules.push(
    'html,body{height:auto;overflow:auto;user-select:text}',
    'body{padding:32px 20px}',
    '.export-root{max-width:1180px;margin:0 auto}',
    '.export-root button{cursor:default;pointer-events:none}',
  );
  return rules.join('\n');
}

/** Elements marked data-noexport (buttons and inputs) are left out. */
export function snapshot(page: HTMLElement, title: string, lang: string): ExportPage {
  const copy = page.cloneNode(true) as HTMLElement;
  copy.querySelectorAll('[data-noexport], script').forEach((el) => el.remove());
  return { title, lang, css: styles(), body: `<div class="export-root">${copy.outerHTML}</div>` };
}
