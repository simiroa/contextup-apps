// End-to-end run of the extracted exe with hub-like variables.
// usage: node e2e.mjs <app dir> <inputs dir> <work dir> <port> <lang>
import fs from 'node:fs';
import path from 'node:path';
import { launch, sleep, stubNative } from './cdp.mjs';

const [appDir, inputs, work, port, lang] = process.argv.slice(2);
const ko = lang === 'ko';
const T = ko
  ? { ready: '준비', result: '결과 (SVG)', rendering: '미리보기 갱신 중', done: '개 완료', lineart: '선화', photo: '사진', logo: '로고·일러스트', only: '이것만', all: '전체 보기', openFolder: '저장 폴더 열기', choose: '폴더 선택…', cancelled: '취소됨', paths: '경로' }
  : { ready: 'Ready', result: 'Result (SVG)', rendering: 'Updating preview', done: 'completed', lineart: 'Line art', photo: 'Photo', logo: 'Logo / illustration', only: 'Only:', all: 'Show all', openFolder: 'Open output folder', choose: 'Choose folder…', cancelled: 'Cancelled', paths: 'paths' };

fs.rmSync(work, { recursive: true, force: true });
const files = path.join(work, 'files');
const data = path.join(work, 'data');
const models = path.join(work, 'models');
const chosen = path.join(work, 'chosen 폴더');
for (const d of [files, data, models, chosen, path.join(work, 'appdata'), path.join(work, 'shots')]) fs.mkdirSync(d, { recursive: true });
for (const name of fs.readdirSync(inputs)) fs.copyFileSync(path.join(inputs, name), path.join(files, name));
const order = ['logo 로고.png', 'line.jpg', 'photo.webp', 'character 캐릭터.psd', 'real render.psd', 'real cmyk.psd'];
const args = order.map((n) => path.join(files, n));
const env = {
  CTX_APP_ID: 'vectorizer', CTX_APP_ROOT: appDir, CTX_APP_DATA_DIR: data, CTX_MODEL_CACHE_DIR: models, CTX_LANG: lang,
  CTX_THEME: 'dark', CTX_LOG_SINK: 'host-stderr-json-v1', CTX_OPERATION_ID: 'e2e-' + lang, APPDATA: path.join(work, 'appdata'),
};
const exe = path.join(appDir, 'vectorizer.exe');
const app = await launch(exe, args, env, Number(port), path.join(work, 'webview'));
await stubNative(app);

const results = [];
const step = async (name, fn) => {
  const started = Date.now();
  try {
    await fn();
    results.push(`ok    ${name} (${Date.now() - started} ms)`);
  } catch (e) {
    results.push(`FAIL  ${name}: ${e.message}`);
  }
};
const must = (value, what) => {
  if (!value) throw new Error(what);
};
const has = (text) => `document.body.innerText.includes(${JSON.stringify(text)})`;
const row = (name) => `[...document.querySelectorAll('li[role=option]')].find((e) => e.innerText.startsWith(${JSON.stringify(name)}))`;
const pick = (name) => app.evaluate(`(${row(name)}).click(), true`);
const resultSrc = () => app.evaluate(`document.querySelector('[data-pane=result] img')?.src ?? ''`);
/** Run `act`, then wait for a new, finished preview. */
const redraw = async (act, ms = 30000) => {
  const before = await resultSrc();
  await act();
  await app.waitFor(`(document.querySelector('[data-pane=result] img')?.src ?? '') !== ${JSON.stringify(before)} && !!document.querySelector('[data-pane=result] img') && !${has(T.rendering)}`, 'a new preview', ms);
  await sleep(150);
};
/** RGBA of the result SVG at artwork coordinates. */
const pixel = (x, y) =>
  app.evaluate(`(async () => { const i = document.querySelector('[data-pane=result] img'); await i.decode();
    const c = document.createElement('canvas'); c.width = i.naturalWidth; c.height = i.naturalHeight;
    const g = c.getContext('2d'); g.drawImage(i, 0, 0); return Array.from(g.getImageData(${x}, ${y}, 1, 1).data); })()`);
