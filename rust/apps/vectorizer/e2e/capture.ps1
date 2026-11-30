# Window captures of the exe from the extracted zip with the hub's variables, ko and en.
param([string] $Repo, [string] $AppDir, [string] $Work)
$ErrorActionPreference = 'Stop'
if (Test-Path -LiteralPath $Work) { Remove-Item -LiteralPath $Work -Recurse -Force }
$data = Join-Path $Work 'data'
$models = Join-Path $Work 'models'
$appData = Join-Path $Work 'appdata'
$webview = Join-Path $Work 'webview'
New-Item -ItemType Directory -Force $data, $models, $appData, $webview | Out-Null
$realAppData = $env:APPDATA
foreach ($lang in 'ko', 'en') {
    & (Join-Path $Repo 'dev-tools\capture-native-window.ps1') -Exe (Join-Path $AppDir 'vectorizer.exe') -Out (Join-Path $Work "$lang.png") -WaitMs 4000 -Env @{
        CTX_APP_ID = 'vectorizer'; CTX_APP_ROOT = $AppDir; CTX_APP_DATA_DIR = $data; CTX_MODEL_CACHE_DIR = $models
        CTX_LANG = $lang; CTX_THEME = 'dark'; CTX_LOG_SINK = 'host-stderr-json-v1'; CTX_OPERATION_ID = "capture-$lang"
        APPDATA = $appData; WEBVIEW2_USER_DATA_FOLDER = $webview
    }
    $env:APPDATA = $realAppData
}
foreach ($name in 'CTX_APP_ID', 'CTX_APP_ROOT', 'CTX_APP_DATA_DIR', 'CTX_MODEL_CACHE_DIR', 'CTX_LANG', 'CTX_THEME', 'CTX_LOG_SINK', 'CTX_OPERATION_ID', 'WEBVIEW2_USER_DATA_FOLDER') {
    Remove-Item "Env:$name" -ErrorAction SilentlyContinue
}
Get-Content (Join-Path $Work '*.stderr.txt')
"models: $((Get-ChildItem -LiteralPath $models).Count) entries; data: $((Get-ChildItem -LiteralPath $data).Name -join ', ')"
