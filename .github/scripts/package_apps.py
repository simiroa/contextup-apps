import os
import json
import zipfile
import zlib
import argparse
import sys

def _read_requirement_lines(path):
    lines = []
    if os.path.exists(path):
        with open(path, 'r', encoding='utf-8-sig') as rf:
            for raw in rf:
                s = raw.strip()
                if s and not s.startswith('#'):
                    lines.append(s)
    return lines

def _merged_requirements(category_path, app_path):
    """Category requirements first, then app-specific, de-duplicated (case-insensitive)."""
    merged, seen = [], set()
    for req in (os.path.join(category_path, 'requirements.txt'),
                os.path.join(app_path, 'requirements.txt')):
        for line in _read_requirement_lines(req):
            key = line.lower()
            if key not in seen:
                seen.add(key)
                merged.append(line)
    return merged

SKIP_DIRS = {"__pycache__", ".pytest_cache"}
SKIP_SUFFIXES = (".pyc", ".pyo")
# The hub refuses any entry whose expanded/compressed ratio exceeds 250 (zip-bomb guard,
# SecureDownloadExtract.PackageTransferLimits). Store such files (e.g. a silent sample.wav) uncompressed.
STORE_ABOVE_RATIO = 100


def _write_file(zipf, full, arcname):
    with open(full, "rb") as f:
        data = f.read()
    method = zipfile.ZIP_DEFLATED
    if data and len(data) / max(len(zlib.compress(data, 6)), 1) > STORE_ABOVE_RATIO:
        method = zipfile.ZIP_STORED
    zipf.write(full, arcname, compress_type=method)


def _write_tree(zipf, src_root, arc_root, skip_top_files=()):
    """Add src_root to the zip under arc_root, without caches."""
    for sub_root, sub_dirs, sub_files in os.walk(src_root):
        sub_dirs[:] = sorted(d for d in sub_dirs if d not in SKIP_DIRS)
        for file in sorted(sub_files):
            if file.endswith(SKIP_SUFFIXES):
                continue
            if sub_root == src_root and file in skip_top_files:
                continue
            full = os.path.join(sub_root, file)
            rel = os.path.relpath(full, src_root)
            _write_file(zipf, full, os.path.join(arc_root, rel) if arc_root else rel)


def _uses_engine(app_path):
    with open(os.path.join(app_path, "main.py"), "r", encoding="utf-8", errors="ignore") as f:
        return '"_engine"' in f.read()