const pathCount = () => app.evaluate(`Number((document.querySelector('.preview .info')?.innerText.match(/[\\d,]+/) ?? ['0'])[0].replaceAll(',', ''))`);
const check = (name) => app.evaluate(`document.querySelector('input[aria-label=${JSON.stringify(name)}]').click(), true`);
const label = (text) => `[...document.querySelectorAll('label.check')].find((e) => e.innerText.includes(${JSON.stringify(text)}))`;
const choose = (index, value) =>
  app.evaluate(`(() => { const s = document.querySelectorAll('.right select')[${index}]; s.value = ${JSON.stringify(value)}; s.dispatchEvent(new Event('change', { bubbles: true })); return true; })()`);
const near = (a, b, tolerance = 8) => a.every((v, i) => Math.abs(v - b[i]) <= tolerance);
const shot = (name) => app.shot(path.join(work, 'shots', `${lang}-${name}.png`));
const calls = () => app.evaluate('window.__calls');
/** Sections of both side columns that overlap the one above them or spill out of their box. */
const overlaps = () => app.evaluate(`[...document.querySelectorAll('aside')].flatMap((a) => { const s = [...a.querySelectorAll(':scope > section')]; return s.flatMap((x, i) => [(i && x.getBoundingClientRect().top < s[i - 1].getBoundingClientRect().bottom - 1) ? 'overlap ' + x.innerText.slice(0, 20) : '', x.scrollHeight > x.clientHeight + 1 ? 'spills ' + x.innerText.slice(0, 20) : '']); }).filter(Boolean)`);
const primary = `[...document.querySelectorAll('footer button')].at(-1)`;
/** Click Vectorize and wait until that run has started and finished. */
const convert = async () => {
  await app.evaluate(`${primary}.click(), true`);
  await app.waitFor(`${primary}.disabled`, 'run started');
  await app.waitFor(`!${primary}.disabled`, 'run finished', 180000);
  await sleep(200);
};

await step('files from the command line are listed and the first is previewed', async () => {
  await app.waitFor(`document.querySelectorAll('li[role=option]').length === 6`, 'six files');
  await app.waitFor(`!!document.querySelector('[data-pane=result] img') && !${has(T.rendering)}`, 'first preview', 30000);
  await app.waitFor(has(T.ready));
  must((await pathCount()) > 2, 'no paths');
  must(near(await pixel(5, 5), [255, 255, 255, 255]), 'white background kept by default');
  must(near(await pixel(160, 300), [30, 110, 220, 255]), 'blue circle');
  await shot('01-logo');
});

await step('remove solid background keys the edges only', async () => {
  await redraw(() => app.evaluate(`(${label(ko ? '단색 배경 지우기' : 'Remove solid background')}).querySelector('input').click(), true`));
  must((await pixel(5, 5))[3] === 0, 'corner still opaque');
  must(near(await pixel(340, 300), [255, 255, 255, 255]), 'white inside the ring stays');
  must(near(await pixel(700, 80), [40, 40, 48, 255]), 'dark box stays');
  await shot('02-logo-nobg');
});

await step('zoom and pan move both panes together', async () => {
  const at = () => app.evaluate(`[...document.querySelectorAll('.art')].map((a) => [a.style.left, a.style.top, a.style.width].join())`);
  const before = await at();
  const box = await app.evaluate(`(() => { const r = document.querySelector('[data-pane=result]').getBoundingClientRect(); return { x: r.x + r.width / 2, y: r.y + r.height / 2 }; })()`);
  await app.send('Input.dispatchMouseEvent', { type: 'mouseWheel', x: box.x, y: box.y, deltaX: 0, deltaY: -600 });
  await sleep(200);
  await app.send('Input.dispatchMouseEvent', { type: 'mousePressed', x: box.x, y: box.y, button: 'left', clickCount: 1 });
  await app.send('Input.dispatchMouseEvent', { type: 'mouseMoved', x: box.x + 80, y: box.y + 40, button: 'left', buttons: 1 });
  await app.send('Input.dispatchMouseEvent', { type: 'mouseReleased', x: box.x + 80, y: box.y + 40, button: 'left', clickCount: 1 });
  await sleep(200);
  const after = await at();
  must(after[0] !== before[0] && after[0] === after[1], `panes: ${before} -> ${after}`);
  await shot('03-zoomed');
  await app.evaluate(`document.querySelector('.preview .bar button').click(), true`);
  await sleep(200);
  must((await at())[0] === before[0], 'fit restores');
});

