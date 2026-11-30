// End-to-end run of the packaged doc_scan.exe with a hub-like environment.
// Usage: node e2e.mjs <app dir (unzipped)> <work dir> <photo dir> ko|en <port>
import { execFileSync } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';
import { launch, sleep, stubNative } from './cdp.mjs';

const [appDir, work, photos, lang, port] = process.argv.slice(2);
const exe = path.join(appDir, 'doc_scan.exe');
const here = import.meta.dirname;
fs.rmSync(work, { recursive: true, force: true });
const data = path.join(work, 'data');
const input = path.join(work, '입력 폴더');
const shots = path.join(work, 'shots');
for (const d of [data, input, shots]) fs.mkdirSync(d, { recursive: true });

const T = lang === 'ko'
  ? { title: '문서 스캐너', export: 'PNG로 저장', edit: '편집', preview: '미리보기', reset: '모서리 초기화', gray: '흑백', sig: '서명', load: 'PNG 불러오기', remove: '서명 빼기', home: '위치 초기화', saved: '저장했습니다', folder: '폴더 열기', close: '닫기', notFound: '문서를 찾지 못했습니다', crossed: '모서리가 서로 엇갈렸습니다', onlyFirst: '파일 2개 중 첫 번째만 열었습니다', unsupported: 'PNG, JPEG, BMP, WebP 그림이 아닙니다', unreadable: '그림을 열지 못했습니다', empty: '이미지를 클릭해서 고르거나', fit: '맞춤', undo: '실행 취소', redo: '다시 실행', ccw: '왼쪽으로 회전 (Shift+R)', cw: '오른쪽으로 회전 (R)', multiply: '곱하기 (흰색은 투명)', darken: '어둡게', normal: '보통', zoomIn: '확대 (+)', zoomOut: '축소 (-)' }
  : { title: 'Document Scanner', export: 'Export PNG', edit: 'Edit', preview: 'Preview', reset: 'Reset corners', gray: 'Grayscale', sig: 'Signature', load: 'Load PNG', remove: 'Remove signature', home: 'Reset position', saved: 'Saved', folder: 'Open folder', close: 'Close', notFound: 'No page found', crossed: 'The corners cross each other', onlyFirst: 'Only the first of 2 files was opened', unsupported: 'That file is not a PNG, JPEG, BMP or WebP picture', unreadable: 'Could not open the picture', empty: 'Click or drop an image', fit: 'Fit', undo: 'Undo', redo: 'Redo', ccw: 'Rotate left (Shift+R)', cw: 'Rotate right (R)', multiply: 'Multiply (white → transparent)', darken: 'Darken', normal: 'Normal', zoomIn: 'Zoom in (+)', zoomOut: 'Zoom out (-)' };

const photo = path.join(input, '영수증 사진.jpg');
fs.copyFileSync(path.join(photos, '01_wood_desk.jpg'), photo);
const truth = JSON.parse(fs.readFileSync(path.join(photos, 'truth.json'), 'utf8'));
const phone = path.join(input, 'phone.jpg');
fs.copyFileSync(path.join(photos, '10_phone_12mp_exif6.jpg'), phone);
const desk = path.join(input, 'desk.jpg');
fs.copyFileSync(path.join(photos, '22_no_page.jpg'), desk);
const text = path.join(input, 'notes.txt');
fs.writeFileSync(text, 'not a picture');
const broken = path.join(input, 'broken.png');
fs.writeFileSync(broken, 'not a picture either');
const stamp = path.join(input, '서명.png');
execFileSync('python', ['-c', `
from PIL import Image, ImageDraw
im = Image.new('RGBA', (400, 160), (0, 0, 0, 0))
d = ImageDraw.Draw(im)
d.rectangle([0, 0, 399, 159], outline=(220, 20, 20, 255), width=18)
d.line([30, 120, 140, 40, 220, 120, 370, 40], fill=(220, 20, 20, 255), width=16)
im.save(r'${stamp.replaceAll("'", "\\'")}')
`]);

