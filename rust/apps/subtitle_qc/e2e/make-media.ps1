# The media files e2e.mjs and download.mjs expect. Needs the clips from make-clips.ps1 and ffmpeg.
param([Parameter(Mandatory)] [string] $Clips, [Parameter(Mandatory)] [string] $OutDir)
$ErrorActionPreference = 'Stop'
New-Item -ItemType Directory -Force $OutDir | Out-Null
$en = Join-Path $Clips 'en.wav'
& ffmpeg -y -v error -f lavfi -i testsrc2=s=640x360:r=25 -i $en -shortest -c:v libx264 -preset veryfast -pix_fmt yuv420p -c:a aac "$OutDir\talk.mp4"
& ffmpeg -y -v error -i "$OutDir\talk.mp4" -c:v copy -c:a ac3 "$OutDir\talk.mkv"
& ffmpeg -y -v error -i "$OutDir\talk.mp4" -c:v mpeg4 -q:v 5 -c:a libmp3lame "$OutDir\talk2.avi"
Copy-Item (Join-Path $Clips 'ko.wav') -Destination (Join-Path $OutDir '회의 [1] #2.wav')
Copy-Item (Join-Path $Clips 'silent.wav') -Destination $OutDir
$list = Join-Path $OutDir 'list.txt'
Set-Content $list ((1..12 | ForEach-Object { "file '$((Resolve-Path $en).Path.Replace('\','/'))'" }) -join "`n")
& ffmpeg -y -v error -f concat -safe 0 -i $list -c copy "$OutDir\long.wav"
Remove-Item $list
