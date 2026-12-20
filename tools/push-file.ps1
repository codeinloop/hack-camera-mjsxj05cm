<#
  camcam — envia um arquivo do PC pra câmera pelo telnet (sem HTTP, sem SD).
  gzip + base64 transmitido direto num `cat` da câmera (uma sessão só, sem esperar
  prompt por linha) -> uudecode + gunzip -> confere md5.

  .\tools\push-file.ps1 -Local .\target\camapi -Remote /tmp/camapi [-Mode 755]

  O destino é sobrescrito; pra /mnt/data faça backup antes. Área temporária: /tmp/.push.*
  (RAM). Linhas curtas (76) porque o terminal da câmera quebra comandos muito longos.
#>
param(
  [Parameter(Mandatory)][string]$Local,
  [Parameter(Mandatory)][string]$Remote,
  [string]$Mode = '755',
  [string]$CameraIP = '<CAMERA_IP>',
  [int]$Port = 23
)
$ErrorActionPreference = 'Stop'

function Send-Bytes($s, [byte[]]$b) { $s.Write($b, 0, $b.Length); $s.Flush() }
function Send-Line($s, [string]$t) { Send-Bytes $s ([Text.Encoding]::ASCII.GetBytes($t + "`n")) }

# Lê até ficar ocioso; responde a negociação telnet recusando tudo (igual telnet-run.ps1).
function Read-Text($s, [int]$idleMs = 1200, [int]$maxMs = 8000) {
  $buf = New-Object byte[] 4096; $text = New-Object Text.StringBuilder
  $reply = New-Object Collections.Generic.List[byte]
  $start = Get-Date; $last = Get-Date
  while ($true) {
    if ($s.DataAvailable) {
      $n = $s.Read($buf, 0, 4096); $i = 0
      while ($i -lt $n) {
        $b = $buf[$i]
        if ($b -eq 255) {
          $cmd = if ($i + 1 -lt $n) { $buf[$i + 1] } else { 0 }
          if ($cmd -eq 250) {
            $i += 2
            while ($i -lt $n -and -not ($buf[$i] -eq 255 -and ($i + 1 -lt $n) -and $buf[$i + 1] -eq 240)) { $i++ }
            $i += 2; continue
          } elseif ($cmd -in 251, 252, 253, 254) {
            $opt = if ($i + 2 -lt $n) { $buf[$i + 2] } else { 0 }
            $resp = switch ($cmd) { 253 { 252 } 251 { 254 } default { $null } }
            if ($resp -ne $null) { $reply.Add(255); $reply.Add([byte]$resp); $reply.Add([byte]$opt) }
            $i += 3; continue
          } else { $i += 2; continue }
        } else { if ($b -ne 0) { [void]$text.Append([char]$b) }; $i++ }
      }
      if ($reply.Count -gt 0) { Send-Bytes $s $reply.ToArray(); $reply.Clear() }
      $last = Get-Date
    } else { Start-Sleep -Milliseconds 40 }
    if (((Get-Date) - $last).TotalMilliseconds -gt $idleMs) { break }
    if (((Get-Date) - $start).TotalMilliseconds -gt $maxMs) { break }
  }
  $text.ToString()
}

# --- prepara o payload ---
$bytes = [IO.File]::ReadAllBytes((Resolve-Path $Local))
$md5 = ([Security.Cryptography.MD5]::Create().ComputeHash($bytes) | ForEach-Object { $_.ToString('x2') }) -join ''
$ms = New-Object IO.MemoryStream
$gz = New-Object IO.Compression.GZipStream($ms, [IO.Compression.CompressionLevel]::Optimal)
$gz.Write($bytes, 0, $bytes.Length); $gz.Close()
$gzBytes = $ms.ToArray()
$b64 = [Convert]::ToBase64String($gzBytes)
$lines = for ($i = 0; $i -lt $b64.Length; $i += 76) { $b64.Substring($i, [Math]::Min(76, $b64.Length - $i)) }
Write-Host ("local: {0} bytes, gzip {1} bytes, {2} linhas, md5 {3}" -f $bytes.Length, $gzBytes.Length, $lines.Count, $md5)

# --- login ---
$client = New-Object Net.Sockets.TcpClient
$client.Connect($CameraIP, $Port)
$s = $client.GetStream()
Send-Bytes $s ([byte[]](13, 10))
$acc = ''; $sentUser = $false; $deadline = (Get-Date).AddSeconds(12)
while ((Get-Date) -lt $deadline) {
  $acc += Read-Text $s 600 3000
  if (-not $sentUser -and $acc -match '(?i)login:\s*$') { Send-Line $s 'root'; $sentUser = $true; $acc = ''; continue }
  if ($sentUser -and $acc -match '(?i)password:\s*$') { Send-Line $s ''; $acc = ''; continue }
  if ($sentUser -and $acc -match '#\s*$') { break }
}

# --- transmite: cat recebe tudo, Ctrl-D fecha ---
Send-Line $s 'stty -echo; cat > /tmp/.push.b64'
[void](Read-Text $s 500 2000)
$t0 = Get-Date
$all = @('begin-base64 644 /tmp/.push.gz') + $lines + @('====')
for ($i = 0; $i -lt $all.Count; $i += 64) {
  $block = ($all[$i..([Math]::Min($i + 63, $all.Count - 1))] -join "`n") + "`n"
  Send-Bytes $s ([Text.Encoding]::ASCII.GetBytes($block))
  if ($s.DataAvailable) { [void](Read-Text $s 50 200) }
}
Send-Bytes $s ([byte[]](4))          # Ctrl-D = fim do cat
[void](Read-Text $s 1500 30000)
Write-Host ("enviado em {0:N1} s" -f ((Get-Date) - $t0).TotalSeconds)

Send-Line $s ("stty echo; rm -f /tmp/.push.gz; uudecode -o /tmp/.push.gz /tmp/.push.b64 && gunzip -c /tmp/.push.gz > '$Remote' && chmod $Mode '$Remote'; rm -f /tmp/.push.gz /tmp/.push.b64; echo REMOTE_MD5=`$(md5sum '$Remote' | cut -d' ' -f1)")
$out = Read-Text $s 2000 60000
Send-Line $s 'exit'; Start-Sleep -Milliseconds 200; $s.Close(); $client.Close()

if ($out -match 'REMOTE_MD5=([0-9a-f]{32})') {
  if ($Matches[1] -eq $md5) { Write-Host "OK: $Remote md5 $md5"; exit 0 }
  Write-Host "ERRO: md5 diferente (camera $($Matches[1]) / local $md5)"; exit 1
}
Write-Host "ERRO: sem md5 na saida:"; $out; exit 1