const env = { CTX_APP_DATA_DIR: data, CTX_APP_ROOT: appDir, CTX_LANG: lang, CTX_LOG_SINK: 'host-stderr-json-v1', CTX_OPERATION_ID: `e2e-${lang}`, CTX_APP_ID: 'doc_scan' };
const results = [];
const step = async (name, fn) => {
  try {
    await fn();
    results.push(['ok', name]);
  } catch (e) {
    results.push(['FAIL', `${name}: ${e.message}`]);
  }
};
const must = (value, what) => {
  if (!value) throw new Error(what);
};
const near = (a, b, tolerance, what) => must(Math.abs(a - b) <= tolerance, `${what}: ${a} is not within ${tolerance} of ${b}`);
const has = (t) => `document.body.innerText.includes(${JSON.stringify(t)})`;
const facts = (file) => JSON.parse(execFileSync('python', [path.join(here, 'check.py'), file], { encoding: 'utf8' }));

const app = await launch(exe, [photo], env, Number(port));
await stubNative(app);

const status = () => app.evaluate(`document.querySelector('footer .status').innerText`);
const zoom = () => app.evaluate(`document.querySelector('.zoom').innerText`);
const canvas = () => app.evaluate(`(() => { const r = document.querySelector('canvas').getBoundingClientRect(); return { x: r.left, y: r.top, w: r.width, h: r.height }; })()`);
const answer = (kind, value) => app.evaluate(`window.__answers[${JSON.stringify(kind)}] = ${JSON.stringify(value)}`);
const calls = () => app.evaluate(`window.__calls.splice(0)`);

/** Where the picture lies in the well (the same sums as Stage.svelte), at 100% zoom. */
async function box(width, height) {
  const c = await canvas();
  const fit = Math.min((c.w * 0.88) / width, (c.h * 0.88) / height);
  const w = width * fit;
  const h = height * fit;
  return { x: c.x + c.w / 2 - w / 2, y: c.y + c.h / 2 - h / 2, w, h };
}

/** Save through the (stubbed) dialog and return what was written. */
async function exportNow(name) {
  const target = name ? path.join(input, name) : null;
  await answer('save', target ?? 'default');
  await calls();
  await app.click(T.export);
  await app.waitFor(`document.querySelector('[role=dialog]')?.innerText.includes(${JSON.stringify(T.saved)})`, 'saved dialog', 20000);
  const made = await calls();
  const asked = made.find((c) => c.command === 'plugin:dialog|save');
  await app.click(T.close, '[role=dialog]');
  await app.waitFor(`!document.querySelector('[role=dialog]')`, 'dialog closed');
  const file = target ?? asked.body.options.defaultPath;
  return { file, asked: asked.body.options, ...facts(file) };
}

const page = truth['01_wood_desk.jpg'].corners;
const size = truth['01_wood_desk.jpg'].size;
const dist = (a, b) => Math.hypot(a[0] - b[0], a[1] - b[1]);
const pageW = Math.round(Math.max(dist(page[0], page[1]), dist(page[3], page[2])));
const pageH = Math.round(Math.max(dist(page[0], page[3]), dist(page[1], page[2])));
const norm = page.map(([x, y]) => [x / size[0], y / size[1]]);

let first;
await step('the file on the command line opens with its page found', async () => {
  await app.waitFor(`document.querySelector('footer .status').innerText.includes('영수증 사진.jpg')`, 'status', 20000);
  must((await status()).includes('1500 × 1600 px'), await status());
  must(!(await status()).includes(T.notFound), 'not found');
  await sleep(400);
  await app.shot(path.join(shots, 'edit.png'));
});

await step('export defaults to <stem>_scanned.png beside the source', async () => {
  first = await exportNow();
  must(first.file === path.join(input, '영수증 사진_scanned.png'), first.file);
  must(first.asked.filters[0].extensions[0] === 'png', JSON.stringify(first.asked));
  must(first.format === 'PNG' && first.mode === 'RGB', `${first.format} ${first.mode}`);
  near(first.size[0], pageW, 4, 'page width');
  near(first.size[1], pageH, 4, 'page height');
  // The corners of the page are paper, not the desk.
  must(first.corners.every(([r, g, b]) => r > 150 && g > 150 && b > 150), JSON.stringify(first.corners));
});