def package_apps(sync_registry_only=False, check_only=False):
    dist_dir = "dist"
    market_file = "market.json"
    repo = os.getenv("GITHUB_REPOSITORY", "simiroa/contextup-apps")
    base_url = f"https://raw.githubusercontent.com/{repo}/main"
    release_url = f"https://github.com/{repo}/releases/latest/download"

    # Categories are top-level folders except for these. rust/ holds native app sources; their
    # market folders (manifest, manual, icon) live in the categories like every other app.
    exclude_dirs = {".git", ".github", "dist", "tmp", "venv", ".gemini", "node_modules", "rust", "target"}
    
    if not sync_registry_only and not check_only:
        if not os.path.exists(dist_dir):
            os.makedirs(dist_dir)

    market_data = []
    
    # Iterate through each directory in current root
    for entry_name in os.listdir("."):
        if not os.path.isdir(entry_name) or entry_name in exclude_dirs or entry_name.startswith("."):
            continue
            
        category = entry_name
        category_path = os.path.join(".", category)
        
        # Look for app folders inside the category
        for app_folder in os.listdir(category_path):
            app_path = os.path.join(category_path, app_folder)
            if not os.path.isdir(app_path):
                continue
                
            manifest_path = os.path.join(app_path, "manifest.json")
            if not os.path.exists(manifest_path):
                continue

            # Accept UTF-8 manifests with or without BOM to avoid CI failures
            # caused by editor-dependent JSON encoding.
            with open(manifest_path, 'r', encoding='utf-8-sig') as f:
                manifest = json.load(f)

            # Tombstones from native SystemC parity removals (folders deleted in same PR when possible)
            if manifest.get("removed") is True:
                print(f"Skipping removed app: {category}/{app_folder}")
                continue

            app_id = manifest.get("id", app_folder)
            version = manifest.get("version", "1.0.0")

            # External payload: the app's zip lives in another repo's Releases
            # (native builds too big to keep in this repo's git history). We
            # publish only the registry entry; no zip is built here.
            external_zip_url = manifest.get("external_zip_url")
            if external_zip_url:
                # The hub's InstallationService.TryValidatePackageDownloadUrl
                # rejects anything that isn't an http(s) .zip at install time;
                # fail here instead so it never reaches a user.
                if not external_zip_url.startswith("https://"):
                    print(f"Error: external_zip_url in {app_path} must use https (got {external_zip_url!r})")
                    exit(1)
                if not external_zip_url.lower().endswith(".zip"):
                    print(f"Error: external_zip_url in {app_path} must point at a .zip asset (got {external_zip_url!r})")
                    exit(1)

            # Native app built in this repo (rust/): the zip is the market folder plus the exe.
            # The hub starts an .exe entry point directly, without a Python environment, so no
            # engine, shared code or requirements go in.
            native_exe = (manifest.get("native_build") or {}).get("exe")
            if native_exe:
                exe_name = os.path.basename(native_exe)
                entry_point = (manifest.get("execution") or {}).get("entry_point", "")
                if not entry_point.replace("\\", "/").endswith("/" + exe_name):
                    print(f"Error: {app_path}: execution.entry_point must be ${{APP_ROOT}}/{exe_name}")
                    exit(1)

            # 1. Validation: manual.md is required
            manual_path = os.path.join(app_path, "manual.md")
            if not os.path.exists(manual_path):
                print(f"Error: Missing manual.md in {app_path}")
                exit(1)

            # 2. Icon URL logic (png preferred over ico)
            icon_name = "icon.png"
            if not os.path.exists(os.path.join(app_path, icon_name)):
                if os.path.exists(os.path.join(app_path, "icon.ico")):
                    icon_name = "icon.ico"
                else:
                    print(f"Warning: No icon found in {app_path}")
            
            icon_url = f"{base_url}/{category}/{app_folder}/{icon_name}"

            # 3. Packaging
            zip_name = f"{app_id}.zip"
            zip_path = os.path.join(dist_dir, zip_name)

            if not sync_registry_only and not check_only and native_exe:
                exe_src = os.path.normpath(native_exe)
                if not os.path.isfile(exe_src):
                    print(f"Error: {app_id} is a native app and {native_exe} is not built. "
                          "Run rust/build.ps1 first (CI does this on Windows before packaging).")
                    exit(1)
                print(f"Packaging native {app_id} v{version}...")
                with zipfile.ZipFile(zip_path, 'w', zipfile.ZIP_DEFLATED) as zipf:
                    _write_tree(zipf, app_path, "", skip_top_files={"requirements.txt"})
                    _write_file(zipf, exe_src, os.path.basename(exe_src))
            elif not sync_registry_only and not check_only and not external_zip_url:
                print(f"Packaging {app_id} v{version}...")
                merged_reqs = _merged_requirements(category_path, app_path)
                app_pyver = os.path.join(app_path, "python_version.txt")
                cat_pyver = os.path.join(category_path, "python_version.txt")
                engine_path = os.path.join(category_path, "_engine")
                if not (os.path.isdir(engine_path) and _uses_engine(app_path)):
                    engine_path = None
                with zipfile.ZipFile(zip_path, 'w', zipfile.ZIP_DEFLATED) as zipf:
                    # Skip the app's own requirements.txt; we write a merged one below.
                    _write_tree(zipf, app_path, "", skip_top_files={"requirements.txt"})
                    # The hub deploys only what the ZIP holds (its catalog copy of the category is
                    # empty on a normal install), so the ZIP carries everything main.py imports from
                    # outside the app folder: the category engine, the shared engine and the
                    # launcher module. main.py prefers <app>/_engine; the app folder is sys.path[0].
                    if engine_path:
                        _write_tree(zipf, engine_path, "_engine")
                    # Always: the hub's own contextup.ui.qt panels import shared._engine too.
                    _write_tree(zipf, os.path.join("shared", "_engine"), os.path.join("shared", "_engine"))
                    zipf.write("runtime_bootstrap.py", "runtime_bootstrap.py")
                    # Merged requirements (category + app) so source-less installs get category packages.
                    if merged_reqs:
                        zipf.writestr("requirements.txt", "\n".join(merged_reqs) + "\n")
                    # If the app has no python_version.txt, fall back to the category's.
                    if not os.path.exists(app_pyver) and os.path.exists(cat_pyver):
                        with open(cat_pyver, 'r', encoding='utf-8-sig') as pf:
                            zipf.writestr("python_version.txt", pf.read())

            # 4. Registry Entry
            entry = {
                "id": app_id,
                "name": manifest.get("name", app_id),
                "description": manifest.get("description", ""),
                "version": version,
                "category": category,
                "icon_url": icon_url,
                "zip_url": external_zip_url or f"{release_url}/{zip_name}"
            }
            market_data.append(entry)

    # Sort deterministically: os.listdir() order is filesystem-dependent, which made
    # --check-only fail spuriously when local and CI runs enumerated apps differently.
    market_data.sort(key=lambda e: (e["category"], e["id"]))

    # Save or Check market.json to root
    if check_only:
        if not os.path.exists(market_file):
            print(f"Error: {market_file} does not exist.")
            sys.exit(1)
        with open(market_file, 'r', encoding='utf-8') as f:
            existing_data = json.load(f)
        if existing_data != market_data:
            print(f"Error: {market_file} is out of sync with actual apps.")
            print("Please run 'python .github/scripts/package_apps.py --sync-registry-only' and commit the changes.")
            sys.exit(1)
        print(f"Success: {market_file} is perfectly in sync.")
    else:
        with open(market_file, 'w', encoding='utf-8') as f:
            json.dump(market_data, f, indent=4, ensure_ascii=False)
            # Add a trailing newline to prevent diff warnings
            f.write('\n')
        print(f"Successfully updated {market_file} with {len(market_data)} apps.")

if __name__ == "__main__":
    parser = argparse.ArgumentParser(description="Package Apps and/or Sync Market Registry")
    parser.add_argument("--sync-registry-only", action="store_true", help="Only update market.json without packaging ZIPs")
    parser.add_argument("--check-only", action="store_true", help="Fail if market.json is out of sync (used for CI PR checks)")
    args = parser.parse_args()
    
    package_apps(sync_registry_only=args.sync_registry_only, check_only=args.check_only)
