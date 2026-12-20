param(
  [string]$Port = 'COM7',
  [int]$Baud = 115200,
  [string]$SdName = 'rootfs.bin',          # file name on the camera's SD card
  [uint32]$PartOff = 0x250000,             # ROOTFS partition offset
  [uint32]$PartLen = 0x760000,             # ROOTFS partition length (erase this whole span)
  [uint32]$Ram = 0x21000000,
  [uint32]$ImgLen = 0x667000,              # exact bytes of rootfs-0445-telnet.bin
  [string]$ImgCrc = '9c78a529',            # U-Boot crc32 of that image
  [double]$Minutes = 12,                   # how long to keep trying to reach the prompt
  [switch]$WhatIf                          # reach prompt + load + verify, but DO NOT erase/write
)
# Flash the patched ROOTFS to the camera over U-Boot, reading the image from the SD card.
# Guard: aborts BEFORE erasing unless the image loaded from SD matches ImgLen and ImgCrc exactly.
# Writes nothing but the ROOTFS partition. A full verified backup already exists.
$ErrorActionPreference = 'Stop'
$log = "%REPO%\logs\flash-rootfs-$(Get-Date -Format yyyyMMdd-HHmmss).log"
function Log([string]$m){ $l = "$(Get-Date -Format HH:mm:ss) $m"; Add-Content -Path $log -Value $l; Write-Host $l }

$p = New-Object System.IO.Ports.SerialPort $Port,$Baud,'None',8,'One'
$p.ReadBufferSize = 4MB
$p.Encoding = [System.Text.Encoding]::Latin1

function Invoke-Cmd([string]$cmd,[int]$timeoutSec,[int]$stallSec){
  if (-not $stallSec) { $stallSec = [Math]::Min(25,$timeoutSec) }
  $p.DiscardInBuffer()
  $p.Write("$cmd`r")
  $sb = New-Object System.Text.StringBuilder
  $deadline=(Get-Date).AddSeconds($timeoutSec); $last=Get-Date
  while((Get-Date) -lt $deadline){
    $s=$p.ReadExisting()
    if($s.Length -gt 0){
      [void]$sb.Append($s); $last=Get-Date
      $n=[Math]::Min(40,$sb.Length)
      if($sb.ToString($sb.Length-$n,$n) -match "\nSigmaStar # $"){ return $sb.ToString() }
    } else {
      if(((Get-Date)-$last).TotalSeconds -gt $stallSec){ throw "stall on '$cmd' after $($sb.Length) chars" }
      Start-Sleep -Milliseconds 20
    }
  }
  throw "timeout on '$cmd' after $($sb.Length) chars"
}