await step('the saved dialog opens the folder of the file', async () => {
  await answer('save', 'default');
  await app.click(T.export);
  await app.waitFor(`document.querySelector('[role=dialog]')?.innerText.includes(${JSON.stringify(T.saved)})`, 'saved dialog');
  await app.shot(path.join(shots, 'saved.png'));
  await calls();
  await app.click(T.folder, '[role=dialog]');
  await sleep(300);
  const made = await calls();
  must(made.length === 1 && made[0].command === 'reveal_folder' && made[0].body.path === input, JSON.stringify(made));
});

await step('dragging a corner changes the export; undo and redo restore it', async () => {
  const b = await box(size[0], size[1]);
  const tl = [b.x + norm[0][0] * b.w, b.y + norm[0][1] * b.h];
  await app.drag(tl, [tl[0] + 60, tl[1] + 90], 'left', () => app.shot(path.join(shots, 'loupe.png')));
  const moved = await exportNow('moved.png');
  must(moved.digest !== first.digest, 'the drag changed nothing');
  await app.key('KeyZ', { ctrl: true });
  const back = await exportNow('back.png');
  must(back.digest === first.digest, `undo gave another picture ${back.size}`);
  await app.key('KeyY', { ctrl: true });
  const again = await exportNow('again.png');
  must(again.digest === moved.digest, `redo gave another picture ${again.size}`);
  await app.click(T.reset);
  const reset = await exportNow('reset.png');
  must(reset.digest === first.digest, `reset gave another picture ${reset.size}`);
});

await step('crossed corners are pointed out and block preview and export', async () => {
  const b = await box(size[0], size[1]);
  const tl = [b.x + norm[0][0] * b.w, b.y + norm[0][1] * b.h];
  const br = [b.x + norm[2][0] * b.w, b.y + norm[2][1] * b.h];
  await app.drag(tl, [br[0] + 40, br[1] + 20]);
  must((await status()).includes(T.crossed), await status());
  must((await app.disabled(T.export)) && (await app.disabled(T.preview)), 'still enabled');
  await app.shot(path.join(shots, 'crossed.png'));
  await app.key('KeyZ', { ctrl: true });
  must(!(await status()).includes(T.crossed) && !(await app.disabled(T.export)), await status());
});

await step('rotate turns the page and keeps the adjusted corners; grayscale greys it', async () => {
  await app.key('KeyR');
  await app.waitFor(`document.querySelector('footer .status').innerText.includes('1600 × 1500 px')`, 'turned size');
  await app.shot(path.join(shots, 'rotated.png'));
  const turned = await exportNow('turned.png');
  must(turned.size[0] === first.size[1] && turned.size[1] === first.size[0], `turned ${turned.size}`);
  await app.key('KeyR', { shift: true });
  await app.click(T.cw);
  await app.click(T.ccw);
  await app.waitFor(`document.querySelector('footer .status').innerText.includes('1500 × 1600 px')`, 'back');
  await app.key('KeyG');
  const grey = await exportNow('grey.png');
  must(grey.colourful === 0, `${grey.colourful} colourful pixels`);
  must(grey.size[0] === first.size[0] && grey.size[1] === first.size[1], `grey size ${grey.size}`);
  await app.click(T.gray);
});

await step('zoom by keys, buttons, wheel, drag-pan and double-click', async () => {
  must((await zoom()) === '100%', await zoom());
  await app.key('Equal');
  must((await zoom()) === '120%', await zoom());
  await app.key('Minus');
  must((await zoom()) === '100%', await zoom());
  await app.click(T.zoomIn);
  await app.click(T.zoomIn);
  must((await zoom()) === '144%', await zoom());
  await app.click(T.fit);
  must((await zoom()) === '100%', await zoom());
  const c = await canvas();
  const middle = [c.x + c.w / 2, c.y + c.h / 2];
  await app.wheel(...middle, -100);
  await app.wheel(...middle, -100);
  must((await zoom()) === '132%', await zoom());
  await app.drag(middle, [middle[0] + 90, middle[1] + 60], 'middle');
  await app.shot(path.join(shots, 'zoomed.png'));
  await app.key('Digit0');
  must((await zoom()) === '100%', await zoom());
  await app.wheel(...middle, -100);
  await app.doubleClick(c.x + 8, c.y + c.h - 8);
  must((await zoom()) === '100%', `double click left ${await zoom()}`);
});

