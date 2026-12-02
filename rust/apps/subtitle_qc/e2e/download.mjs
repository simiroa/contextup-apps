// Cancel the first model download, check nothing is left, then let it finish. Korean UI.
// Usage: node download.mjs <exe> <work dir> <media dir>
import fs from 'node:fs';
import path from 'node:path';
import { launch, sleep, stubDesktop } from './cdp.mjs';

const [exe, work, mediaSource] = process.argv.slice(2);
const data = path.join(work, 'data');
const models = path.join(work, 'models');
const media = path.join(work, 'media');
fs.rmSync(work, { recursive: true, force: true });
for (const d of [data, models, media]) fs.mkdirSync(d, { recursive: true });
fs.copyFileSync(path.join(mediaSource, 'talk.mp4'), path.join(media, 'talk.mp4'));
fs.writeFileSync(path.join(data, 'settings.json'), JSON.stringify({ model: 'tiny', open_folder_after_run: false }));
const env = { CTX_APP_DATA_DIR: data, CTX_MODEL_CACHE_DIR: models, CTX_LANG: 'ko', CTX_LOG_SINK: 'host-stderr-json-v1', CTX_OPERATION_ID: 'e2e-download', FFMPEG_PATH: 'C:\\ProgramData\\chocolatey\\bin\\ffmpeg.exe' };
// No focus emulation here: the close step must work without any blur event.
const app = await launch(exe, [path.join(media, 'talk.mp4')], env, path.join(work, 'webview'), { focused: false });
const folder = path.join(models, 'whisper.cpp');
const left = () => (fs.existsSync(folder) ? fs.readdirSync(folder) : []);
const status = () => app.evaluate(`document.querySelector('footer .status').innerText`);
let failed = false;
const check = (ok, what) => {
  console.log(`${ok ? 'ok  ' : 'FAIL'} ${what}`);
  failed ||= !ok;
};

await stubDesktop(app);
await app.waitFor(`document.querySelectorAll('li[role=option]').length === 1`, 'listed');
await app.click('footer button', '자막 생성');
let seen = '';
for (let i = 0; i < 600 && !seen; i++) {
  const now = await status();
  if (now.includes('받는 중')) seen = now;
  else await sleep(25);
}
check(!!seen, `download progress shown: ${seen}`);
await app.click('footer button', '취소');
await app.waitFor(`![...document.querySelectorAll('footer button')].at(-1).disabled`, 'idle', 15000);
await sleep(500);
check((await status()) === '취소됨', `status after cancel: ${await status()}`);
check(left().length === 0, `model folder after cancel: [${left().join(', ')}]`);
check(!fs.existsSync(path.join(media, 'talk.en.txt')), 'no transcript written');

await app.click('footer button', '자막 생성');
await app.waitFor(`document.querySelectorAll('.segments li').length >= 9`, 'segments', 180000);
check(left().join() === 'ggml-tiny-q5_1.bin' && fs.statSync(path.join(folder, 'ggml-tiny-q5_1.bin')).size === 32152673, `model folder after a full run: [${left().join(', ')}]`);
await app.waitFor(`document.querySelector('video') && document.querySelector('video').readyState >= 1`, 'video', 15000);
await app.evaluate(`(() => { document.querySelectorAll('.segments .number')[1].click(); document.querySelector('button.more').click(); return true; })()`);
await sleep(900);
await app.shot(path.join(work, 'ko-done.png'));
await app.size(960, 640);
await sleep(600);
await app.shot(path.join(work, 'ko-960.png'));
check(app.problems.length === 0, `page problems: ${app.problems.join(' | ') || 'none'}`);
check(app.stderr().split(/\r?\n/).filter(Boolean).every((l) => l.startsWith('CTXLOG1 {')), 'stderr is all CTXLOG1');
// A line being typed in the list (never blurred) is saved when the window closes.
await app.evaluate(`(() => { const t = document.querySelectorAll('.segments textarea')[0]; t.focus(); t.value = 'Typed and closed.'; return true; })()`);
check((await app.closeWindow()) === 0, 'closed');
const saved = JSON.parse(fs.readFileSync(path.join(media, 'talk.subtitle_qc_session.json'), 'utf8')).generated.segments[0].text;
check(saved === 'Typed and closed.', `list field saved on close: ${saved}`);
await app.kill();
process.exit(failed ? 1 : 0);
