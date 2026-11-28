"""Stage the built market packages into a hub checkout's Apps_market so its developer mode
installs exactly what a market install gets.

Since hub 2.0 every Python app runs from a deployment generation that holds only the app folder,
its category's root files and `_*` folders, and the catalog-root runtime_bootstrap.py. The hub
refuses a catalog behind a symlink or junction, so `Apps_market` cannot point at this repo.
This script copies each package's contents (dist/<id>.zip, built by package_apps.py) into
`<hub>/Apps_market/<category>/<id>/`, replacing only those app folders.

Usage:
    python .github/scripts/package_apps.py          # builds dist/*.zip (and rewrites market.json)
    python dev-tools/stage_hub_catalog.py ..\\contextup [app_id ...]

Then, in the hub, turn on developer mode (it reads Apps_market as the marketplace source) and
install the app. The install runs the app's self-test (execution.self_test) before it goes live.
"""
from __future__ import annotations

import argparse
import json
import shutil
import sys
import zipfile
from pathlib import Path

REPO = Path(__file__).resolve().parents[1]


def _is_reparse(path: Path) -> bool:
    return path.is_symlink() or (path.exists() and path.resolve() != path.absolute())


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("hub_root", type=Path, help="hub checkout (the folder with Apps_market)")
    parser.add_argument("apps", nargs="*", help="app ids to stage (default: every package in dist/)")
    args = parser.parse_args()

    catalog = (args.hub_root / "Apps_market").absolute()
    if not catalog.is_dir():
        print(f"error: {catalog} does not exist", file=sys.stderr)
        return 1
    if _is_reparse(catalog):
        print(f"error: {catalog} is a link; the hub refuses linked catalogs. Make it a real folder.", file=sys.stderr)
        return 1

    registry = {entry["id"]: entry for entry in json.loads((REPO / "market.json").read_text(encoding="utf-8"))}
    zips = sorted((REPO / "dist").glob("*.zip"))
    if args.apps:
        zips = [z for z in zips if z.stem in set(args.apps)]
        missing = set(args.apps) - {z.stem for z in zips}
        if missing:
            print(f"error: no package in dist/ for {', '.join(sorted(missing))}", file=sys.stderr)
            return 1
    if not zips:
        print("error: dist/ has no packages; run .github/scripts/package_apps.py first", file=sys.stderr)
        return 1

    for package in zips:
        entry = registry.get(package.stem)
        if entry is None:
            print(f"skip {package.name}: not in market.json")
            continue
        target = catalog / entry["category"] / entry["id"]
        if catalog not in target.parents:
            print(f"error: {target} escapes {catalog}", file=sys.stderr)
            return 1
        if target.exists():
            shutil.rmtree(target)
        target.mkdir(parents=True)
        with zipfile.ZipFile(package) as zf:
            zf.extractall(target)
        print(f"staged {entry['category']}/{entry['id']} v{entry['version']} -> {target}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