const sign = {};
await step('loading a signature switches to the preview, placed as before', async () => {
  await app.click(T.sig);
  await answer('open', stamp);
  await calls();
  await app.click(T.load, 'aside');
  await app.waitFor(has('서명.png'), 'file name');
  const made = await calls();
  must(made[0].body.options.filters[0].extensions.join() === 'png', JSON.stringify(made));
  await app.waitFor(`document.querySelector('.segment button[aria-pressed=true]').innerText === ${JSON.stringify(T.preview)}`, 'preview mode');
  await sleep(700);
  await app.shot(path.join(shots, 'signature.png'));
  const out = await exportNow('signed.png');
  const [w, h] = out.size;
  const width = Math.floor(w * 0.2);
  const height = Math.floor((160 * width) / 400);
  const left = Math.trunc(w * 0.7 - width / 2);
  const top = Math.trunc(h * 0.85 - height / 2);
  near(out.redBox[0], left, 3, 'left');
  near(out.redBox[1], top, 3, 'top');
  near(out.redBox[2], left + width, 3, 'right');
  near(out.redBox[3], top + height, 3, 'bottom');
  Object.assign(sign, { w, h, width, height, left, top, out });
});

await step('dragging moves the signature and its corner resizes it, both undoable', async () => {
  const b = await box(sign.w, sign.h);
  const k = sign.w / b.w;
  const centre = [b.x + (sign.left + sign.width / 2) / k, b.y + (sign.top + sign.height / 2) / k];
  await app.drag(centre, [centre[0] - 100, centre[1] - 150]);
  const moved = await exportNow('signed-moved.png');
  near(moved.redBox[0], sign.left - 100 * k, 4, 'moved left');
  near(moved.redBox[1], sign.top - 150 * k, 4, 'moved top');
  const corner = [b.x + moved.redBox[2] / k, b.y + moved.redBox[3] / k];
  await app.drag(corner, [corner[0] + 60, corner[1] + 30]);
  const bigger = await exportNow('signed-bigger.png');
  must(bigger.redBox[2] - bigger.redBox[0] > moved.redBox[2] - moved.redBox[0] + 80, `resize ${bigger.redBox}`);
  await app.shot(path.join(shots, 'signature-moved.png'));
  await app.key('KeyZ', { ctrl: true });
  const small = await exportNow('signed-small.png');
  must(JSON.stringify(small.redBox) === JSON.stringify(moved.redBox), `undo resize ${small.redBox} ${moved.redBox}`);
  await app.click(T.home, 'aside');
  const home = await exportNow('signed-home.png');
  must(JSON.stringify(home.redBox) === JSON.stringify(sign.out.redBox), `reset position ${home.redBox} ${sign.out.redBox}`);
});

await step('a signature dragged into the edge stays whole on the page', async () => {
  const b = await box(sign.w, sign.h);
  const k = sign.w / b.w;
  const centre = [b.x + (sign.left + sign.width / 2) / k, b.y + (sign.top + sign.height / 2) / k];
  await app.drag(centre, [b.x + b.w + 200, b.y + b.h + 200]);
  const edge = await exportNow('signed-edge.png');
  near(edge.redBox[2], sign.w, 2, 'right edge');
  near(edge.redBox[3], sign.h, 2, 'bottom edge');
  near(edge.redBox[2] - edge.redBox[0], sign.width, 3, 'width');
  await app.click(T.home, 'aside');
});

