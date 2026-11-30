# Vectorizer: checks outside `cargo test`

Run from a temp folder; nothing here writes outside it. Ports 9290-9389 are reserved on the dev PC.

1. Build and package: `./rust/build.ps1 -App vectorizer`, `python .github/scripts/package_apps.py`, unzip `dist/vectorizer.zip`.
2. `python make_inputs.py <work>/inputs <layered RGB PSD> <CMYK PSD>` (Pillow, psd-tools). The layered PSD must trace to more than 20 paths.
3. `node e2e.mjs <app dir> <work>/inputs <work>/run-en 9471 en` and `... <work>/run-ko 9472 ko`: 17 steps over WebView2 remote debugging. File dialogs and "open folder" are answered inside the page (`stubNative`), and the run stops if that cannot be proven.
4. `capture.ps1 -Repo <repo> -AppDir <app dir> -Work <work>/cap`: window captures in ko and en.
5. Tauri creates an empty `%LOCALAPPDATA%\app.contextup.vectorizer`; remove it with `rmdir` afterwards.

Reader checks against real files (read only):

- `VECTORIZER_FILES=<list.txt> cargo test --release -p vectorizer real_ -- --ignored --nocapture`
- Add `VECTORIZER_DUMP=<dir>` to `real_layers_read`, then `python -I compare_render.py <list.txt> <dir>` compares every layer with psd-tools `composite()`.