await step('line art preset gives black ink on a transparent ground', async () => {
  await redraw(() => pick('line.jpg'));
  await redraw(() => choose(0, T.lineart));
  must((await pixel(5, 5))[3] === 0, 'paper transparent');
  const ink = await app.evaluate(`(async () => { const i = document.querySelector('[data-pane=result] img'); await i.decode(); const c = document.createElement('canvas'); c.width = i.naturalWidth; c.height = i.naturalHeight; const g = c.getContext('2d'); g.drawImage(i,0,0); const d = g.getImageData(0,0,c.width,c.height).data; let dark = 0, colored = 0; for (let k = 0; k < d.length; k += 4) { if (d[k+3] > 200) { if (d[k] < 40 && d[k+1] < 40 && d[k+2] < 40) dark++; else colored++; } } return [dark, colored]; })()`);
  must(ink[0] > 1000 && ink[1] < ink[0] / 20, `ink ${ink}`);
  await shot('04-lineart');
});

await step('photo preset and a detail slider redraw', async () => {
  await redraw(() => pick('photo.webp'));
  await redraw(() => choose(0, T.photo));
  const before = await pathCount();
  await app.evaluate(`document.querySelector('details summary').click(), true`);
  await redraw(() => app.evaluate(`(() => { const s = document.querySelector('input[data-setting=speckle]'); s.value = '60'; s.dispatchEvent(new Event('input', { bubbles: true })); return true; })()`));
  const after = await pathCount();
  must(after < before, `speckle: ${before} -> ${after}`);
  must(await app.evaluate(has(ko ? '미리보기는 축소본' : 'smaller copy')), 'no reduced note');
  await shot('05-photo');
  await redraw(() => choose(0, T.logo));
});

await step('PSD layer tree: hidden layers start unchecked, groups toggle their children', async () => {
  await redraw(() => pick('character 캐릭터.psd'));
  await app.waitFor(has(ko ? '레이어 12개 중 11개' : '11 of 12 layers'));
  must(await app.evaluate(`document.querySelector('input[aria-label="guide (hidden)"]').checked === false`), 'hidden checked');
  must(near(await pixel(225, 600), [60, 60, 80, 255], 20), 'leg ' + (await pixel(225, 600)));
  must(near(await pixel(150, 380), [60, 100, 200, 255], 20), 'arm ' + (await pixel(150, 380)));
  await shot('06-psd');
  await redraw(() => check('Arms'));
  await app.waitFor(has(ko ? '레이어 12개 중 7개' : '7 of 12 layers'));
  must((await pixel(150, 380))[3] === 0, 'arm still drawn');
  await redraw(() => check('Arms'));
  await redraw(() => check('head'));
  must(await app.evaluate(`document.querySelector('input[aria-label="Arms"]').checked`), 'arms back');
  await redraw(() => check('head'));
});

await step('preview one layer, then everything again', async () => {
  await redraw(() => app.evaluate(`[...document.querySelectorAll('.tree .name')].find((b) => b.innerText.startsWith('head')).click(), true`));
  must(await app.evaluate(has(T.only)), 'no focus bar');
  must((await pixel(225, 600))[3] === 0 && (await pixel(300, 100))[3] === 255, 'only the head');
  await shot('07-focus');
  await redraw(() => app.evaluate(`[...document.querySelectorAll('.focus button')][0].click(), true`));
});

await step('rig option shows anchors with Duik names', async () => {
  await redraw(() => app.evaluate(`(${label(ko ? 'After Effects 리깅용' : 'After Effects rigging')}).querySelector('input').click(), true`));
  const markers = await app.evaluate(`[...document.querySelectorAll('.marker b')].map((b) => b.innerText)`);
  for (const wanted of ['Head', 'Body', 'L Forearm', 'R Forearm', 'L Thigh', 'R Foot', 'L Arm']) must(markers.includes(wanted), `${wanted} missing in ${markers}`);
  await shot('08-rig');
  const bad = await overlaps();
  must(bad.length === 0, 'layout: ' + bad);
});

