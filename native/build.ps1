# Windows x64 portable build. Both runtime downloads are pinned by SHA-256.
param([string]$OutputDirectory = '')
$ErrorActionPreference = 'Stop'
$root = [System.IO.Path]::GetDirectoryName($PSScriptRoot)
$engine = Join-Path $PSScriptRoot 'crates/engine'
$vision = Join-Path $PSScriptRoot 'crates/vision'
$output = if ($OutputDirectory) { [System.IO.Path]::GetFullPath($OutputDirectory) } else { Join-Path $root 'dist/GazChess-Rust' }
$licenses = Join-Path $output 'licenses'
$stockfish = Join-Path $output 'engine'

if (!(Get-Command cargo -ErrorAction SilentlyContinue)) {
    $env:PATH = "$(Join-Path $env:USERPROFILE '.cargo/bin');$env:PATH"
}
& (Join-Path $engine 'provision.ps1')
& (Join-Path $vision 'fetch-runtime.ps1')

Push-Location -LiteralPath $PSScriptRoot
try {
    cargo build --locked --release --manifest-path (Join-Path $PSScriptRoot 'Cargo.toml') --target-dir (Join-Path $PSScriptRoot 'target')
    if ($LASTEXITCODE -ne 0) { throw 'GazChess release build failed' }
} finally {
    Pop-Location
}

New-Item -ItemType Directory -Force -Path $licenses, $stockfish | Out-Null
Copy-Item -LiteralPath (Join-Path $PSScriptRoot 'target/release/gazchess.exe') -Destination (Join-Path $output 'GazChess.exe') -Force
Copy-Item -LiteralPath (Join-Path $root 'LICENSE') -Destination $output -Force
Copy-Item -LiteralPath (Join-Path $vision 'runtime/onnxruntime.dll') -Destination $output -Force
Copy-Item -LiteralPath (Join-Path $vision 'runtime/LICENSE') -Destination (Join-Path $licenses 'LICENSE-onnxruntime.txt') -Force
Copy-Item -LiteralPath (Join-Path $vision 'runtime/ThirdPartyNotices.txt') -Destination $licenses -Force
Copy-Item -LiteralPath (Join-Path $vision 'assets/LICENSE-fenshot.txt') -Destination $licenses -Force
Get-ChildItem -LiteralPath (Join-Path $engine 'runtime') -Force |
    Copy-Item -Destination $stockfish -Recurse -Force
& (Join-Path $PSScriptRoot 'rust-notices.ps1') -Destination (Join-Path $licenses 'rust')

foreach ($file in @('GazChess.exe', 'onnxruntime.dll', 'LICENSE', 'licenses/LICENSE-onnxruntime.txt',
        'licenses/rust/dependencies.csv', 'licenses/rust/notices.txt',
        'licenses/ThirdPartyNotices.txt', 'licenses/LICENSE-fenshot.txt', 'engine/stockfish.exe',
        'engine/Copying.txt', 'engine/AUTHORS', 'engine/scripts/net.sh', 'engine/src/Makefile')) {
    if (!(Test-Path -LiteralPath (Join-Path $output $file) -PathType Leaf)) {
        throw "Incomplete GazChess package: missing $file"
    }
}
Write-Host "GazChess ready in $output"