$reached=$false
try{
  Log "waiting for $Port; power ON the camera now (log=$log)"
  $end=(Get-Date).AddMinutes($Minutes)
  # reach the U-Boot prompt: reopen the port as the CP2102 appears, spam \r + Ctrl+C
  $tail=''
  while((Get-Date) -lt $end -and -not $reached){
    if($Port -notin [System.IO.Ports.SerialPort]::GetPortNames()){ Start-Sleep -Milliseconds 200; continue }
    try{
      if(-not $p.IsOpen){ $p.Open() }
      while((Get-Date) -lt $end){
        $p.Write("`r"); $p.Write([string][char]3)
        $s=$p.ReadExisting()
        if($s.Length -gt 0){
          $tail=($tail+$s); if($tail.Length -gt 300){ $tail=$tail.Substring($tail.Length-300) }
          if($tail -match 'SigmaStar #|GM #'){ $reached=$true; break }
        }
        Start-Sleep -Milliseconds 5
      }
    } catch { Start-Sleep -Milliseconds 200; try{ $p.Close() }catch{} }
  }
  if(-not $reached){ throw "never reached U-Boot prompt within $Minutes min" }
  Log "prompt reached"
  Start-Sleep -Milliseconds 200; [void]$p.ReadExisting()

  $r=Invoke-Cmd 'version' 6;        Log ("version: "+(($r -split "`n")[1]).Trim())
  $r=Invoke-Cmd 'sf probe 0' 20;    if($r -notmatch 'Detected'){ throw "sf probe failed: $r" }; Log "flash: detected"

  # detect the SD card, retrying (the slot sometimes needs a rescan / a moment)
  $cardOk=$false
  for($t=1; $t -le 8 -and -not $cardOk; $t++){
    [void](Invoke-Cmd 'mmc dev 0' 15)
    $r=Invoke-Cmd 'mmc rescan' 15
    $r2=Invoke-Cmd 'mmcinfo' 15
    $blob = "$r`n$r2"
    if($blob -match '(?i)capacity' -and $blob -notmatch '(?i)Card Detect Fail|Bad device|no card|no mmc'){
      $cardOk=$true
      Log ("mmcinfo: "+(($r2 -split "`n") | Where-Object {$_ -match '(?i)Capacity|Bus Width|Mode|Manufacturer'} | ForEach-Object { $_.Trim() }) -join ' | ')
    } else {
      Log "card not ready (try $t): $((($blob -split "`n") | Where-Object {$_ -match '(?i)Detect|Bad device|no card|error'} | ForEach-Object { $_.Trim() }) -join ' ')"
      Start-Sleep -Seconds 2
    }
  }
  if(-not $cardOk){ throw "SD card not detected by the camera (Card Detect Fail). Power OFF, reseat the microSD firmly in the camera slot, then retry." }
  $r=Invoke-Cmd ("fatls mmc 0") 20; Log ("fatls: "+(($r -split "`n") | Where-Object {$_ -match [regex]::Escape($SdName)} | ForEach-Object { $_.Trim() }) -join ' ; ')

  # load image from SD into RAM
  $r=Invoke-Cmd ("fatload mmc 0 0x{0:x} {1}" -f $Ram,$SdName) 60
  $m=[regex]::Match($r,'(\d+)\s+bytes read'); if(-not $m.Success){ throw "fatload gave no byte count: $r" }
  $got=[uint32]$m.Groups[1].Value
  Log ("fatload: {0} bytes (0x{0:x})" -f $got)
  if($got -ne $ImgLen){ throw ("SD file size 0x{0:x} != expected 0x{1:x}; ABORT before erase" -f $got,$ImgLen) }

  # VERIFY the RAM image BEFORE touching flash
  $r=Invoke-Cmd ("crc32 0x{0:x} 0x{1:x}" -f $Ram,$ImgLen) 40
  $c=[regex]::Match($r,'==>\s*([0-9a-fA-F]{8})').Groups[1].Value.ToLower()
  Log "loaded-image crc32 = $c (expected $ImgCrc)"
  if($c -ne $ImgCrc){ throw "loaded image CRC mismatch; ABORT before erase" }

  if($WhatIf){ Log "WhatIf: image on SD verified in RAM, NOT erasing/writing. Safe to re-run without -WhatIf."; return }

  # point of no return (recoverable from backup): erase then write ROOTFS
  Log ("ERASE 0x{0:x} len 0x{1:x} ..." -f $PartOff,$PartLen)
  $r=Invoke-Cmd ("sf erase 0x{0:x} 0x{1:x}" -f $PartOff,$PartLen) 180 170
  if($r -notmatch 'Erased:\s*OK'){ throw "erase did not report OK: $r" }
  Log "erase OK"
  Log ("WRITE 0x{0:x} <- RAM len 0x{1:x} ..." -f $PartOff,$ImgLen)
  $r=Invoke-Cmd ("sf write 0x{0:x} 0x{1:x} 0x{2:x}" -f $Ram,$PartOff,$ImgLen) 240 230
  if($r -notmatch 'Written:\s*OK'){ throw "write did not report OK: $r" }
  Log "write OK"

  # read flash back into the same RAM buffer and re-verify CRC
  [void](Invoke-Cmd ("sf read 0x{0:x} 0x{1:x} 0x{2:x}" -f $Ram,$PartOff,$ImgLen) 120 110)
  $r=Invoke-Cmd ("crc32 0x{0:x} 0x{1:x}" -f $Ram,$ImgLen) 40
  $c2=[regex]::Match($r,'==>\s*([0-9a-fA-F]{8})').Groups[1].Value.ToLower()
  Log "readback crc32 = $c2 (expected $ImgCrc)"
  if($c2 -ne $ImgCrc){ throw "READBACK MISMATCH after write; do NOT power off, tell the user" }
  Log "DONE flash verified. Power-cycle the camera to boot the patched rootfs; telnet to its IP (root, no password)."
} catch {
  Log "ERROR: $($_.Exception.Message)"
  throw
} finally { try{ $p.Close() }catch{} }
