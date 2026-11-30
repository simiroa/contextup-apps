// End-to-end run of the zip-extracted exe with a hub-like environment.
// Usage: node e2e.mjs <exe> <work dir> <media dir> <en|ko>
import { execFileSync } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';
import { launch, sleep, stubDesktop } from './cdp.mjs';

const [exe, work, mediaSource, lang = 'en'] = process.argv.slice(2);
const data = path.join(work, 'data');
const models = path.join(work, 'models');
const media = path.join(work, 'media');
const out = path.join(work, 'out');
fs.rmSync(work, { recursive: true, force: true });
for (const d of [data, models, media, out]) fs.mkdirSync(d, { recursive: true });
for (const f of fs.readdirSync(mediaSource)) fs.copyFileSync(path.join(mediaSource, f), path.join(media, f));
// Tiny model only (nothing larger may be downloaded), and never open Explorer.
fs.writeFileSync(path.join(data, 'settings.json'), JSON.stringify({ model: 'tiny', open_folder_after_run: false }));

const file = (name) => path.join(media, name);
const weird = '회의 [1] #2.wav';
const env = {
  CTX_APP_DATA_DIR: data,
  CTX_MODEL_CACHE_DIR: models,
  CTX_LANG: lang,
  CTX_THEME: 'dark',
  CTX_LOG_SINK: 'host-stderr-json-v1',
  CTX_OPERATION_ID: 'e2e-subtitle',
  CTX_APP_ID: 'subtitle_qc',
  FFMPEG_PATH: 'C:\\ProgramData\\chocolatey\\bin\\ffmpeg.exe',
};
const app = await launch(exe, [file('talk.mkv'), file(weird), file('silent.wav'), file('talk2.avi'), file('talk.mp4')], env, path.join(work, 'webview'));

const results = [];
const step = async (name, fn) => {
  const started = Date.now();
  try {
    const note = await fn();
    results.push(['ok', name, note ?? '', Date.now() - started]);
  } catch (e) {
    results.push(['FAIL', name, e.message, Date.now() - started]);
    try {
      await app.shot(path.join(work, `fail-${results.length}.png`));
    } catch {}
  }
  console.log(results.at(-1).slice(0, 3).join(' | ').slice(0, 900), `(${results.at(-1)[3]} ms)`);
};
const must = (value, what) => {
  if (!value) throw new Error(what);
};
const has = (text) => `document.body.innerText.includes(${JSON.stringify(text)})`;
const L = lang === 'ko'
  ? { transcribe: '자막 생성', all: '모두 자막 생성', approve: '승인', cancel: '취소', text: '텍스트', segments: '자막 목록', export: '내보내기', summarize: '요약', noSpeech: '말소리 없음', approved: '승인됨', review: '검수 대기', replace: '자막 바꾸기' }
  : { transcribe: 'Transcribe', all: 'Transcribe all', approve: 'Approve', cancel: 'Cancel', text: 'Text', segments: 'Segments', export: 'Export', summarize: 'Summarize', noSpeech: 'No speech', approved: 'Approved', review: 'To review', replace: 'Replace transcript' };

const primary = `[...document.querySelectorAll('footer button')].at(-1)`;
const idle = `!${primary}.disabled`;
const selectFile = async (name) => {
  await app.evaluate(`(() => { const li = [...document.querySelectorAll('li[role=option]')].find((e) => e.querySelector('.name').innerText === ${JSON.stringify(name)}); if (!li) throw new Error('not listed'); li.click(); return true; })()`);
  await app.waitFor(`document.querySelector('.heading .name').innerText === ${JSON.stringify(name)}`, 'selected ' + name);
};
const videoState = () => app.evaluate(`(() => { const v = document.querySelector('video'); return v ? { src: decodeURIComponent(v.src), ready: v.readyState, w: v.videoWidth, d: v.duration, err: v.error && v.error.code } : null; })()`);
const loaded = (extra = 'true') => `(() => { const v = document.querySelector('video'); return !!v && v.readyState >= 1 && !v.error && (${extra}); })()`;
const session = (name) => JSON.parse(fs.readFileSync(path.join(media, name), 'utf8'));
const rowTexts = () => app.evaluate(`[...document.querySelectorAll('.segments textarea')].map((e) => e.value)`);
const children = () => execFileSync('powershell', ['-NoProfile', '-Command', `@(Get-CimInstance Win32_Process -Filter "Name='ffmpeg.exe'" | Where-Object { $_.CommandLine -like '*${path.basename(work)}*' }).Count`]).toString().trim();

