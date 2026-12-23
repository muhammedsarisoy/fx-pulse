# Signs the release build and installs it for the current user.
# Usage: cargo build --release; powershell -ExecutionPolicy Bypass -File scripts\install.ps1
$ErrorActionPreference = "Stop"

$source = Join-Path (Split-Path $PSScriptRoot -Parent) "target\release\fx-pulse.exe"
$installDir = Join-Path $env:LOCALAPPDATA "Programs\FX Pulse"
$target = Join-Path $installDir "FX Pulse.exe"
$subject = "CN=FX Pulse (self-signed)"

if (-not (Test-Path $source)) { throw "Release build not found. Run: cargo build --release" }

# The private key is not exportable and stays in this user's certificate store
$cert = Get-ChildItem Cert:\CurrentUser\My -CodeSigningCert |
    Where-Object { $_.Subject -eq $subject -and $_.NotAfter -gt (Get-Date) } |
    Sort-Object NotAfter -Descending | Select-Object -First 1
if (-not $cert) {
    $cert = New-SelfSignedCertificate -Type CodeSigningCert -Subject $subject `
        -CertStoreLocation Cert:\CurrentUser\My -KeyExportPolicy NonExportable `
        -HashAlgorithm SHA256 -NotAfter (Get-Date).AddYears(10)
}

# Only this app's own copies are closed
$running = @(Get-Process fx-pulse, "FX Pulse" -ErrorAction SilentlyContinue |
    Where-Object { $_.Path -eq $source -or $_.Path -eq $target })
if ($running) {
    $running | Stop-Process -Force
    $running | Wait-Process -Timeout 10
}

New-Item -ItemType Directory -Force $installDir | Out-Null
Copy-Item $source $target -Force
$signature = Set-AuthenticodeSignature -FilePath $target -Certificate $cert -HashAlgorithm SHA256
if (-not $signature.SignerCertificate) { throw "Signing failed: $($signature.StatusMessage)" }

$shell = New-Object -ComObject WScript.Shell
foreach ($folder in "Desktop", "Programs") {
    $link = $shell.CreateShortcut((Join-Path ([Environment]::GetFolderPath($folder)) "FX Pulse.lnk"))
    $link.TargetPath = $target
    $link.WorkingDirectory = $installDir
    $link.Save()
}

# Point an existing startup entry at the installed copy; leave it off if the user turned it off
$runKey = "HKCU:\Software\Microsoft\Windows\CurrentVersion\Run"
if ((Get-ItemProperty $runKey)."FX Pulse") {
    Set-ItemProperty $runKey -Name "FX Pulse" -Value "`"$target`" --hidden"
}

Write-Output "Installed: $target"
Write-Output "Signed by: $($cert.Subject) $($cert.Thumbprint)"
Write-Output "Signature status on this PC: $((Get-AuthenticodeSignature $target).Status)"
