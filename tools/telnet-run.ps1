param(
  [string]$CameraIP = '<CAMERA_IP>',
  [int]$Port = 23,
  [string]$User = 'root',
  [string]$Pass = '',
  [string[]]$Commands = @('id; uname -a')
)
# Minimal telnet client for the user's own camera on the LAN.
# Handles IAC negotiation (refuses all options), logs in, runs read-only commands.

$ErrorActionPreference = 'Stop'

function Send-Bytes($stream, [byte[]]$b) { $stream.Write($b, 0, $b.Length); $stream.Flush() }
function Send-Line($stream, [string]$s) {
  $bytes = [System.Text.Encoding]::ASCII.GetBytes($s + "`n")
  Send-Bytes $stream $bytes
}

# Read for up to $ms of idle; returns printable text, auto-replying to IAC negotiation.
function Read-Text($stream, [int]$idleMs = 1200, [int]$maxMs = 8000) {
  $buf = New-Object byte[] 4096
  $text = New-Object System.Text.StringBuilder
  $reply = New-Object System.Collections.Generic.List[byte]
  $start = Get-Date
  $lastData = Get-Date
  while ($true) {
    if ($stream.DataAvailable) {
      $n = $stream.Read($buf, 0, 4096)
      $i = 0
      while ($i -lt $n) {
        $b = $buf[$i]
        if ($b -eq 255) {
          # IAC
          $cmd = if ($i + 1 -lt $n) { $buf[$i + 1] } else { 0 }
          if ($cmd -eq 250) {
            # SB ... skip to IAC SE (255,240)
            $i += 2
            while ($i -lt $n -and -not ($buf[$i] -eq 255 -and ($i + 1 -lt $n) -and $buf[$i + 1] -eq 240)) { $i++ }
            $i += 2; continue
          }
          elseif ($cmd -in 251, 252, 253, 254) {
            $opt = if ($i + 2 -lt $n) { $buf[$i + 2] } else { 0 }
            # DO(253)->WONT(252); WILL(251)->DONT(254); refuse everything
            $resp = switch ($cmd) { 253 { 252 } 251 { 254 } default { $null } }
            if ($resp -ne $null) { $reply.Add(255); $reply.Add([byte]$resp); $reply.Add([byte]$opt) }
            $i += 3; continue
          }
          else { $i += 2; continue }
        }
        else {
          if ($b -ne 0) { [void]$text.Append([char]$b) }
          $i++
        }
      }
      if ($reply.Count -gt 0) { Send-Bytes $stream $reply.ToArray(); $reply.Clear() }
      $lastData = Get-Date
    }
    else {
      Start-Sleep -Milliseconds 40
    }
    if (((Get-Date) - $lastData).TotalMilliseconds -gt $idleMs) { break }
    if (((Get-Date) - $start).TotalMilliseconds -gt $maxMs) { break }
  }
  return $text.ToString()
}

$client = New-Object System.Net.Sockets.TcpClient
$client.Connect($CameraIP, $Port)
$stream = $client.GetStream()
$stream.ReadTimeout = 1500

# Prompt-driven login: wait for "login:", send user; if "Password:" appears, send pass;
# stop once we see a shell prompt. Robust to busybox logging straight in with no password.
$acc = ''
$sentUser = $false
$sentPass = $false
$loggedIn = $false
Send-Bytes $stream ([byte[]](13,10))   # nudge a fresh prompt
$deadline = (Get-Date).AddSeconds(12)
while ((Get-Date) -lt $deadline) {
  $chunk = Read-Text $stream 600 3000
  if ($chunk) { $acc += $chunk }
  if (-not $sentUser -and $acc -match '(?i)login:\s*$') { Send-Line $stream $User; $sentUser = $true; $acc=''; continue }
  if ($sentUser -and -not $sentPass -and $acc -match '(?i)password:\s*$') { Send-Line $stream $Pass; $sentPass = $true; $acc=''; continue }
  if ($sentUser -and $acc -match '(#|\$)\s*$') { $loggedIn = $true; break }
  if ($acc -match '(?i)incorrect') { throw "Login incorrect (empty password rejected)" }
}
if (-not $loggedIn) { Send-Line $stream ''; [void](Read-Text $stream 800 3000) }

foreach ($c in $Commands) {
  Write-Output "===== CMD: $c"
  Send-Line $stream $c
  $out = Read-Text $stream 1500 15000
  Write-Output $out
}

Send-Line $stream 'exit'
Start-Sleep -Milliseconds 200
$stream.Close(); $client.Close()
