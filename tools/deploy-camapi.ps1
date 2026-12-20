<#
  camcam — instala/atualiza a camapi na câmera.

  .\tools\deploy-camapi.ps1                   # build + troca o binário + reinicia pelo perp
  .\tools\deploy-camapi.ps1 -NoBuild          # usa o binário já compilado
  .\tools\deploy-camapi.ps1 -InstallKey       # 1ª vez: copia camapi\camapi.key pra câmera (não sobrescreve)
  .\tools\deploy-camapi.ps1 -InstallService   # 1ª vez: cria o serviço perp (camapi\perp\rc.main) e ativa

  Na câmera: binário /mnt/data/bin/camapi (o anterior vai pra /mnt/sdcard/backup/camapi.prev),
  chave /mnt/data/etc/camapi.key (600), serviço /mnt/data/etc/perp/camapi/rc.main.
  A ativação no boot é a linha chmod +t do tools/post_init.sh (deploy separado, com backup).

  Dois cuidados com o telnet: (1) ele ecoa o comando, então as marcas conferidas na saída são
  montadas de um jeito que não aparece no texto do comando ("OK""-X" vira OK-X só ao rodar);
  (2) a sessão fecha depois de ~1,5 s sem saída e mata o que estiver rodando, então gravações
  lentas na flash rodam em segundo plano na câmera e o script espera o resultado num arquivo.
#>
param(
  [switch]$NoBuild,
  [switch]$InstallKey,
  [switch]$InstallService,
  [string]$CameraIP = '<CAMERA_IP>'
)
$ErrorActionPreference = 'Stop'
$root = Split-Path $PSScriptRoot -Parent
$proj = Join-Path $root 'camapi'
$bin = Join-Path $proj 'target\armv7-unknown-linux-musleabihf\release\camapi'
$keyFile = Join-Path $proj 'camapi.key'
$telnet = Join-Path $PSScriptRoot 'telnet-run.ps1'
$push = Join-Path $PSScriptRoot 'push-file.ps1'

function Invoke-Cam([string[]]$cmds) { & $telnet -CameraIP $CameraIP -Commands $cmds | Out-String }

# Comando demorado: roda desanexado na câmera e grava a saída em /tmp/.deploy.out.
function Invoke-CamLong([string]$cmd, [int]$timeoutS = 90) {
  [void](Invoke-Cam @("rm -f /tmp/.deploy.out /tmp/.deploy.part; ( ( $cmd ) </dev/null >/tmp/.deploy.part 2>&1; mv /tmp/.deploy.part /tmp/.deploy.out ) </dev/null >/dev/null 2>&1 &"))
  $deadline = (Get-Date).AddSeconds($timeoutS)
  while ((Get-Date) -lt $deadline) {
    Start-Sleep -Seconds 1
    $out = Invoke-Cam @('[ -f /tmp/.deploy.out ] && { cat /tmp/.deploy.out; echo "FIM""-DEPLOY"; rm -f /tmp/.deploy.out; }')
    if ($out -match 'FIM-DEPLOY') { return $out }
  }
  throw "a camera nao terminou em $timeoutS s: $cmd"
}

function Send-File($local, $remote, $mode) {
  & $push -CameraIP $CameraIP -Local $local -Remote $remote -Mode $mode
  if ($LASTEXITCODE -ne 0) { throw "falhou enviando $local" }
}

if (-not $NoBuild) {
  $env:Path = "$env:USERPROFILE\.cargo\bin;$env:Path"
  Push-Location $proj
  try { cargo cam -q; if ($LASTEXITCODE -ne 0) { throw 'cargo cam falhou' } } finally { Pop-Location }
}
$size = (Get-Item $bin).Length
if ($size -gt 2MB) { throw "binario com $size bytes: parece sem strip (cargo bloat?). Rode cargo cam." }
$md5 = (Get-FileHash $bin -Algorithm MD5).Hash.ToLower()
Write-Host "binario: $size bytes, md5 $md5"

if ($InstallKey) {
  if (-not (Test-Path $keyFile)) { throw "nao achei $keyFile" }
  $has = Invoke-Cam @('echo "TEM-CHAVE=$([ -s /mnt/data/etc/camapi.key ] && echo sim || echo nao)"')
  if ($has -match 'TEM-CHAVE=sim') { Write-Host 'chave: ja existe na camera, mantida' }
  elseif ($has -match 'TEM-CHAVE=nao') {
    Send-File $keyFile '/tmp/camapi.key.new' '600'
    $out = Invoke-CamLong 'mkdir -p /mnt/data/etc && mv /tmp/camapi.key.new /mnt/data/etc/camapi.key && chmod 600 /mnt/data/etc/camapi.key && echo "CHAVE""-OK"'
    if ($out -notmatch 'CHAVE-OK') { throw "chave nao instalada: $out" }
    Write-Host 'chave: instalada em /mnt/data/etc/camapi.key'
  } else { throw "nao deu para ver se a chave existe: $has" }
}

# binário: backup do atual no SD, cópia nova e troca atômica (o processo rodando segue no antigo)
Send-File $bin '/tmp/camapi.new' '755'
$out = Invoke-CamLong ("mkdir -p /mnt/sdcard/backup; [ -f /mnt/data/bin/camapi ] && cp /mnt/data/bin/camapi /mnt/sdcard/backup/camapi.prev; " +
  "rm -f /mnt/data/bin/camapi.tmp; cp /tmp/camapi.new /mnt/data/bin/camapi.tmp && chmod 755 /mnt/data/bin/camapi.tmp && " +
  "mv /mnt/data/bin/camapi.tmp /mnt/data/bin/camapi && rm -f /tmp/camapi.new; " +
  "echo BIN-MD5=`$(md5sum /mnt/data/bin/camapi | cut -d' ' -f1); df -k /mnt/data | tail -1")
if ($out -notmatch "BIN-MD5=$md5") { throw "binario nao confere na camera: $out" }
$free = ([regex]'/dev/mtdblock3\s+\d+\s+\d+\s+(\d+)').Match($out).Groups[1].Value
Write-Host "binario: instalado em /mnt/data/bin/camapi ($free KB livres no DATA)"

if ($InstallService) {
  Send-File (Join-Path $proj 'perp\rc.main') '/tmp/camapi.rc.new' '755'
  $out = Invoke-CamLong ('mkdir -p /mnt/data/etc/perp/camapi && mv /tmp/camapi.rc.new /mnt/data/etc/perp/camapi/rc.main && ' +
    'chmod 755 /mnt/data/etc/perp/camapi/rc.main && chmod +t /mnt/data/etc/perp/camapi && killall -HUP perpd && echo "SERVICO""-OK"')
  if ($out -notmatch 'SERVICO-OK') { throw "servico nao criado: $out" }
  Write-Host 'servico: /mnt/data/etc/perp/camapi criado e ativado'
} else {
  # atualização: derruba o processo; o perp sobe o binário novo
  [void](Invoke-Cam @('P=$(pidof camapi); [ -n "$P" ] && kill $P'))
}

# confere: o perp sobe em ~1 s
$ok = $false
for ($i = 0; $i -lt 15 -and -not $ok; $i++) {
  Start-Sleep -Milliseconds 700
  try { $r = Invoke-RestMethod -TimeoutSec 3 "http://${CameraIP}:8080/v1/health"; $ok = $r.ok } catch { }
}
if (-not $ok) { throw 'camapi nao respondeu em /v1/health depois do deploy' }
Write-Host "OK: camapi respondendo em http://${CameraIP}:8080"
