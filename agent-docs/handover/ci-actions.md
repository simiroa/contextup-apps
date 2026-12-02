# Brief: move the apps repo's GitHub Actions off Node 20

For an agent who has not seen the earlier conversation. Report to the owner in Korean.

## Goal

The market release run on 2026-11-30 (run 46302516854) passed, but warned that several actions target Node 20, which is deprecated, and were forced onto Node 24. Update every action in `.github/workflows/` to a current major version that runs on Node 24, without changing what the workflows do.

## Facts (checked 2026-12-01)

Actions in use:

| Workflow | Actions |
|---|---|
| `market-release.yml` (push to `main`) | `actions/checkout@v4`, `pnpm/action-setup@v4`, `actions/setup-node@v4`, `dtolnay/rust-toolchain@stable`, `Swatinem/rust-cache@v2`, `actions/upload-artifact@v4`, `actions/download-artifact@v4`, `actions/setup-python@v5` |
| `native-check.yml` (PRs touching `rust/**`) | `checkout@v4`, `pnpm/action-setup@v4`, `setup-node@v4`, `dtolnay/rust-toolchain@stable`, `Swatinem/rust-cache@v2` |
| `gui-theme-contract.yml` | `checkout@v4`, `setup-python@v5` |
| `market-registry-check.yml` | `checkout@v3`, `setup-python@v4` (oldest) |

- The hub repo (`simiroa/contextup`) pins actions by commit SHA with a version comment, for example `actions/checkout@3d3c42e5aac5ba805825da76410c181273ba90b1 # v7.0.1` and `actions/setup-python@6d4fd22b20465ccc0f7354476588e8df7c9ca0e0 # v7.1.0`. Use the same style here, so the two repos match and a tag move cannot change a release build.
- Look up the current major version and its SHA for each action on GitHub, and read their release notes for breaking changes. Two in particular:
  - The `upload-artifact`/`download-artifact` pair must stay on the same major version.
  - Check the inputs of `pnpm/action-setup`. This repo uses `package_json_file: rust/package.json`.
- The `native` job builds Rust + Tauri apps on `windows-latest`. Then the `release` job on ubuntu downloads the `native-exe` artifact into `rust/target/release` before `package_apps.py` runs. That artifact hand-off must keep working.

## Do

1. Update each `uses:` to a current Node-24 major, pinned by SHA with a `# vX.Y.Z` comment.
2. Keep the steps, inputs, triggers and paths the same, except where a new major renames an input.
3. Test without publishing:
   - Open a PR that touches `.github/workflows/native-check.yml`. It runs on PRs, and also on `workflow_dispatch`.
   - `market-registry-check.yml` and `gui-theme-contract.yml` also run on PRs.
   - Read every run's annotations: no Node 20 warning should be left.
4. **`market-release.yml` only runs on a push to `main`, and its own path is in its trigger.** Merging this change re-runs the release and publishes a new `assets-N` release with the same app versions. It is harmless, but it reaches every user. Tell the owner before merging, or add `workflow_dispatch` to it so it can be checked first, and say which you did.

## Rules

- Work on a branch and a PR. Do not push to `main` yourself.
- Do not change app code, `package_apps.py`, `validate_apps.py` or `rust/build.ps1`.

## Report

The old and new version of each action, the PR link, which runs passed with no Node 20 warning, and what is still unverified (most likely the release job itself, until the merge).
