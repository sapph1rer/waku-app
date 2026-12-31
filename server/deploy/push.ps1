# Builds waku-server for Linux on this PC (WSL, Ubuntu 24.04) and installs or updates it on the VPS (Ubuntu 24.04, x86_64).
#   .\server\deploy\push.ps1 root@203.0.113.5
param(
    [Parameter(Mandatory)][ValidatePattern('^[\w.-]+@[\w.:-]+$')][string]$Server,
    [ValidatePattern('^[a-z0-9.-]+$')][string]$Domain = 'waku.ghostrelay.link',
    [ValidateRange(1, 65535)][int]$Port = 22,
    [string]$Key
)
$env:WSL_UTF8 = '1'
$root = Split-Path $PSScriptRoot
wsl.exe -d Ubuntu-24.04 -u root --cd $root -- bash deploy/build.sh
if ($LASTEXITCODE) { throw 'The Linux build failed.' }

$id = if ($Key) { '-i', $Key } else { @() }
$files = "$root\target\linux\waku-server", "$PSScriptRoot\setup.sh", "$PSScriptRoot\waku-server.service", "$PSScriptRoot\waku.caddyfile"
ssh @id -p $Port $Server 'mkdir -p -m 700 waku-setup'
if ($LASTEXITCODE) { throw "Couldn't reach $Server." }
scp @id -q -P $Port $files "${Server}:waku-setup/"
if ($LASTEXITCODE) { throw 'The upload failed.' }
$sudo = if ($Server -like 'root@*') { '' } else { 'sudo ' }
ssh @id -t -p $Port $Server "${sudo}bash waku-setup/setup.sh $Domain"
if ($LASTEXITCODE) { throw 'The setup stopped before the end. See the message above.' }
