# Handover, 2026-11-30

The state of `contextup-apps` and the hub (`simiroa/contextup`) when this PC's work stopped. Read this first, then the brief for the piece you take. The owner speaks Korean; reply in Korean.

## Where things stand

- **Released.** `main` in both repos is pushed.
  - Apps: market release `assets-33` (run 46302516854) shipped 9 zips, including the 4 Rust + Tauri apps: `youtube_downloader` 2.0.0, `versus_up` 3.1.0, `local_servers` 2.0.0, `auto_lod` 2.0.0.
  - Hub: `main` is at 55a72f4 (the Qt shell). No hub tag was pushed.
- **Users are broken right now.** Every market user runs hub v1.9.0, which lacks the `contextup` runtime that the 5 Python apps now import (marigold_pbr, subtitle_qc, audio_toolbox, doc_scan, rigreader_vectorizer). The owner chose to release anyway. The fix is a signed hub v2.x release, which is blocked: no release signing key exists on this PC or in CI. Custody of the key is the owner's call; never run `ReleaseSigner provision`.
- **Hub CI is red** on `main`, with the same 5 failures as before the shell work: 3 Host tests, 1 run-delegation test, 1 sandbox short-path test. Hub `main` still has the temporary diagnostic-log commit b324e81, which should be reverted.
- **Never verified anywhere:**
  - installing the native apps through a real hub (the owner was asked to try);
  - the first-run download of yt-dlp and Deno into an empty Externals.

## Rules that still hold

- Native apps follow `agent-docs/native-apps.md`. Placement rules are in `agent-docs/app-placement.md`.
- Pushing `main` with app folder changes publishes a market release to all users. Ask before you push.
- Ask before any download over 20 MB.
- Never open real file dialogs, Explorer windows or browser tabs on the owner's screen in automated tests.
- `marigold_pbr` and `audio_toolbox` stay Python. `monitor_widget` is wave 3: a Rust rewrite in this repo.

## Wave 2 (in progress on this PC, not pushed)

Each piece lives on a local branch from `main`, worked in `.claude/worktrees/<name>`.

All three are implemented, verified and committed, with no `wip:` commits. What is left is merging, re-checking on the merged tree, and the owner's open questions listed in each brief.

| Piece | Branch, last commit | Brief |
|---|---|---|
| `doc_scan` 2.0.0: OpenCV → imageproc, corner editing in the web view | `claude/doc-scan-rust-7c4241`, 7f836d4 | `doc_scan.md` |
| `vectorizer` 1.0.0: a new app that replaces `rigreader_vectorizer` (the owner decided a concept change) | `claude/rigreader-rust-6e99d2`, 137dec0 | `vectorizer.md` |
| `subtitle_qc` 2.0.0: faster-whisper → whisper-rs, CPU-only build | `claude/subtitle-qc-rust-05f504`, 0c4e4b6 | `subtitle_qc.md` |

- `notes/` holds each session's merge notes: shared files touched and where they overlap.
- `doc_scan-tools/` holds doc_scan's photo generator and CDP end-to-end test. Its brief refers to it as `doc_scan-tools/`. The other two apps keep their test tools in their branch under `rust/apps/<app>/e2e/`.
- subtitle_qc still has one code step left: remove the preselected `small` model. See its checklist.
- These branches exist only on this PC unless they are pushed.
- When merging them: conflicts are expected only in the `rust/Cargo.toml` members list, both lock files, `market.json` and the docs.
  - For the lock files, take one side, let `cargo metadata` and `pnpm install` add the rest, then check that every version each branch was tested with survived.
  - Run the full check set: `cargo test --workspace`, `./rust/build.ps1`, `validate_apps.py`, `package_apps.py` (plus `--check-only`), the theme check, and the VersusUp CDP tests if the web shell changed.

## Other open items

1. Hub: revert b324e81, fix the 5 CI failures, then cut a signed v2.x release once the owner sets up the key.
2. Delete the merged remote branches when the owner agrees: `apps-prune`, the hub's `qt-shell-csharp-tokens`, and the old `codex/*` branches.
3. VersusUp: compare capture reading on real shop pages. Prices take KRW since c1cc3fd; the rate is set by the user.
4. auto_lod: the lowest LOD is coarser than pymeshlab's on meshes with many UV islands (documented in its manual).
5. Wave 3: rewrite `monitor_widget` in Rust.
