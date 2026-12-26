# Sign one or more Windows PE files with Authenticode (SHA-256 + timestamp).
#
# Usage (from the repository root or CI):
#   $env:WINDOWS_CODESIGN_PFX_B64 = "<base64 of .pfx>"
#   $env:WINDOWS_CODESIGN_PASSWORD = "<pfx password>"
#   pwsh scripts/sign-windows.ps1 target\release\notepadpp-rs.exe
#
# If WINDOWS_CODESIGN_PFX_B64 is empty the script logs a notice and succeeds
# (so unsigned local/PR builds keep working). In release CI set the secrets
# WINDOWS_CODESIGN_PFX (base64 .pfx) and WINDOWS_CODESIGN_PASSWORD.
param(
    [Parameter(Mandatory = $true, ValueFromRemainingArguments = $true)]
    [string[]]$Paths
)

$ErrorActionPreference = "Stop"

$b64 = $env:WINDOWS_CODESIGN_PFX_B64
if ([string]::IsNullOrWhiteSpace($b64)) {
    Write-Host "WINDOWS_CODESIGN_PFX_B64 is not set; skipping Authenticode signing."
    exit 0
}

$pfx = Join-Path $env:RUNNER_TEMP ("codesign-" + [guid]::NewGuid().ToString("N") + ".pfx")
try {
    $bytes = [Convert]::FromBase64String($b64)
    [IO.File]::WriteAllBytes($pfx, $bytes)

    $signtool = Get-ChildItem "${env:ProgramFiles(x86)}\Windows Kits\10\bin" `
        -Recurse -Filter signtool.exe -ErrorAction SilentlyContinue |
        Where-Object { $_.FullName -match '\\x64\\signtool\.exe$' } |
        Sort-Object FullName -Descending |
        Select-Object -First 1
    if (-not $signtool) {
        throw "signtool.exe (Windows SDK x64) was not found"
    }

    foreach ($path in $Paths) {
        $resolved = Resolve-Path -Path $path -ErrorAction SilentlyContinue
        if (-not $resolved) {
            throw "file to sign not found: $path"
        }
        foreach ($file in $resolved) {
            Write-Host "Signing $($file.Path)"
            & $signtool.FullName sign /fd SHA256 `
                /tr "http://timestamp.digicert.com" /td SHA256 `
                /f $pfx /p $env:WINDOWS_CODESIGN_PASSWORD $file.Path
            if ($LASTEXITCODE -ne 0) {
                throw "signtool sign failed for $($file.Path)"
            }
            $sig = Get-AuthenticodeSignature -FilePath $file.Path
            if ($sig.Status -ne "Valid") {
                throw "signature verification failed for $($file.Path): $($sig.Status)"
            }
        }
    }
}
finally {
    if (Test-Path $pfx) {
        Remove-Item $pfx -Force -ErrorAction SilentlyContinue
    }
}