await stubDesktop(app);

await step('files from the command line are listed', async () => {
  await app.waitFor(`document.querySelectorAll('li[role=option]').length === 5`, 'five files');
  return (await app.evaluate(`[...document.querySelectorAll('li[role=option] .name')].map((e) => e.innerText).join(', ')`));
});

await step('mkv plays through an ffmpeg preview', async () => {
  await app.waitFor(loaded('v.videoWidth > 0 && v.src.includes("previews")'), 'preview loaded', 60000);
  const state = await videoState();
  must(fs.readdirSync(path.join(data, 'cache', 'previews')).length === 1, 'one preview file');
  await app.click(`button[aria-label="${lang === 'ko' ? '재생' : 'Play'}"]`);
  await app.waitFor(`document.querySelector('video').currentTime > 0.3`, 'playing', 8000);
  await app.click(`button[aria-label="${lang === 'ko' ? '일시 정지' : 'Pause'}"]`);
  return JSON.stringify(state).slice(0, 160);
});

await step('transcribe the mkv with tiny (model downloaded into the cache, checksum ok)', async () => {
  let sawDownload = false;
  await app.click('footer button', L.transcribe);
  for (let i = 0; i < 600; i++) {
    const status = await app.evaluate(`document.querySelector('footer .status').innerText`);
    if (/Downloading|받는 중/.test(status)) sawDownload = status;
    if (await app.evaluate(`${idle} && document.querySelectorAll('.segments li').length > 0`)) break;
    await sleep(200);
  }
  await app.waitFor(`document.querySelectorAll('.segments li').length >= 9`, 'segments', 60000);
  await app.waitFor(idle, 'idle');
  const model = path.join(models, 'whisper.cpp', 'ggml-tiny-q5_1.bin');
  must(fs.statSync(model).size === 32152673, 'model size');
  must(fs.readdirSync(path.join(models, 'whisper.cpp')).length === 1, 'no partial files');
  must(fs.existsSync(file('talk.en.txt')), 'txt written next to the source');
  const s = session('talk.subtitle_qc_session.json');
  must(s.review.status === 'review_ready' && s.generated.segments.length >= 9 && s.generated.generated_language === 'en', 'session: ' + JSON.stringify(s.review));
  must(await app.evaluate(`window.__revealed.length`) === 0, 'no folder opened (setting off)');
  return `download status seen: ${sawDownload || 'no'}; ${s.generated.segments.length} segments; first: ${s.generated.segments[0].text}`;
});

await step('subtitle overlay follows the playback', async () => {
  await app.evaluate(`(() => { document.querySelectorAll('.segments .number')[2].click(); return true; })()`);
  await app.waitFor(`!!document.querySelector('.caption')`, 'caption');
  const caption = await app.evaluate(`document.querySelector('.caption').innerText`);
  const rows = await rowTexts();
  must(caption === rows[2], `caption "${caption}" is not line 3 "${rows[2]}"`);
  return caption;
});

await step('edit a line, split, merge, delete, bad time is refused', async () => {
  const before = (await rowTexts()).length;
  await app.evaluate(`(() => { const t = document.querySelectorAll('.segments textarea')[0]; t.focus(); t.value = 'Edited first line.'; t.blur(); return true; })()`);
  const focused = await app.evaluate('document.hasFocus()');
  let waited = 0;
  while (session('talk.subtitle_qc_session.json').generated.segments[0].text !== 'Edited first line.' && waited < 5000) {
    await sleep(100);
    waited += 100;
  }
  must(session('talk.subtitle_qc_session.json').generated.segments[0].text === 'Edited first line.', `edit saved (document focused: ${focused})`);
  console.log(`     edit reached the session after ${waited} ms (document focused: ${focused})`);
  await app.evaluate(`(() => { document.querySelectorAll('.segments li')[1].click(); return true; })()`);
  await app.click(`button[aria-label="${lang === 'ko' ? '나누기' : 'Split'}"]`);
  await app.waitFor(`document.querySelectorAll('.segments li').length === ${before + 1}`, 'split');
  await app.click(`button[aria-label="${lang === 'ko' ? '다음 줄과 합치기' : 'Merge with next'}"]`);
  await app.waitFor(`document.querySelectorAll('.segments li').length === ${before}`, 'merged');
  await app.click(`button[aria-label="${lang === 'ko' ? '줄 삭제' : 'Delete line'}"]`);
  await app.waitFor(`document.querySelectorAll('.segments li').length === ${before - 1}`, 'deleted');
  const start = await app.evaluate(`document.querySelectorAll('.segments .time')[0].value`);
  await app.evaluate(`(() => { const t = document.querySelectorAll('.segments .time')[0]; t.focus(); t.value = 'soon'; t.blur(); return true; })()`);
  await app.waitFor(`/Not a time|시간 형식/.test(document.querySelector('footer .status').innerText)`, 'bad time message');
  await app.waitFor(`document.querySelectorAll('.segments .time')[0].value === ${JSON.stringify(start)}`, 'restored');
  return `${before} -> ${before - 1} lines`;
});

