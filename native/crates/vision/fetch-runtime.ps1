# Windows x64, CPU execution provider. No network access at application startup.
$ErrorActionPreference = 'Stop'
$runtime = Join-Path $PSScriptRoot 'runtime'
$model = Join-Path $PSScriptRoot 'assets/chess-tiles-v2.onnx'
$archive = Join-Path $runtime 'runtime.zip'
$version = '1.32.0'
$name = "onnxruntime-win-x64-$version"
$digest = 'aaa1d04fcf86bd31e84b90bc0cbde80e632bd0720dcc5d8ba05c4fe45c09d127'
$dllDigest = '348c3d29d6995eee37e3451825eaddb7ea7400be3afda6ca2286b12bc775f042'

if ((Get-FileHash -LiteralPath $model -Algorithm SHA256).Hash -ne '883f6a8e639e6d6b6399b3fda0508ad772e3c6f9cefa2e678a13f27b9fa6248d') {
    throw 'Fenshot 0.1.6 model checksum mismatch.'
}
New-Item -ItemType Directory -Force -Path $runtime | Out-Null
if (!(Test-Path -LiteralPath $archive) -or (Get-FileHash -LiteralPath $archive -Algorithm SHA256).Hash -ne $digest) {
    $url = "https://github.com/microsoft/onnxruntime/releases/download/v$version/$name.zip"
    curl.exe --fail --location --retry 2 --output $archive $url
    if ($LASTEXITCODE -ne 0 -or (Get-FileHash -LiteralPath $archive -Algorithm SHA256).Hash -ne $digest) {
        throw 'ONNX Runtime download failed or checksum mismatch.'
    }
}

Add-Type -AssemblyName System.IO.Compression.FileSystem
$zip = [System.IO.Compression.ZipFile]::OpenRead($archive)
try {
    foreach ($path in @('lib/onnxruntime.dll', 'LICENSE', 'ThirdPartyNotices.txt')) {
        $entry = $zip.GetEntry("$name/$path")
        $target = Join-Path $runtime $entry.Name
        # A running development build may have the verified DLL mapped.
        if ($entry.Name -eq 'onnxruntime.dll' -and (Test-Path -LiteralPath $target) -and
            (Get-FileHash -LiteralPath $target -Algorithm SHA256).Hash -eq $dllDigest) {
            continue
        }
        [System.IO.Compression.ZipFileExtensions]::ExtractToFile($entry, $target, $true)
    }
} finally {
    $zip.Dispose()
}
Write-Output "ONNX Runtime $version ready in $runtime"
