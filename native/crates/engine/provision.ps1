# Official x64 universal build, including the embedded NNUE and matching source.
$ErrorActionPreference = 'Stop'
$url = 'https://github.com/official-stockfish/Stockfish/releases/download/sf_19/stockfish-windows-x86-64-universal.zip'
$sha256 = '3c8bf1f9ea66a09350a40df4f632288285ac206d99f33ab5842c408fc30b48a7'
$zip = 'target/sf19.zip'

# Windows tar.exe can lose non-ASCII characters in absolute paths.
Push-Location -LiteralPath $PSScriptRoot
$stage = $null
try {
    New-Item -ItemType Directory -Force -Path 'target', 'runtime' | Out-Null
    if (!(Test-Path -LiteralPath $zip) -or (Get-FileHash -LiteralPath $zip).Hash -ne $sha256) {
        curl.exe --fail --location --silent --show-error --retry 2 -o $zip $url
        if ($LASTEXITCODE -ne 0) { throw 'Failed to download Stockfish 19' }
        if ((Get-FileHash -LiteralPath $zip).Hash -ne $sha256) { throw 'Stockfish SHA-256 mismatch' }
    }

    # Keep Copying.txt, AUTHORS, src/, scripts/ and wiki/ alongside the executable.
    $stage = Join-Path 'target' ([guid]::NewGuid().ToString())
    New-Item -ItemType Directory -Path $stage | Out-Null
    tar.exe -xf $zip -C $stage --strip-components=1
    if ($LASTEXITCODE -ne 0) { throw 'Failed to unpack Stockfish' }
    $unpacked = Join-Path $stage 'stockfish-windows-x86-64-universal.exe'
    foreach ($file in @($unpacked, (Join-Path $stage 'Copying.txt'), (Join-Path $stage 'AUTHORS'),
            (Join-Path $stage 'src/Makefile'), (Join-Path $stage 'scripts/net.sh'))) {
        if (!(Test-Path -LiteralPath $file -PathType Leaf)) { throw "Incomplete Stockfish archive: $file" }
    }

    # The test suite may already be using this exact executable. Replacing a
    # mapped EXE fails on Windows, so only swap it when its contents changed.
    $installed = 'runtime/stockfish.exe'
    if (!(Test-Path -LiteralPath $installed -PathType Leaf) -or
        (Get-FileHash -LiteralPath $installed).Hash -ne (Get-FileHash -LiteralPath $unpacked).Hash) {
        Move-Item -LiteralPath $unpacked -Destination $installed -Force
    }
    Get-ChildItem -LiteralPath $stage -File -Force |
        Where-Object Name -ne 'stockfish-windows-x86-64-universal.exe' |
        Copy-Item -Destination 'runtime' -Force
    foreach ($name in 'src', 'scripts', 'wiki') {
        $next = Join-Path $stage $name
        $current = Join-Path 'runtime' $name
        $previous = Join-Path $stage "previous-$name"
        if (Test-Path -LiteralPath $current) {
            Move-Item -LiteralPath $current -Destination $previous
        }
        try {
            if (Test-Path -LiteralPath $next) {
                Move-Item -LiteralPath $next -Destination $current
            }
        } catch {
            if (Test-Path -LiteralPath $previous) {
                Move-Item -LiteralPath $previous -Destination $current
            }
            throw
        }
    }
    Write-Host "Stockfish 19 ready in $PSScriptRoot/runtime"
} finally {
    try {
        if ($stage -and (Test-Path -LiteralPath $stage)) {
            $resolved = (Resolve-Path -LiteralPath $stage).Path
            $target = (Resolve-Path -LiteralPath 'target').Path
            if ([IO.Path]::GetDirectoryName($resolved) -eq $target) {
                Remove-Item -LiteralPath $resolved -Recurse -Force
            }
        }
    } finally {
        Pop-Location
    }
}
