# Speech test clips with known text and known sentence times (Windows TTS + ffmpeg).
param([Parameter(Mandatory)] [string] $OutDir)
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.Speech
$inv = [Globalization.CultureInfo]::InvariantCulture

$en = @(
  'Good morning everyone, and thank you for joining the weekly planning meeting.',
  'Last week we shipped the new installer to a small group of testers.',
  'Two people reported that the progress bar stopped at ninety percent.',
  'We traced the problem to a slow network share and added a retry.',
  'The next item on the agenda is the budget for the third quarter.',
  'Marketing asked for fifteen thousand dollars to run the launch campaign.',
  'I think we should approve half of that now and review it in August.',
  'Sarah will prepare the revised numbers before Friday afternoon.',
  'Finally, the office will be closed on Monday for maintenance.',
  'Thank you all, and see you next week.'
)
$ko = @(
  '안녕하세요, 이번 주 기획 회의에 참석해 주셔서 감사합니다.',
  '지난주에는 새 설치 프로그램을 일부 테스터에게 배포했습니다.',
  '두 분이 진행 막대가 구십 퍼센트에서 멈춘다고 알려 주셨습니다.',
  '느린 네트워크 폴더가 원인이어서 다시 시도하는 기능을 넣었습니다.',
  '다음 안건은 삼 분기 예산입니다.',
  '마케팅 팀은 출시 캠페인에 천오백만 원을 요청했습니다.',
  '절반을 먼저 승인하고 팔월에 다시 검토하면 좋겠습니다.',
  '수정된 숫자는 금요일 오후까지 민수 씨가 준비합니다.',
  '마지막으로 월요일에는 점검 때문에 사무실을 닫습니다.',
  '모두 수고하셨습니다. 다음 주에 뵙겠습니다.'
)

function New-Clip([string] $Name, [string] $Voice, [string[]] $Lines) {
  $work = Join-Path $OutDir "_$Name"
  New-Item -ItemType Directory -Force $work | Out-Null
  $synth = New-Object System.Speech.Synthesis.SpeechSynthesizer
  $synth.SelectVoice($Voice)
  $list = @(); $truth = @(); $t = 0.0; $i = 0
  # 16 kHz mono silence pieces: 1 s between sentences, 4 s once in the middle.
  $gap = Join-Path $work 'gap1.wav'; $long = Join-Path $work 'gap4.wav'
  & ffmpeg -y -v error -f lavfi -i anullsrc=r=16000:cl=mono -t 1 -c:a pcm_s16le $gap
  & ffmpeg -y -v error -f lavfi -i anullsrc=r=16000:cl=mono -t 4 -c:a pcm_s16le $long
  $list += "file 'gap1.wav'"; $t += 1.0
  foreach ($line in $Lines) {
    $raw = Join-Path $work "raw$i.wav"; $part = Join-Path $work "s$i.wav"
    $synth.SetOutputToWaveFile($raw); $synth.Speak($line); $synth.SetOutputToNull()
    & ffmpeg -y -v error -i $raw -ar 16000 -ac 1 -c:a pcm_s16le $part
    $dur = [double]::Parse((& ffprobe -v error -show_entries format=duration -of csv=p=0 $part), $inv)
    $truth += [pscustomobject]@{ start = [math]::Round($t, 3); end = [math]::Round($t + $dur, 3); text = $line }
    $t += $dur
    $list += "file 's$i.wav'"
    if ($i -eq 4) { $list += "file 'gap4.wav'"; $t += 4.0 } else { $list += "file 'gap1.wav'"; $t += 1.0 }
    $i++
  }
  $synth.Dispose()
  $concat = Join-Path $work 'list.txt'
  [IO.File]::WriteAllLines($concat, $list)
  & ffmpeg -y -v error -f concat -safe 0 -i $concat -c:a pcm_s16le (Join-Path $OutDir "$Name.wav")
  $truth | ConvertTo-Json | Set-Content (Join-Path $OutDir "$Name.truth.json") -Encoding utf8
  Write-Host "$Name.wav  $([math]::Round($t,1)) s  $($Lines.Count) sentences"
}

New-Clip 'en' 'Microsoft Zira Desktop' $en
New-Clip 'ko' 'Microsoft Heami Desktop' $ko

# Silent file (the 1.0.3 hang), digital silence and near-silence noise.
& ffmpeg -y -v error -f lavfi -i anullsrc=r=16000:cl=mono -t 12 -c:a pcm_s16le (Join-Path $OutDir 'silent.wav')
& ffmpeg -y -v error -f lavfi -i "anoisesrc=r=16000:a=0.002:c=pink" -t 12 -ac 1 -c:a pcm_s16le (Join-Path $OutDir 'hiss.wav')