await step('opacity and blend mode reach the export; grey keeps the signature red', async () => {
  const set = (selector, value, events) =>
    app.evaluate(`(() => { const e = document.querySelector(${JSON.stringify(selector)}); e.value = ${JSON.stringify(value)}; for (const n of ${JSON.stringify(events)}) e.dispatchEvent(new Event(n, { bubbles: true })); return true; })()`);
  await set('aside input[type=range]', '50', ['input', 'change']);
  const half = await exportNow('signed-half.png');
  must(half.redPixel[1] > sign.out.redPixel[1] + 60, `opacity ${half.redPixel} vs ${sign.out.redPixel}`);
  await app.key('KeyZ', { ctrl: true });
  await app.evaluate(`document.activeElement.blur()`);
  await set('aside select', T.normal, ['change']);
  const normal = await exportNow('signed-normal.png');
  must(Math.abs(normal.redPixel[0] - 220) <= 4 && Math.abs(normal.redPixel[1] - 20) <= 6, `normal blend ${normal.redPixel}`);
  await set('aside select', T.darken, ['change']);
  const darken = await exportNow('signed-darken.png');
  must(darken.red > 0, 'darken');
  await set('aside select', T.multiply, ['change']);
  await app.evaluate(`document.activeElement.blur()`);
  await app.key('KeyG');
  await sleep(500);
  await app.shot(path.join(shots, 'signature-grey.png'));
  const grey = await exportNow('signed-grey.png');
  must(grey.red > 100 && grey.colourful <= grey.red + 2000, `grey page: ${grey.red} red, ${grey.colourful} colourful`);
  await app.key('KeyG');
  await app.click(T.remove, 'aside');
  const plain = await exportNow('unsigned.png');
  must(plain.red === 0, `${plain.red} red pixels after removing`);
  await app.key('KeyS');
  must(!(await app.evaluate(`!!document.querySelector('aside')`)), 'panel still open');
  await app.key('KeyE');
});

const drop = (paths) =>
  app.evaluate(`window.__TAURI_INTERNALS__.invoke('plugin:event|emit_to', { target: { kind: 'Webview', label: 'main' }, event: 'tauri://drag-drop', payload: { paths: ${JSON.stringify(paths)}, position: { x: 100, y: 100 } } }).then(() => true)`);

await step('dropping a phone photo opens it upright; undo does not reach the old picture', async () => {
  await app.key('KeyR');
  await app.key('KeyR', { shift: true });
  must(!(await app.disabled(T.undo)), 'nothing to undo');
  await drop([phone]);
  await app.waitFor(`/phone\\.jpg\\s+·\\s+3000 × 4000 px/.test(document.querySelector('footer .status').innerText)`, 'phone', 20000);
  must(await app.disabled(T.undo), 'undo reaches the previous picture');
  await sleep(500);
  await app.shot(path.join(shots, 'phone.png'));
  const out = await exportNow();
  must(out.file === path.join(input, 'phone_scanned.png'), out.file);
  const c = truth['10_phone_12mp_exif6.jpg'].corners;
  near(out.size[0], Math.max(dist(c[0], c[1]), dist(c[3], c[2])), 6, 'phone width');
  near(out.size[1], Math.max(dist(c[0], c[3]), dist(c[1], c[2])), 6, 'phone height');
});

await step('several files: only the first opens, and the app says so', async () => {
  await drop([desk, phone]);
  await app.waitFor(has(T.onlyFirst), 'only first', 15000);
  await app.waitFor(`!${has(T.onlyFirst)}`, 'note gone', 9000);
  must((await status()).includes('desk.jpg') && (await status()).includes(T.notFound), await status());
  await sleep(300);
  await app.shot(path.join(shots, 'not-found.png'));
});

await step('a file that is no picture is refused, and the open picture stays', async () => {
  await drop([text]);
  await app.waitFor(has(T.unsupported), 'unsupported');
  await drop([broken]);
  await app.waitFor(has(T.unreadable), 'unreadable');
  await app.waitFor(`document.querySelector('footer .status').innerText.includes('desk.jpg')`, 'still desk', 12000);
});

