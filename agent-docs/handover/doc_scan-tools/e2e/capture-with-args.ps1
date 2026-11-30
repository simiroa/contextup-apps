<#
.SYNOPSIS
  Starts a native app exe, saves a PNG of its window, and closes it.

.DESCRIPTION
  Uses PrintWindow with PW_RENDERFULLCONTENT so WebView2 (Tauri) content is included, and runs
  DPI-aware so a scaled display is captured at full size instead of cropped. stderr goes to
  <Out>.stderr.txt (CTXLOG1 lines when CTX_LOG_SINK is set).

.EXAMPLE
  ./dev-tools/capture-native-window.ps1 -Exe rust/target/release/youtube_downloader.exe -Out shot.png `
      -Env @{ CTX_ROOT = '..\contextup'; CTX_LANG = 'ko'; CTX_LOG_SINK = 'host-stderr-json-v1'; CTX_OPERATION_ID = 'test' }
#>
param(
    [Parameter(Mandatory)] [string] $Exe,
    [Parameter(Mandatory)] [string] $Out,
    [int] $WaitMs = 5000,
    [hashtable] $Env = @{},
    [string[]] $ArgumentList = @(),
    [switch] $KeepRunning
)

Add-Type -AssemblyName System.Drawing
Add-Type @"
using System;
using System.Runtime.InteropServices;
public static class CaptureWin {
  [StructLayout(LayoutKind.Sequential)] public struct RECT { public int Left, Top, Right, Bottom; }
  [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr h, out RECT r);
  [DllImport("user32.dll")] public static extern bool PrintWindow(IntPtr h, IntPtr hdc, uint flags);
  [DllImport("user32.dll")] public static extern bool SetProcessDPIAware();
}
"@
[void][CaptureWin]::SetProcessDPIAware()

foreach ($k in $Env.Keys) { [Environment]::SetEnvironmentVariable($k, [string]$Env[$k], 'Process') }
$Out = [IO.Path]::GetFullPath($Out)
$errFile = [IO.Path]::ChangeExtension($Out, '.stderr.txt')
$quoted = $ArgumentList | ForEach-Object { '"' + $_ + '"' }
$p = if ($quoted) { Start-Process -FilePath $Exe -ArgumentList $quoted -PassThru -RedirectStandardError $errFile } else { Start-Process -FilePath $Exe -PassThru -RedirectStandardError $errFile }

# The first handle can be a tiny helper window; wait for a real-sized one.
$deadline = (Get-Date).AddMilliseconds($WaitMs + 15000)
$r = New-Object CaptureWin+RECT
do {
    Start-Sleep -Milliseconds 250
    $p.Refresh()
    $ok = $p.MainWindowHandle -ne 0 -and [CaptureWin]::GetWindowRect($p.MainWindowHandle, [ref]$r) -and ($r.Right - $r.Left) -gt 100
} until ($ok -or (Get-Date) -gt $deadline -or $p.HasExited)
if (-not $ok) { Write-Error 'no window appeared'; if (-not $p.HasExited) { $p.Kill() }; exit 1 }

Start-Sleep -Milliseconds $WaitMs
[void][CaptureWin]::GetWindowRect($p.MainWindowHandle, [ref]$r)
$w = $r.Right - $r.Left; $h = $r.Bottom - $r.Top
$bmp = New-Object System.Drawing.Bitmap $w, $h
$g = [System.Drawing.Graphics]::FromImage($bmp)
$hdc = $g.GetHdc()
[void][CaptureWin]::PrintWindow($p.MainWindowHandle, $hdc, 2)
$g.ReleaseHdc($hdc); $g.Dispose()
$bmp.Save($Out, [System.Drawing.Imaging.ImageFormat]::Png); $bmp.Dispose()
"saved $Out (${w}x${h})"

if (-not $KeepRunning) {
    [void]$p.CloseMainWindow()
    Start-Sleep -Milliseconds 800
    if (-not $p.HasExited) { $p.Kill() }
}
