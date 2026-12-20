param([string]$Port = 'COM7', [int]$Start = 0, [int]$Count = 16, [int]$Baud = 115200)
# Read-only backup of the 16 MiB SPI flash through the U-Boot console.
# Per 1 MiB chunk: sf read -> RAM, crc32 on camera, md.l over serial, parse, compare CRC.
# Never erases or writes the flash. Chunks resume: verified chunk files are skipped.
$ErrorActionPreference = 'Stop'
$ChunkSize = 0x100000
$Ram = 0x21000000
$root = '%REPO%\backup'
$chunkDir = Join-Path $root 'chunks'
New-Item -ItemType Directory -Force $chunkDir | Out-Null
$status = Join-Path $root 'status.txt'
function Write-Status([string]$msg) { $line = "$(Get-Date -Format HH:mm:ss) $msg"; Add-Content -Path $status -Value $line; $line }

Add-Type -TypeDefinition @"
using System; using System.Text.RegularExpressions;
public static class Dump {
  static readonly uint[] T = Make();
  static uint[] Make(){ var t=new uint[256]; for(uint i=0;i<256;i++){uint c=i; for(int k=0;k<8;k++) c=(c&1)!=0?0xEDB88320u^(c>>1):c>>1; t[i]=c;} return t; }
  public static uint Crc(byte[] d){ uint c=0xFFFFFFFFu; foreach(var b in d) c=T[(c^b)&0xFF]^(c>>8); return c^0xFFFFFFFFu; }
  static readonly Regex L = new Regex(@"^([0-9a-fA-F]{8}):((?: [0-9a-fA-F]{8}){4})", RegexOptions.Multiline);
  public static byte[] ParseMdl(string text, uint baseAddr, int len, out int lines) {
    var buf = new byte[len]; var seen = new bool[len/16]; lines = 0;
    foreach (Match m in L.Matches(text)) {
      uint a = Convert.ToUInt32(m.Groups[1].Value, 16);
      if (a < baseAddr || a >= baseAddr + (uint)len || (a - baseAddr) % 16 != 0) continue;
      int off = (int)(a - baseAddr);
      var w = m.Groups[2].Value.Trim().Split(' ');
      for (int i = 0; i < 4; i++) { uint v = Convert.ToUInt32(w[i], 16); int o = off + i*4;
        buf[o]=(byte)v; buf[o+1]=(byte)(v>>8); buf[o+2]=(byte)(v>>16); buf[o+3]=(byte)(v>>24); }
      if (!seen[off/16]) { seen[off/16] = true; lines++; }
    }
    return buf;
  }
}
"@

$p = New-Object System.IO.Ports.SerialPort $Port,$Baud,'None',8,'One'
$p.ReadBufferSize = 4MB
$p.Encoding = [System.Text.Encoding]::Latin1
$p.Open()

function Invoke-Cmd([string]$cmd, [int]$timeoutSec, [int]$stallSec = 20) {
  $p.DiscardInBuffer()
  $p.Write("$cmd`r")
  $sb = New-Object System.Text.StringBuilder
  $deadline = (Get-Date).AddSeconds($timeoutSec); $last = Get-Date
  while ((Get-Date) -lt $deadline) {
    $s = $p.ReadExisting()
    if ($s.Length -gt 0) {
      [void]$sb.Append($s); $last = Get-Date
      $n = [Math]::Min(40, $sb.Length)
      if ($sb.ToString($sb.Length - $n, $n) -match "\nSigmaStar # $") { return $sb.ToString() }
    } else {
      if (((Get-Date) - $last).TotalSeconds -gt $stallSec) { throw "stall on '$cmd' after $($sb.Length) chars" }
      Start-Sleep -Milliseconds 20
    }
  }
  throw "timeout on '$cmd' after $($sb.Length) chars"
}

$Sub = 0x10000
$FfBlock = New-Object byte[] $Sub; for ($k = 0; $k -lt $Sub; $k++) { $FfBlock[$k] = 0xFF }
$FfCrc = '{0:x8}' -f [Dump]::Crc($FfBlock)

