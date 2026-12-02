// A small DevTools-protocol client for driving the real subtitle_qc.exe (WebView2).
import { spawn } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';

export const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

export async function launch(exe, args, env, profile, { focused = true } = {}) {
  // A profile of its own (never the user's), and a free port: fixed ports can fall inside
  // Windows' reserved ranges. WebView2 writes the port it chose to DevToolsActivePort.
  fs.rmSync(profile, { recursive: true, force: true });
  const child = spawn(exe, args, {
    env: { ...process.env, ...env, WEBVIEW2_USER_DATA_FOLDER: profile, WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS: '--remote-debugging-port=0' },
    stdio: ['ignore', 'ignore', 'pipe'],
  });
  let stderr = '';
  child.stderr.on('data', (d) => (stderr += d));
  let exited = null;
  child.on('exit', (code) => (exited = code));
  let target;
  for (let i = 0; i < 150 && !target; i++) {
    await sleep(200);
    try {
      const port = fs.readFileSync(path.join(profile, 'EBWebView', 'DevToolsActivePort'), 'utf8').split('\n')[0].trim();
      const list = await (await fetch(`http://127.0.0.1:${port}/json`)).json();
      target = list.find((t) => t.type === 'page' && t.webSocketDebuggerUrl);
    } catch {}
  }
  if (!target) {
    child.kill();
    throw new Error('no debug target; stderr: ' + stderr);
  }
  const ws = new WebSocket(target.webSocketDebuggerUrl);
  await new Promise((res, rej) => {
    ws.onopen = res;
    ws.onerror = rej;
  });
  let id = 0;
  const pending = new Map();
  const problems = [];
  ws.onmessage = (m) => {
    const msg = JSON.parse(m.data);
    if (msg.id && pending.has(msg.id)) {
      pending.get(msg.id)(msg);
      pending.delete(msg.id);
    } else if (msg.method === 'Runtime.exceptionThrown') {
      problems.push(msg.params.exceptionDetails.exception?.description ?? msg.params.exceptionDetails.text);
    } else if (msg.method === 'Runtime.consoleAPICalled' && ['error', 'warning'].includes(msg.params.type)) {
      problems.push(msg.params.args.map((a) => a.value ?? a.description).join(' '));
    } else if (msg.method === 'Log.entryAdded' && msg.params.entry.level === 'error') {
      problems.push('log: ' + msg.params.entry.text + ' ' + (msg.params.entry.url ?? ''));
    }
  };
  const send = (method, params = {}) =>
    new Promise((resolve, reject) => {
      const n = ++id;
      pending.set(n, (msg) => (msg.error ? reject(new Error(msg.error.message)) : resolve(msg.result)));
      ws.send(JSON.stringify({ id: n, method, params }));
    });
  await send('Runtime.enable');
  await send('Page.enable');
  await send('Log.enable');
  // Behave as the user's focused window even when another window has the OS focus; without it
  // Chromium sends no focus or blur events.
  if (focused) await send('Emulation.setFocusEmulationEnabled', { enabled: true });

  const evaluate = async (expression) => {
    const r = await send('Runtime.evaluate', { expression, awaitPromise: true, returnByValue: true, userGesture: true });
    if (r.exceptionDetails) throw new Error(r.exceptionDetails.exception?.description ?? r.exceptionDetails.text);
    return r.result.value;
  };

  const waitFor = async (expression, what, ms = 8000) => {
    const end = Date.now() + ms;
    for (;;) {
      if (await evaluate(expression)) return;
      if (Date.now() > end) throw new Error(`timed out waiting for ${what ?? expression}\n--- page:\n${await evaluate('document.body.innerText.slice(0, 2500)')}`);
      await sleep(100);
    }
  };

  await sleep(800);
  await evaluate(`window.__t = {
    byText: (sel, text) => [...document.querySelectorAll(sel)].find((e) => e.innerText.trim() === text) ?? [...document.querySelectorAll(sel)].find((e) => e.innerText.includes(text)),
    click: (sel, text) => { const e = text === undefined ? document.querySelector(sel) : window.__t.byText(sel, text); if (!e) throw new Error('no element ' + sel + ' ' + (text ?? '')); if (e.disabled) throw new Error('disabled ' + sel + ' ' + (text ?? '')); e.click(); return true; },
    set: (sel, value) => { const e = document.querySelector(sel); if (!e) throw new Error('no element ' + sel); e.focus(); e.value = value; e.dispatchEvent(new Event('input', { bubbles: true })); e.dispatchEvent(new Event('change', { bubbles: true })); return true; },
  }`);

  return {
    evaluate,
    waitFor,
    send,
    text: () => evaluate('document.body.innerText'),
    click: (sel, text) => evaluate(`window.__t.click(${JSON.stringify(sel)}${text === undefined ? '' : ', ' + JSON.stringify(text)})`),
    set: (sel, value) => evaluate(`window.__t.set(${JSON.stringify(sel)}, ${JSON.stringify(value)})`),
    shot: async (file) => {
      const r = await send('Page.captureScreenshot', { format: 'png' });
      fs.writeFileSync(file, Buffer.from(r.data, 'base64'));
    },
    size: (width, height) => send('Emulation.setDeviceMetricsOverride', { width, height, deviceScaleFactor: 1, mobile: false }),
    problems,
    stderr: () => stderr,
    exited: () => exited,
    // Close the way a user does, so the close handler runs.
    closeWindow: async () => {
      await evaluate(`(() => { window.__TAURI_INTERNALS__.invoke('plugin:window|close', { label: 'main' }); return true; })()`);
      for (let i = 0; i < 50 && exited === null; i++) await sleep(100);
      return exited;
    },
    kill: async () => {
      try {
        ws.close();
      } catch {}
      if (exited === null) child.kill();
      await sleep(500);
    },
  };
}

/**
 * Answer every file dialog and every "open folder" from the page, so nothing can appear on the
 * screen. Proven with commands that open nothing before anything is clicked.
 */
export async function stubDesktop(app) {
  const ok = await app.evaluate(`(async () => {
    const real = window.fetch;
    window.__dialogs = [];
    window.__revealed = [];
    window.__answer = null;
    const reply = (value) => Promise.resolve(new Response(JSON.stringify(value), { status: 200, headers: { 'Content-Type': 'application/json', 'Tauri-Response': 'ok' } }));
    window.fetch = (url, options) => {
      const target = decodeURIComponent(String(url));
      if (target.includes('plugin:dialog')) {
        window.__dialogs.push(target.split('/').pop() + ' ' + (options && options.body ? String(options.body) : ''));
        return reply(window.__answer);
      }
      if (target.endsWith('/reveal_folder')) {
        window.__revealed.push(String(options && options.body));
        return reply(null);
      }
      return real(url, options);
    };
    window.__answer = 'probe-answer';
    const dialog = await window.__TAURI_INTERNALS__.invoke('plugin:dialog|probe').catch((e) => 'not intercepted: ' + e);
    // A folder that does not exist: even unstubbed, the app would refuse to open it.
    const reveal = await window.__TAURI_INTERNALS__.invoke('reveal_folder', { path: 'Z:\\\\no-such-folder-probe' }).then(() => 'stubbed').catch((e) => 'not intercepted: ' + e);
    window.__answer = null;
    const result = dialog === 'probe-answer' && reveal === 'stubbed' && window.__revealed.length === 1;
    window.__dialogs = [];
    window.__revealed = [];
    return result;
  })()`);
  if (!ok) throw new Error('the dialog/Explorer stub did not take effect: stopping');
}
