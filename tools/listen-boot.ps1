param([string]$Port='COM7',[int]$Baud=115200,[double]$Seconds=120)
# Pure listen-only serial capture (sends NOTHING, so U-Boot is not interrupted and boots normally).
# Used to watch the camera boot the patched rootfs and confirm telnetd + capture the wlan0 IP.
$log = "%REPO%\logs\boot-watch-$(Get-Date -Format yyyyMMdd-HHmmss).log"
$fs = [System.IO.File]::Open($log,'Create','Write','Read')
$buf = New-Object byte[] 8192
$p = New-Object System.IO.Ports.SerialPort $Port,$Baud,'None',8,'One'
$p.ReadTimeout = 50
$end = (Get-Date).AddSeconds($Seconds); $total = 0
try {
  while ((Get-Date) -lt $end) {
    if ($Port -notin [System.IO.Ports.SerialPort]::GetPortNames()) { Start-Sleep -Milliseconds 200; continue }
    try {
      if (-not $p.IsOpen) { $p.Open() }
      while ((Get-Date) -lt $end) {
        try { $n = $p.Read($buf,0,8192); if ($n -gt 0) { $fs.Write($buf,0,$n); $fs.Flush(); $total += $n } }
        catch [TimeoutException] {}
      }
    } catch { Start-Sleep -Milliseconds 200; try { $p.Close() } catch {} }
  }
} finally { try { $p.Close() } catch {}; $fs.Close(); "bytes=$total log=$log" }
