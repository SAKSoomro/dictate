$ErrorActionPreference = "Stop"

$repoRoot = Split-Path -Parent $PSScriptRoot
$modelsDir = Join-Path $repoRoot "assets\models"
New-Item -ItemType Directory -Force -Path $modelsDir | Out-Null

$baseUrl = "https://huggingface.co/TelegramMessenger/TinyASR/resolve/main/models"
$files = @(
    "silero_vad.onnx.gz",
    "tinylid.bin.gz",
    "en-es-it-pt.tzf.gz"
)

foreach ($file in $files) {
    $dest = Join-Path $modelsDir $file
    if ((Test-Path $dest) -and ((Get-Item $dest).Length -gt 1024)) {
        Write-Host "Already present: $file"
        continue
    }
    Write-Host "Downloading $file..."
    curl.exe --fail --retry 3 --retry-delay 2 -sSL -o "$dest.part" "$baseUrl/$file"
    if ($LASTEXITCODE -ne 0) {
        Remove-Item "$dest.part" -ErrorAction SilentlyContinue
        throw "Failed to download $file"
    }
    Move-Item -Force "$dest.part" $dest
}

Write-Host "All bundled models ready in $modelsDir"
