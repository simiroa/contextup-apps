# Brief: marigold_pbr 2.1.4 — stop freezing the window

For an agent who has not seen the earlier conversation. Report to the owner in Korean.

## Goal

`ai/marigold_pbr` (Python + PySide6, diffusers/torch, now 2.1.3) generates PBR maps with Marigold. It stays Python; it is not moving to Rust. The window freezes ("응답 없음") for the whole model download and the whole inference run, with no progress and no way to cancel. Fix that, and the options that do not work, and ship it as 2.1.4.

## Facts (checked 2026-12-01)

- `ai/_engine/features/ai/marigold_pbr_qt_app.py`:
  - `_download_models` (about line 363) calls `service.download_models()` on the UI thread.
  - `_run_workflow` (about line 378) does the same with `service.run_workflow()`.
  - Both only call `QApplication.processEvents()` once before blocking, and set a wait cursor.
- `ai/_engine/features/ai/marigold_pbr_service.py`:
  - `run_workflow` (line 164) runs inference in a separate Python process. `_resolve_python` (line 207) finds the interpreter, and the script is `standalone/marigold_inference.py`.
  - So cancel can kill that child process.
- An earlier review found that three options did nothing or raised an error. Find them by reading `marigold_pbr_state.py`, the parameter form in the Qt app, and what `run_workflow` actually passes to the script.
- Apps import the hub runtime as `contextup` (not the old `contexthub`). Do not add old-hub compatibility back. The shell rules are in `agent-docs/gui-runtime-contract.md`. `dev-tools/check-gui-theme-contract.py` must stay at 0 errors.
- The `ai` category is shared with `subtitle_qc`. When `subtitle_qc` 2.0.0 is merged (see `subtitle_qc.md`), `faster-whisper` and `librosa` leave `ai/requirements.txt`, so marigold's zip changes. That change also needs a new marigold version. Check that marigold never imports either package.

## Do

1. Run the download and the inference off the UI thread, with a `QThread` worker, or a `QProcess` for the child.
   - Show progress in the existing status area, with steps and a percent if the script reports them.
   - Add **Cancel**. It kills the child process tree, removes partial outputs, and returns the window to idle.
   - Disable conflicting controls while work runs, and re-enable them on finish, cancel or error.
   - Show errors in the window instead of only in the log.
2. Find the three broken options. Make each one work, or remove it if it cannot work. Say which you did.
3. Set version 2.1.4 in `ai/marigold_pbr/manifest.json` and `market.json`. Note the changes in `ai/marigold_pbr/manual.md` if they show to users.

## Check

- `CTX_SELF_TEST=1` on `ai/marigold_pbr/main.py` with the hub runtime, so it exits 0 and opens no window.
- `python .github/scripts/validate_apps.py`, with 0 errors.
- `python dev-tools/check-gui-theme-contract.py`, with 0 errors.
- `python .github/scripts/package_apps.py --check-only`.
- A real run on one image, only if the models are already on the PC. Ask the owner before any download over 20 MB; the Marigold weights are several GB.
- Never open real file dialogs or Explorer windows on the owner's screen in automated tests.

## Rules

- Commit on your own branch. Do not push or merge.
- Pushing `main` with changes under `ai/` publishes a market release to every user, so leave that to the owner.

## Report

What changed, what was verified, what was not (for example, no real inference run), and which options were fixed or removed.