await step('approve, then export SRT/VTT and save as', async () => {
  await app.click('.review button', L.approve);
  await app.waitFor(`document.querySelector('.badge').innerText === ${JSON.stringify(L.approved)}`, 'approved badge');
  must(session('talk.subtitle_qc_session.json').review.approved === true, 'approved in session');
  await app.evaluate(`(() => { document.querySelector('button.more').click(); return true; })()`);
  await app.evaluate(`(() => { for (const label of document.querySelectorAll('.formats label')) { const box = label.querySelector('input') ?? label; if (/SRT|VTT/.test(label.innerText) && !label.querySelector('input')?.checked) (label.querySelector('input') ?? label).click(); } return true; })()`);
  await sleep(300);
  await app.click('.review button', L.export);
  await app.waitFor('!!document.querySelector("[role=menu]")', 'menu');
  await app.evaluate(`(() => { document.querySelector('[role=menu] button').click(); return true; })()`);
  await app.waitFor(`/Saved|저장:/.test(document.querySelector('footer .status').innerText)`, 'saved status');
  must(fs.existsSync(file('talk.en.srt')) && fs.existsSync(file('talk.en.vtt')), 'srt and vtt');
  const srt = fs.readFileSync(file('talk.en.srt'), 'utf8');
  must(/^1\n\d\d:\d\d:\d\d,\d{3} --> \d\d:\d\d:\d\d,\d{3}\nEdited first line\.\n/.test(srt), 'srt content: ' + srt.slice(0, 120));
  const target = path.join(out, 'notes.md');
  await app.evaluate(`(() => { window.__answer = ${JSON.stringify(target)}; return true; })()`);
  await app.click('.review button', L.export);
  await app.waitFor('!!document.querySelector("[role=menu]")', 'menu again');
  await app.evaluate(`(() => { const b = [...document.querySelectorAll('[role=menu] button')].find((e) => /Markdown/.test(e.innerText)); b.click(); return true; })()`);
  await app.waitFor(`document.querySelector('footer .status').innerText.includes('notes.md')`, 'notes saved');
  must(fs.readFileSync(target, 'utf8').startsWith('# talk\n\n## Ollama Summary\n-'), 'markdown');
  must(await app.evaluate(`window.__dialogs.length === 1 && window.__dialogs[0].startsWith('plugin:dialog|save')`), 'save dialog stubbed');
});

await step('text tab: search, insert time, edit applies on tab change', async () => {
  await app.click('.tabs button', L.text);
  await app.waitFor('!!document.querySelector(".editor textarea")', 'editor');
  await app.set('.toolbar input[type=search]', 'the');
  await app.waitFor(`/^0\\/[1-9]/.test(document.querySelector('.toolbar .count').innerText)`, 'match count');
  await app.click(`button[aria-label="${lang === 'ko' ? '다음 결과' : 'Next match'}"]`);
  const picked = await app.evaluate(`(() => { const t = document.querySelector('.editor textarea'); return t.value.slice(t.selectionStart, t.selectionEnd).toLowerCase(); })()`);
  must(picked === 'the', 'selection ' + picked);
  await app.evaluate(`(() => { const t = document.querySelector('.editor textarea'); t.focus(); t.value = t.value + '\\n'; t.setSelectionRange(t.value.length, t.value.length); t.dispatchEvent(new Event('input', { bubbles: true })); return true; })()`);
  await app.click(`button[aria-label="${lang === 'ko' ? '현재 시간 넣기' : 'Insert the current time'}"]`);
  await app.evaluate(`(() => { const t = document.querySelector('.editor textarea'); t.setRangeText('Added by hand', t.selectionStart, t.selectionEnd, 'end'); t.dispatchEvent(new Event('input', { bubbles: true })); return true; })()`);
  await app.click('.tabs button', L.segments);
  await app.waitFor(`[...document.querySelectorAll('.segments textarea')].some((e) => e.value === 'Added by hand')`, 'added line');
  const s = session('talk.subtitle_qc_session.json');
  must(s.generated.segments.at(-1).text === 'Added by hand' && s.review.status === 'review_ready', 'saved and back to review');
});

