# Server SSH sekali pakai untuk tes di Windows. Servernya jalan di WSL (Podman) lewat server.sh,
# lalu key dan config-nya disalin ke %TEMP%\tempest-test dengan path Windows.
#   tests\server.ps1          nyalakan
#   tests\server.ps1 stop     matikan dan bersihkan
param([string]$Action = "start", [string]$Distro = "Ubuntu")
$ErrorActionPreference = "Stop"
$D = Join-Path $env:TEMP "tempest-test"
$script = (Resolve-Path (Join-Path $PSScriptRoot "server.sh")).Path
$wslScript = (& wsl.exe -d $Distro -- wslpath -a ($script -replace '\\', '/')).Trim()
# File .sh bisa ter-checkout dengan CRLF di Windows.
$run = { param($arg) & wsl.exe -d $Distro -- sh -c "sed 's/\r`$//' '$wslScript' > /tmp/tempest-server.sh && sh /tmp/tempest-server.sh $arg" }

if ($Action -eq "stop") {
  & $run stop | Out-Null
  Remove-Item -Recurse -Force $D -ErrorAction SilentlyContinue
  exit 0
}
$remote = (& $run "" | Select-Object -Last 1).Trim()
if ($LASTEXITCODE -ne 0 -or -not $remote) { throw "server tes tidak menyala" }
Remove-Item -Recurse -Force $D -ErrorAction SilentlyContinue
New-Item -ItemType Directory -Force $D | Out-Null
# ssh di Windows menolak key yang bisa dibaca akun lain, jadi folder ini hanya untuk user ini.
$me = [Security.Principal.WindowsIdentity]::GetCurrent().User.Value
icacls $D /inheritance:r /grant:r "*${me}:(OI)(CI)F" "*S-1-5-18:(OI)(CI)F" | Out-Null
foreach ($f in "key.pem", "key.pem.pub", "signed.pem", "signed.pub", "signed-cert.pub", "ca.pub", "rsa.pem") {
  $text = & wsl.exe -d $Distro -- cat "$remote/$f"
  [IO.File]::WriteAllText((Join-Path $D $f), (($text -join "`n") + "`n"))
}
$kh = (Join-Path $D "known_hosts") -replace '\\', '/'
[IO.File]::WriteAllText((Join-Path $D "config"), "Host *`n  UserKnownHostsFile `"$kh`"`n  GlobalKnownHostsFile NUL`n")
$D