try {
  # never send a bare Enter at the prompt: U-Boot repeats the last command
  $p.Write([string][char]3); Start-Sleep -Milliseconds 300
  $r = Invoke-Cmd 'version' 5
  $r = Invoke-Cmd 'sf probe 0' 15
  if ($r -notmatch 'Detected') { throw "sf probe failed: $r" }
  Write-Status "start: $r".Trim() | Out-Null

  for ($i = $Start; $i -lt $Start + $Count; $i++) {
    $file = Join-Path $chunkDir ('{0:D2}.bin' -f $i); $crcFile = "$file.crc"
    if ((Test-Path $file) -and (Test-Path $crcFile)) {
      $want = (Get-Content $crcFile).Trim()
      if (('{0:x8}' -f [Dump]::Crc([System.IO.File]::ReadAllBytes($file))) -eq $want) { Write-Status "chunk $i already ok"; continue }
    }
    $off = $i * $ChunkSize; $ok = $false
    for ($try = 1; $try -le 3 -and -not $ok; $try++) {
      $t0 = Get-Date
      $r = Invoke-Cmd ('sf read 0x{0:x} 0x{1:x} 0x{2:x}' -f $Ram, $off, $ChunkSize) 60
      if ($r -notmatch 'Read: OK') { Write-Status "chunk $i try $try sf read failed"; continue }
      $r = Invoke-Cmd ('crc32 0x{0:x} 0x{1:x}' -f $Ram, $ChunkSize) 30
      $m = [regex]::Match($r, '==>\s*([0-9a-fA-F]{8})'); if (-not $m.Success) { Write-Status "chunk $i try $try no crc"; continue }
      $camCrc = $m.Groups[1].Value.ToLower()
      # 64 KiB sub-blocks: skip the serial transfer for erased (all 0xFF) ones
      $bytes = New-Object byte[] $ChunkSize; $lines = 0; $skipped = 0
      for ($j = 0; $j -lt $ChunkSize / $Sub; $j++) {
        $a = $Ram + $j * $Sub
        $r = Invoke-Cmd ('crc32 0x{0:x} 0x{1:x}' -f $a, $Sub) 30
        $sc = [regex]::Match($r, '==>\s*([0-9a-fA-F]{8})').Groups[1].Value.ToLower()
        if ($sc -eq $FfCrc) { [Array]::Copy($FfBlock, 0, $bytes, $j * $Sub, $Sub); $lines += $Sub / 16; $skipped++; continue }
        $r = Invoke-Cmd ('md.l 0x{0:x} 0x{1:x}' -f $a, ($Sub / 4)) 300
        $n = 0
        $part = [Dump]::ParseMdl($r, [uint32]$a, $Sub, [ref]$n)
        [Array]::Copy($part, 0, $bytes, $j * $Sub, $Sub); $lines += $n
      }
      $pcCrc = '{0:x8}' -f [Dump]::Crc($bytes)
      $secs = [int]((Get-Date) - $t0).TotalSeconds
      if ($lines -eq ($ChunkSize / 16) -and $pcCrc -eq $camCrc) {
        [System.IO.File]::WriteAllBytes($file, $bytes); Set-Content -Path $crcFile -Value $camCrc
        $ok = $true; Write-Status ("chunk {0}/{1} ok offset=0x{2:x6} crc={3} {4}s ff_skipped={5}/16" -f ($i + 1), 16, $off, $camCrc, $secs, $skipped)
      } else {
        Write-Status "chunk $i try $try mismatch lines=$lines cam=$camCrc pc=$pcCrc"
      }
    }
    if (-not $ok) { throw "chunk $i failed 3 times" }
  }

  $all = 0..15 | ForEach-Object { Join-Path $chunkDir ('{0:D2}.bin' -f $_) }
  if (@($all | Where-Object { -not (Test-Path $_) }).Count -eq 0) {
    # second pass: re-read each chunk on the camera and compare only the CRC
    $bad = @()
    for ($i = 0; $i -lt 16; $i++) {
      [void](Invoke-Cmd ('sf read 0x{0:x} 0x{1:x} 0x{2:x}' -f $Ram, ($i * $ChunkSize), $ChunkSize) 60)
      $r = Invoke-Cmd ('crc32 0x{0:x} 0x{1:x}' -f $Ram, $ChunkSize) 30
      $c = [regex]::Match($r, '==>\s*([0-9a-fA-F]{8})').Groups[1].Value.ToLower()
      if ($c -ne (Get-Content "$($all[$i]).crc").Trim()) { $bad += $i }
    }
    $out = Join-Path $root "flash-full-$(Get-Date -Format yyyyMMdd-HHmmss).bin"
    $fs = [System.IO.File]::Create($out)
    foreach ($f in $all) { $b = [System.IO.File]::ReadAllBytes($f); $fs.Write($b, 0, $b.Length) }
    $fs.Close()
    $sha = (Get-FileHash $out -Algorithm SHA256).Hash
    Write-Status "DONE $out size=$((Get-Item $out).Length) sha256=$sha reverify_bad=[$($bad -join ',')]"
  } else { Write-Status "partial run finished; missing chunks remain" }
} catch {
  Write-Status "ERROR: $($_.Exception.Message)"
} finally { try { $p.Close() } catch {} }