await step('the open button and Ctrl+O use the picture filter', async () => {
  await answer('open', photo);
  await calls();
  await app.key('KeyO', { ctrl: true });
  await app.waitFor(`document.querySelector('footer .status').innerText.includes('영수증 사진.jpg')`, 'opened', 20000);
  const made = await calls();
  must(made[0].command === 'plugin:dialog|open' && made[0].body.options.filters[0].extensions.join() === 'png,jpg,jpeg,bmp,webp', JSON.stringify(made));
  await answer('save', null);
  await calls();
  await app.key('KeyS', { ctrl: true });
  await sleep(400);
  must((await calls()).some((c) => c.command === 'plugin:dialog|save') && !(await app.evaluate(`!!document.querySelector('[role=dialog]')`)), 'cancelled save');
  await app.key('KeyP');
  await app.waitFor(`document.querySelector('.segment button[aria-pressed=true]').innerText === ${JSON.stringify(T.preview)}`, 'preview');
  await sleep(600);
  await app.shot(path.join(shots, 'preview.png'));
  await app.key('KeyE');
});

await step('the smallest window keeps every control inside it', async () => {
  await app.size(680, 560);
  await app.key('KeyS');
  await sleep(500);
  const outside = await app.evaluate(`[...document.querySelectorAll('button, canvas, aside, select, input')].map((e) => { const r = e.getBoundingClientRect(); return r.width && (r.right > 680.5 || r.left < -0.5 || r.bottom > 560.5) ? (e.innerText || e.getAttribute('aria-label') || e.tagName) + ' ' + Math.round(r.right) + ',' + Math.round(r.bottom) : null; }).filter(Boolean)`);
  await app.shot(path.join(shots, 'small.png'));
  // The side panel may scroll; the toolbar and the footer must not be cut off.
  const cut = outside.filter((o) => !/${T.home}|SELECT|INPUT|ASIDE/.test(o));
  must(cut.length === 0, 'outside: ' + cut.join('; '));
  await app.key('KeyS');
  await app.send('Emulation.clearDeviceMetricsOverride');
});

await step('closing saves the window position in the data folder', async () => {
  await app.evaluate(`window.__TAURI_INTERNALS__.invoke('plugin:window|close', { label: 'main' }).catch(() => {}); true`);
  for (let i = 0; i < 40 && !app.exited(); i++) await sleep(200);
  must(app.exited(), 'did not exit');
  const saved = JSON.parse(fs.readFileSync(path.join(data, 'window.json'), 'utf8'));
  must(saved.width > 600 && saved.height > 500 && saved.maximized === false, JSON.stringify(saved));
});

const problems = [...app.problems];
const log = app.stderr();
await app.close();

// A second start: no file, and the saved size comes back.
fs.writeFileSync(path.join(data, 'window.json'), JSON.stringify({ x: 60, y: 40, width: 900, height: 700, maximized: false }));
const again = await launch(exe, [], env, Number(port) + 1);
await stubNative(again);
await step('without a file the well invites one, in the saved size', async () => {
  await again.waitFor(has(T.empty), 'empty state');
  const s = await again.evaluate(`({ w: window.innerWidth * devicePixelRatio, h: window.innerHeight * devicePixelRatio })`);
  near(s.w, 900, 3, 'width');
  near(s.h, 700, 3, 'height');
  must(await again.disabled(T.export), 'export enabled with nothing open');
  await again.shot(path.join(shots, 'empty.png'));
  await again.evaluate(`window.__answers.open = ${JSON.stringify(photo)}`);
  const c = await again.evaluate(`(() => { const r = document.querySelector('canvas').getBoundingClientRect(); return [r.left + r.width / 2, r.top + r.height / 2]; })()`);
  await again.drag(c, c);
  await again.waitFor(`document.querySelector('footer .status').innerText.includes('영수증 사진.jpg')`, 'clicked open', 20000);
});
problems.push(...again.problems);
await again.close();

for (const [state, name] of results) console.log(state.padEnd(5), name);
console.log('page errors:', problems.length ? problems : 'none');
const lines = log.split(/\r?\n/).filter(Boolean);
console.log(`app log: ${lines.length} lines, all CTXLOG1: ${lines.every((l) => l.startsWith('CTXLOG1 {'))}`);
for (const line of lines.slice(0, 6)) console.log('  ', line);
console.log('log names a file:', /영수증|phone|desk\.jpg/.test(log));
process.exit(results.some(([s]) => s !== 'ok') ? 1 : 0);