await step('re-running a hand-edited recording asks first', async () => {
  await app.click('footer button', L.transcribe);
  await app.waitFor('!!document.querySelector("[role=dialog]")', 'confirm dialog');
  await app.click('[role=dialog] button', lang === 'ko' ? '그대로 두기' : 'Keep it');
  await app.waitFor('!document.querySelector("[role=dialog]")', 'closed');
  must(session('talk.subtitle_qc_session.json').generated.segments.at(-1).text === 'Added by hand', 'kept');
});

await step('Ollama summary (llama3.2:1b)', async () => {
  await app.waitFor(`[...document.querySelectorAll('.column.right select option')].some((o) => o.value === 'llama3.2:1b')`, 'models listed', 15000);
  await app.set('.column.right select', 'llama3.2:1b');
  await app.click('.column.right button', L.summarize);
  await app.waitFor(`/Summary ready|요약했습니다/.test(document.querySelector('footer .status').innerText)`, 'summary', 120000);
  const summary = await app.evaluate(`document.querySelector('.column.right textarea').value`);
  must(summary.length > 20, 'summary text');
  must(session('talk.subtitle_qc_session.json').metadata.ai_summary === summary, 'summary in session');
  must(JSON.parse(fs.readFileSync(path.join(data, 'settings.json'), 'utf8')).ollama_model === 'llama3.2:1b', 'model remembered');
  return summary.slice(0, 200).replaceAll('\n', ' ');
});

await step('wav with [ ] # and Korean in its name plays directly', async () => {
  await selectFile(weird);
  await app.waitFor(loaded('v.duration > 50 && !v.src.includes("previews")'), 'audio loaded', 15000);
  const state = await videoState();
  return state.src.slice(-40);
});

await step('transcribe it (Korean auto-detected)', async () => {
  await app.click('footer button', L.transcribe);
  await app.waitFor(`document.querySelectorAll('.segments li').length >= 9`, 'segments', 90000);
  await app.waitFor(idle, 'idle');
  const s = session('회의 [1] #2.subtitle_qc_session.json');
  must(s.generated.generated_language === 'ko', 'language ' + s.generated.generated_language);
  must(fs.existsSync(file('회의 [1] #2.ko.txt')), 'txt');
  return `p=${s.generated.language_probability.toFixed(2)} ${s.generated.segments[0].text}`;
});

await step('silent file ends as "no speech" and the app stays usable', async () => {
  await selectFile('silent.wav');
  await app.click('footer button', L.transcribe);
  await app.waitFor(`document.querySelector('.badge').innerText === ${JSON.stringify(L.noSpeech)}`, 'no speech badge', 30000);
  await app.waitFor(idle, 'idle again', 5000);
  must(session('silent.subtitle_qc_session.json').review.status === 'no_speech', 'session status');
  must(!fs.existsSync(file('silent.und.txt')) && !fs.existsSync(file('silent..txt')), 'no empty file');
  return await app.evaluate(`document.querySelector('footer .status').innerText`);
});

await step('avi (mpeg4) preview is encoded', async () => {
  await selectFile('talk2.avi');
  await app.waitFor(loaded('v.videoWidth > 0 && v.src.includes("previews")'), 'preview', 90000);
});

await step('mp4 plays directly', async () => {
  await selectFile('talk.mp4');
  await app.waitFor(loaded('v.videoWidth === 640 && !v.src.includes("previews")'), 'direct', 15000);
});