await step('a real layered render opens and previews', async () => {
  await redraw(() => pick('real render.psd'), 60000);
  must((await pathCount()) > 20, 'paths');
  await shot('09-real');
});

await step('a CMYK file explains what to do', async () => {
  await pick('real cmyk.psd');
  await app.waitFor(`${has('CMYK')}`, 'cmyk message');
  await shot('10-cmyk');
});

await step('convert writes the results next to the sources', async () => {
  await convert();
  await app.waitFor(has(T.done), 'completion');
  await shot('11-done');
  const exists = (...p) => fs.existsSync(path.join(files, ...p));
  must(exists('logo 로고_vector', 'logo 로고.svg'), 'logo svg');
  must(exists('line_vector', 'line.svg'), 'line svg');
  must(exists('photo_vector', 'photo.svg'), 'photo svg');
  const hero = 'character 캐릭터_vector';
  must(exists(hero, 'character 캐릭터.svg') && exists(hero, 'character 캐릭터_rig.jsx') && exists(hero, 'layers.json'), 'psd outputs');
  must(fs.readdirSync(path.join(files, hero, 'png')).length === 11, 'png count ' + fs.readdirSync(path.join(files, hero, 'png')));
  must(fs.readdirSync(path.join(files, hero, 'svg')).length === 11, 'svg count');
  const manifest = JSON.parse(fs.readFileSync(path.join(files, hero, 'layers.json'), 'utf8'));
  const arm = manifest.Layers.find((l) => l.Name === 'forearm_L');
  must(arm && arm.DuikName === 'L Forearm' && arm.Group.join() === 'Arms', JSON.stringify(arm));
  must(exists('real render_vector', 'layers.json'), 'real render');
  must(!exists('real cmyk_vector'), 'cmyk left a folder');
  must(await app.evaluate(`(${row('real cmyk.psd')}).innerText.includes('CMYK')`), 'cmyk note');
});

await step('open output folder is asked for the first result folder', async () => {
  await app.evaluate(`document.querySelector('footer .output .btn').click(), true`);
  await app.waitFor(`!!document.querySelector('footer [role=menu]')`);
  await app.evaluate(`[...document.querySelectorAll('footer [role=menu] button')].find((b) => b.innerText.includes(${JSON.stringify(T.openFolder)})).click(), true`);
  await sleep(300);
  const made = await calls();
  const reveal = made.find((c) => c.command === 'reveal_folder');
  must(reveal && reveal.body.path === path.join(files, 'logo 로고_vector'), JSON.stringify(made));
});

await step('a chosen folder receives the next run and is remembered', async () => {
  await app.evaluate(`window.__calls = [], window.__answers.open = ${JSON.stringify(chosen)}, true`);
  await app.evaluate(`document.querySelector('footer .output .btn').click(), true`);
  await app.evaluate(`[...document.querySelectorAll('footer [role=menu] button')].find((b) => b.innerText.includes(${JSON.stringify(T.choose)})).click(), true`);
  await app.waitFor(`document.querySelector('footer .output .btn').innerText.includes('chosen 폴더')`, 'chosen shown');
  must((await calls()).some((c) => c.command === 'plugin:dialog|open' && c.body.options.directory), 'not a folder dialog');
  await convert();
  must(fs.existsSync(path.join(chosen, 'logo 로고_vector', 'logo 로고.svg')), 'not in chosen');
  await sleep(700);
  const saved = JSON.parse(fs.readFileSync(path.join(data, 'settings.json'), 'utf8'));
  must(saved.custom_output === true && saved.output_dir === chosen && saved.options.rig === true && saved.options.remove_background === true, JSON.stringify(saved));
});

await step('add files through the (stubbed) dialog, remove one', async () => {
  const extra = path.join(work, 'extra.png');
  fs.copyFileSync(path.join(files, 'logo 로고.png'), extra);
  await app.evaluate(`window.__calls = [], window.__answers.open = [${JSON.stringify(extra)}], true`);
  await app.evaluate(`document.querySelector('.file-list .side button').click(), true`);
  await app.waitFor(`document.querySelectorAll('li[role=option]').length === 7`, 'seven files');
  const open = (await calls()).find((c) => c.command === 'plugin:dialog|open');
  must(open && open.body.options.filters[0].extensions.length === 10, JSON.stringify(open));
  await app.evaluate(`document.querySelectorAll('.file-list .side button')[1].click(), true`);
  await app.waitFor(`document.querySelectorAll('li[role=option]').length === 6`, 'removed');
});

