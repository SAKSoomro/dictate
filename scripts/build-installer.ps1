param(
    [string]$Version = "0.1.0",
    [switch]$SkipCargoBuild
)

$ErrorActionPreference = "Stop"

$repoRoot = Split-Path -Parent $PSScriptRoot
Push-Location $repoRoot
try {
    & (Join-Path $PSScriptRoot "fetch-models.ps1")

    if (-not $SkipCargoBuild) {
        $dlltool = Get-Command dlltool -ErrorAction SilentlyContinue
        if ($dlltool -and (rustc -vV | Select-String "windows-gnu")) {
            $env:RUSTFLAGS = "-Cdlltool=$($dlltool.Source)"
        }
        cargo build --release
        if ($LASTEXITCODE -ne 0) { throw "cargo build --release failed" }
    }

    $iscc = @(
        (Get-Command iscc -ErrorAction SilentlyContinue | Select-Object -ExpandProperty Source -ErrorAction SilentlyContinue),
        "$env:LOCALAPPDATA\Programs\Inno Setup 6\ISCC.exe",
        "${env:ProgramFiles(x86)}\Inno Setup 6\ISCC.exe",
        "$env:ProgramFiles\Inno Setup 6\ISCC.exe"
    ) | Where-Object { $_ -and (Test-Path $_) } | Select-Object -First 1

    if (-not $iscc) {
        throw "Inno Setup 6 (ISCC.exe) not found. Install it with: winget install JRSoftware.InnoSetup"
    }

    & $iscc "/DAppVersion=$Version" "installer\dictate.iss"
    if ($LASTEXITCODE -ne 0) { throw "ISCC failed" }

    $outFile = Join-Path $repoRoot "dist\Dictate-Setup-$Version.exe"
    Write-Host "Installer built: $outFile"
} finally {
    Pop-Location
}
