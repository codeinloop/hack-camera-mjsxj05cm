param([double]$Minutes = 10)
# Read-only: spams Enter until the U-Boot prompt shows, then runs only `help` and `version`.
$log = "%REPO%\logs\uboot-$(Get-Date -Format yyyyMMdd-HHmmss).log"
$fs = [System.IO.File]::Open($log,'Create','Write','Read')
$buf = New-Object byte[] 4096
$end = (Get-Date).AddMinutes($Minutes)
$total = 0; $opens = 0; $prompt = $false; $tail = ''

function Read-Into($p, [double]$secs) {
  $stop = (Get-Date).AddSeconds($secs)
  while ((Get-Date) -lt $stop) {
    try { $n = $p.Read($buf,0,4096); if ($n -gt 0) { $fs.Write($buf,0,$n); $fs.Flush(); $script:total += $n } }
    catch [TimeoutException] {}
  }
}

try {
  while ((Get-Date) -lt $end -and -not $prompt) {
    if ('COM7' -notin [System.IO.Ports.SerialPort]::GetPortNames()) { Start-Sleep -Milliseconds 300; continue }
    $p = New-Object System.IO.Ports.SerialPort 'COM7',115200,'None',8,'One'
    $p.ReadTimeout = 20
    try {
      $p.Open(); $opens++
      while ((Get-Date) -lt $end) {
        $p.Write("`r"); $p.Write([char]3)
        try {
          $n = $p.Read($buf,0,4096)
          if ($n -gt 0) {
            $fs.Write($buf,0,$n); $fs.Flush(); $total += $n
            $tail = ($tail + [System.Text.Encoding]::ASCII.GetString($buf,0,$n))
            if ($tail.Length -gt 200) { $tail = $tail.Substring($tail.Length - 200) }
            if ($tail -match 'SigmaStar #|GM #') { $prompt = $true; break }
          }
        } catch [TimeoutException] {}
        Start-Sleep -Milliseconds 5
      }
      if ($prompt) {
        $p.ReadTimeout = 500
        Read-Into $p 1
        $p.Write("help`r");    Read-Into $p 6
        $p.Write("version`r"); Read-Into $p 4
      }
    } catch { Start-Sleep -Milliseconds 200 }
    finally { try { $p.Close() } catch {} }
  }
} finally { $fs.Close(); "bytes=$total opens=$opens prompt=$prompt log=$log" }