await step('cancel a long transcription: stops quickly, nothing left running, app usable', async () => {
  await app.evaluate(`(() => { window.__answer = [${JSON.stringify(file('long.wav'))}]; return true; })()`);
  await app.click(`button[aria-label="${lang === 'ko' ? '파일 추가' : 'Add recordings'}"]`);
  await app.waitFor(`document.querySelectorAll('li[role=option]').length === 6`, 'added');
  await selectFile('long.wav');
  await app.click('footer button', L.transcribe);
  await app.waitFor(`/Transcribing long|long\\.wav 자막 생성|자막 생성 중/.test(document.querySelector('footer .status').innerText) && !/\\(0%\\)/.test(document.querySelector('footer .status').innerText)`, 'some progress', 120000);
  const at = await app.evaluate(`document.querySelector('footer .status').innerText`);
  const started = Date.now();
  await app.click('footer button', L.cancel);
  await app.waitFor(idle, 'idle after cancel', 20000);
  const took = Date.now() - started;
  await app.waitFor(`/Cancelled|취소됨/.test(document.querySelector('footer .status').innerText)`, 'cancelled status');
  must(!fs.existsSync(file('long.en.txt')), 'no output');
  await sleep(500);
  must(children() === '0', 'ffmpeg left running');
  return `cancelled at "${at}" after ${took} ms`;
});

await step('layout at the minimum window size', async () => {
  await selectFile('talk.mkv');
  await app.waitFor(`document.querySelectorAll('.segments li').length > 0`, 'segments');
  const report = [];
  for (const [w, h] of [[960, 640], [1240, 800]]) {
    await app.size(w, h);
    await sleep(500);
    const overflow = await app.evaluate(`(() => {
      const bad = [];
      for (const e of document.querySelectorAll('button, select, input, .column, footer, .toolbar, .controls, .review')) {
        const r = e.getBoundingClientRect();
        if (r.width && (r.right > innerWidth + 1 || r.bottom > innerHeight + 1) && !e.closest('.segments') && !e.closest('.column.left')) bad.push((e.getAttribute('aria-label') || e.className || e.tagName) + ' ' + Math.round(r.right) + 'x' + Math.round(r.bottom));
      }
      const body = document.querySelector('main.body');
      return { bad, body: [body.scrollWidth - body.clientWidth, body.scrollHeight - body.clientHeight], editor: Math.round(document.querySelector('.editor').getBoundingClientRect().height) };
    })()`);
    await app.shot(path.join(work, `layout-${lang}-${w}.png`));
    report.push(`${w}x${h} ${JSON.stringify(overflow)}`);
    must(overflow.bad.length === 0 && overflow.body[0] <= 0 && overflow.body[1] <= 0, `overflow at ${w}: ${JSON.stringify(overflow)}`);
  }
  await app.send('Emulation.clearDeviceMetricsOverride');
  return report.join(' ; ');
});

await step('typed text is applied when the window closes', async () => {
  await app.click('.tabs button', L.text);
  await app.evaluate(`(() => { const t = document.querySelector('.editor textarea'); t.focus(); t.value = t.value + '\\n[00:00:55.000] Last words before closing'; t.dispatchEvent(new Event('input', { bubbles: true })); return true; })()`);
  const code = await app.closeWindow();
  must(code === 0, 'exit code ' + code);
  must(session('talk.subtitle_qc_session.json').generated.segments.at(-1).text === 'Last words before closing', 'applied on close');
});

await step('every stderr line is a CTXLOG1 record', async () => {
  const lines = app.stderr().split(/\r?\n/).filter(Boolean);
  const foreign = lines.filter((l) => !l.startsWith('CTXLOG1 {'));
  must(lines.length > 3 && foreign.length === 0, `foreign lines: ${foreign.slice(0, 5).join(' / ')}`);
  const records = lines.map((l) => JSON.parse(l.slice(8)));
  const levels = records.reduce((n, r) => ((n[r.level] = (n[r.level] ?? 0) + 1), n), {});
  fs.writeFileSync(path.join(work, 'stderr.log'), app.stderr());
  return `${lines.length} records ${JSON.stringify(levels)}; ${records.filter((r) => r.level !== 'INFO').map((r) => r.message).slice(0, 5).join(' / ')}`;
});

await step('no page errors', async () => {
  must(app.problems.length === 0, app.problems.slice(0, 5).join('\n'));
});

await app.kill();
const failed = results.filter((r) => r[0] === 'FAIL').length;
console.log(`\n${results.length - failed}/${results.length} steps ok`);
process.exit(failed ? 1 : 0);
