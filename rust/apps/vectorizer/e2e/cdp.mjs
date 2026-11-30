// A small DevTools-protocol client for driving the real vectorizer.exe (WebView2).
import { spawn } from 'node:child_process';
import fs from 'node:fs';

export const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

export async function launch(exe, args, env, port, userData) {
  const child = spawn(exe, args, {
    env: {
      ...process.env,
      ...env,
      WEBVIEW2_USER_DATA_FOLDER: userData,
      WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS: `--remote-debugging-port=${port}`,
    },
    stdio: ['ignore', 'ignore', 'pipe'],
  });
  let stderr = '';
  child.stderr.on('data', (d) => (stderr += d));
  let exited = false;
  child.on('exit', (code) => (exited = code ?? -1));
  let target;
  for (let i = 0; i < 100 && !target; i++) {
    await sleep(200);
    try {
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
    } else if (msg.method === 'Log.entryAdded' && ['error', 'warning'].includes(msg.params.entry.level)) {
      problems.push(msg.params.entry.text);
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

  const evaluate = async (expression) => {
    const r = await send('Runtime.evaluate', { expression, awaitPromise: true, returnByValue: true });
    if (r.exceptionDetails) throw new Error(r.exceptionDetails.exception?.description ?? r.exceptionDetails.text);
    return r.result.value;
  };
  const waitFor = async (expression, what, ms = 15000) => {
    const end = Date.now() + ms;
    for (;;) {
      if (await evaluate(expression)) return;
      if (Date.now() > end) throw new Error(`timed out waiting for ${what ?? expression}\n--- page:\n${await evaluate('document.body.innerText.slice(0, 2000)')}`);
      await sleep(100);
    }
  };

  await waitFor('!!document.querySelector(".workspace")', 'the app');
  return {
    evaluate,
    waitFor,
    send,
    text: () => evaluate('document.body.innerText'),
    shot: async (file) => {
      const r = await send('Page.captureScreenshot', { format: 'png' });
      fs.writeFileSync(file, Buffer.from(r.data, 'base64'));
    },
    problems,
    stderr: () => stderr,
    exited: () => exited,
    close: async () => {
      try {
        ws.close();
      } catch {}
      child.kill();
      await sleep(600);
    },
  };
}

/** Answer the file dialogs and "open folder" from the page, so no real window can ever open. */
export async function stubNative(app) {
  const ok = await app.evaluate(`(async () => {
    const real = window.fetch;
    window.__calls = [];
    window.__answers = { open: null };
    window.fetch = (url, options) => {
      const target = decodeURIComponent(String(url));
      const reply = (value) => Promise.resolve(new Response(JSON.stringify(value), { status: 200, headers: { 'Content-Type': 'application/json', 'Tauri-Response': 'ok' } }));
      if (target.includes('plugin:dialog|') || target.endsWith('/reveal_folder')) {
        let body = {};
        try { body = JSON.parse(typeof options.body === 'string' ? options.body : new TextDecoder().decode(options.body)); } catch {}
        const command = target.split('/').pop();
        window.__calls.push({ command, body });
        if (command === 'plugin:dialog|open') return reply(window.__answers.open);
        return reply(command === 'reveal_folder' ? null : 'stubbed');
      }
      return real(url, options);
    };
    const probe = await window.__TAURI_INTERNALS__.invoke('plugin:dialog|probe').catch((e) => 'not intercepted: ' + e);
    await window.__TAURI_INTERNALS__.invoke('reveal_folder', { path: 'probe-only' }).catch(() => {});
    const seen = window.__calls.map((c) => c.command);
    window.__calls = [];
    return probe === 'stubbed' && seen.includes('reveal_folder') && seen.includes('plugin:dialog|probe');
  })()`);
  if (!ok) throw new Error('the native dialogs cannot be stood in for: stopping before anything could open one');
}
