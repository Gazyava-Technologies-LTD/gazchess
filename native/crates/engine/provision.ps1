# Official x64 universal build, including the embedded NNUE and matching source.
$ErrorActionPreference = 'Stop'
$url = 'https://github.com/official-stockfish/Stockfish/releases/download/sf_19/stockfish-windows-x86-64-universal.zip'
$sha256 = '3c8bf1f9ea66a09350a40df4f632288285ac206d99f33ab5842c408fc30b48a7'
$zip = 'target/sf19.zip'

# Windows tar.exe can lose non-ASCII characters in absolute paths.
Push-Location -LiteralPath $PSScriptRoot
try {
    New-Item -ItemType Directory -Force -Path 'target', 'runtime' | Out-Null
    if (!(Test-Path -LiteralPath $zip) -or (Get-FileHash -LiteralPath $zip).Hash -ne $sha256) {
        curl.exe --fail --location --silent --show-error --retry 2 -o $zip $url
        if ($LASTEXITCODE -ne 0) { throw 'Failed to download Stockfish 19' }
        if ((Get-FileHash -LiteralPath $zip).Hash -ne $sha256) { throw 'Stockfish SHA-256 mismatch' }
    }

    # Keep Copying.txt, AUTHORS, src/, scripts/ and wiki/ alongside the executable.
    tar.exe -xf $zip -C runtime --strip-components=1
    if ($LASTEXITCODE -ne 0) { throw 'Failed to unpack Stockfish' }
    # The test suite may already be using this exact executable. Replacing a
    # mapped EXE fails on Windows, so only swap it when its contents changed.
    $unpacked = 'runtime/stockfish-windows-x86-64-universal.exe'
    $installed = 'runtime/stockfish.exe'
    if ((Test-Path -LiteralPath $installed -PathType Leaf) -and
        (Get-FileHash -LiteralPath $installed).Hash -eq (Get-FileHash -LiteralPath $unpacked).Hash) {
        Remove-Item -LiteralPath $unpacked -Force
    } else {
        Move-Item -LiteralPath $unpacked -Destination $installed -Force
    }
    Write-Host "Stockfish 19 ready in $PSScriptRoot/runtime"
} finally {
    Pop-Location
}