await step('cancel stops the run and leaves no folder', async () => {
  const slow = path.join(work, 'noise.png');
  fs.copyFileSync(path.join(inputs, '..', 'noise.png'), slow);
  const second = path.join(work, 'second.png');
  fs.copyFileSync(path.join(files, 'logo 로고.png'), second);
  await app.evaluate(`(() => { const rows = [...document.querySelectorAll('li[role=option]')]; rows[0].click(); rows.at(-1).dispatchEvent(new MouseEvent('click', { bubbles: true, shiftKey: true })); return true; })()`);
  await sleep(200);
  await app.evaluate(`document.querySelectorAll('.file-list .side button')[1].click(), true`);
  await app.waitFor(`document.querySelectorAll('li[role=option]').length === 0`, 'list empty');
  await app.evaluate(`window.__answers.open = [${JSON.stringify(slow)}, ${JSON.stringify(second)}], true`);
  await app.evaluate(`document.querySelector('.file-list .side button').click(), true`);
  await app.waitFor(`document.querySelectorAll('li[role=option]').length === 2`, 'two files');
  // The chosen folder is still in effect.
  await app.evaluate(`${primary}.click(), true`);
  const cancelButton = `document.querySelector('.progress button')`;
  await app.waitFor(`!${cancelButton}.disabled`, 'running');
  await sleep(1500);
  const asked = Date.now();
  await app.evaluate(`${cancelButton}.click(), true`);
  await app.waitFor(`!${primary}.disabled`, 'idle again', 180000);
  const took = Date.now() - asked;
  must(await app.evaluate(has(T.cancelled)), 'no cancelled status');
  must(took < 3000, `cancel took ${took} ms`);
  results.push(`      cancel answered in ${took} ms`);
  must(!fs.existsSync(path.join(chosen, 'noise_vector')) && !fs.existsSync(path.join(chosen, 'second_vector')), 'a cancelled file left a folder: ' + fs.readdirSync(chosen));
  await shot('13-cancelled');
  await app.evaluate(`window.__answers.open = [${JSON.stringify(path.join(files, 'character 캐릭터.psd'))}], true`);
  await app.evaluate(`document.querySelector('.file-list .side button').click(), true`);
  await app.waitFor(`document.querySelectorAll('li[role=option]').length === 3`, 'psd back');
});

await step('window at its minimum size', async () => {
  await app.send('Emulation.setDeviceMetricsOverride', { width: 980, height: 640, deviceScaleFactor: 1, mobile: false });
  await redraw(() => pick('character 캐릭터.psd'));
  await shot('12-min');
  const bad = await overlaps();
  must(bad.length === 0, 'layout: ' + bad);
  const overflow = await app.evaluate(`(() => { const b = document.querySelector('.body'); return [b.scrollWidth - b.clientWidth, b.scrollHeight - b.clientHeight, document.querySelector('footer').getBoundingClientRect().bottom <= 641]; })()`);
  must(overflow[0] <= 0 && overflow[1] <= 0 && overflow[2], `overflow ${overflow}`);
  await app.send('Emulation.clearDeviceMetricsOverride');
});

const errors = app.problems.filter((p) => p);
const lines = app.stderr().split('\n').filter((l) => l.trim());
const foreign = lines.filter((l) => !l.startsWith('CTXLOG1 '));
await app.close();
console.log(results.join('\n'));
console.log(`page problems: ${errors.length}`, errors.slice(0, 5));
console.log(`stderr lines: ${lines.length}, not CTXLOG1: ${foreign.length}`, foreign.slice(0, 5));
console.log(lines.slice(0, 4).join('\n'));
console.log(`models dir entries: ${fs.readdirSync(models).length}`);
process.exit(results.some((r) => r.startsWith('FAIL')) ? 1 : 0);
