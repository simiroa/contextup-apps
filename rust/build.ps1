<#
.SYNOPSIS
  Builds the native (Rust + Tauri) apps into rust/target/release/<app>.exe and smoke-tests each one.

.DESCRIPTION
  Uses the Tauri CLI so every exe embeds its built web UI (a plain `cargo build` leaves it pointing
  at the dev server). After a build the exe is started with CTX_SELF_TEST=1 and must exit 0.
  package_apps.py then copies each exe into its app's market zip (manifest "native_build").

.EXAMPLE
  ./rust/build.ps1                       # every app under rust/apps
  ./rust/build.ps1 -App youtube_downloader
#>
param([string[]] $App)

$ErrorActionPreference = 'Stop'
$root = $PSScriptRoot

# rustup installs into ~/.cargo/bin; a shell opened before the install may not have it on PATH.
$cargoBin = Join-Path $env:USERPROFILE '.cargo\bin'
if (-not (Get-Command cargo -ErrorAction SilentlyContinue) -and (Test-Path $cargoBin)) {
    $env:PATH = "$cargoBin;$env:PATH"
}

Push-Location $root
try {
    pnpm install --frozen-lockfile
    if ($LASTEXITCODE) { throw 'pnpm install failed' }

    $apps = Get-ChildItem (Join-Path $root 'apps') -Directory |
        Where-Object { Test-Path (Join-Path $_.FullName 'src-tauri\tauri.conf.json') }
    if ($App) { $apps = $apps | Where-Object { $App -contains $_.Name } }
    if (-not $apps) { throw "No native app matched: $App" }

    foreach ($a in $apps) {
        Write-Host "== building $($a.Name)"
        Push-Location $a.FullName
        try {
            pnpm tauri build --no-bundle
            if ($LASTEXITCODE) { throw "build failed: $($a.Name)" }
        } finally { Pop-Location }

        $exe = Join-Path $root "target\release\$($a.Name).exe"
        if (-not (Test-Path $exe)) { throw "missing $exe after the build" }
        $env:CTX_SELF_TEST = '1'
        try {
            $p = Start-Process -FilePath $exe -PassThru -Wait -NoNewWindow
            if ($p.ExitCode -ne 0) { throw "self-test failed: $($a.Name) exited $($p.ExitCode)" }
        } finally { Remove-Item Env:CTX_SELF_TEST }
        $mb = [math]::Round((Get-Item $exe).Length / 1MB, 1)
        Write-Host "== $($a.Name).exe ok ($mb MB)"
    }
} finally { Pop-Location }
