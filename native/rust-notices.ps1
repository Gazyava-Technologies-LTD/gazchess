param(
    [Parameter(Mandatory)][string]$Destination,
    [string]$Target = 'x86_64-pc-windows-msvc'
)

$ErrorActionPreference = 'Stop'
$manifest = Join-Path $PSScriptRoot 'Cargo.toml'
$encoding = [Console]::OutputEncoding
try {
    # Windows PowerShell otherwise decodes UTF-8 author names with the OEM code page.
    [Console]::OutputEncoding = [System.Text.UTF8Encoding]::new($false)
    # On a clean machine metadata may need manifests omitted by cargo build.
    $json = cargo metadata --format-version 1 --locked --filter-platform $target --manifest-path $manifest
    if ($LASTEXITCODE -ne 0) { throw "Cannot read the locked dependency graph for $Target" }
    $metadata = $json | ConvertFrom-Json

    # Metadata also resolves optional features of other platforms. Restrict its
    # package list to the active tree, including proc macros and build tools.
    $tree = cargo tree --locked --offline --target $target --manifest-path $manifest --edges normal,build --prefix none --format '{p}'
    if ($LASTEXITCODE -ne 0) { throw "Cannot read the active dependency tree for $Target" }
} finally {
    [Console]::OutputEncoding = $encoding
}

$included = [System.Collections.Generic.HashSet[string]]::new()
foreach ($line in $tree) {
    if ($line -match '^(\S+ v\S+)') { [void]$included.Add($Matches[1]) }
}
$packages = $metadata.packages | Where-Object {
    $_.source -and $included.Contains("$($_.name) v$($_.version)")
}

# Some crates only ship an SPDX declaration. Reuse complete standard license
# texts from this build without carrying over unrelated copyright notices.
$ort = $packages | Where-Object name -eq 'ort' | Select-Object -First 1
$ortDir = [IO.Path]::GetDirectoryName($ort.manifest_path)
$mit = [IO.File]::ReadAllText((Join-Path $ortDir 'LICENSE-MIT'))
$mit = $mit.Substring($mit.IndexOf('Permission is hereby granted'))
$apache = [IO.File]::ReadAllText((Join-Path $ortDir 'LICENSE-APACHE'))
$gpl = [IO.File]::ReadAllText((Join-Path $PSScriptRoot 'crates/engine/runtime/Copying.txt'))

$text = [System.Text.StringBuilder]::new()
[void]$text.AppendLine("GazChess Rust dependencies for $target (includes build tools and proc macros)")
$index = foreach ($pkg in $packages) {
    $dir = [IO.Path]::GetDirectoryName($pkg.manifest_path)
    $label = "$($pkg.name) $($pkg.version)"
    $source = "https://crates.io/crates/$($pkg.name)/$($pkg.version)"
    $authors = $pkg.authors -join ', '
    [void]$text.AppendLine("`n===== $label =====`n$($pkg.license)`n$authors`n$source`n$($pkg.repository)")

    [string[]]$files = @(Get-ChildItem -LiteralPath $dir -File -Recurse | Where-Object {
        $_.Name -match '^(LICEN[CS]ES?|UNLICENSE|COPYING|NOTICE|COPYRIGHT|AUTHORS|THIRD_PARTY|ACKNOWLEDGMENTS)([-_.]|$)' -or
        $_.FullName.Substring($dir.Length + 1) -eq $pkg.license_file
    } | Select-Object -ExpandProperty FullName)
    [Array]::Sort($files, [StringComparer]::Ordinal)
    $names = foreach ($file in $files) {
        $relative = $file.Substring($dir.Length + 1)
        [void]$text.AppendLine("`n--- $relative ---")
        [void]$text.AppendLine([IO.File]::ReadAllText($file))
        $relative
    }
    if (!$files.Count) {
        $names = 'SPDX declaration and standard text'
        if ($pkg.license -match 'Apache-2\.0') {
            [void]$text.AppendLine($apache)
        } elseif ($pkg.license -eq 'GPL-3.0-or-later') {
            [void]$text.AppendLine($gpl)
        } elseif ($pkg.license -eq 'MIT') {
            if ($label -eq 'taffy 0.16.1') {
                $names = 'https://github.com/DioxusLabs/taffy/blob/d0ab9cf7344d702d2d24774d31e5237bde989c14/LICENSE'
                [void]$text.AppendLine("Copyright (c) 2018 Visly Inc.`nCopyright (c) 2026 Taffy Authors`n")
            } else {
                $names = 'Standard MIT text and Cargo authors only. No copyright notice in crate.'
                Write-Warning "$label - $names"
            }
            [void]$text.AppendLine($mit)
        } else {
            $names = 'No bundled license text'
            Write-Warning "$label - $names"
        }
    }
    [pscustomobject]@{
        Name = $pkg.name
        Version = $pkg.version
        License = $pkg.license
        Repository = $pkg.repository
        Source = $source
        Notices = $names -join ', '
    }
}

New-Item -ItemType Directory -Force -Path $Destination | Out-Null
$index | Export-Csv -NoTypeInformation -Encoding UTF8 -LiteralPath (Join-Path $Destination 'dependencies.csv')
[IO.File]::WriteAllText((Join-Path $Destination 'notices.txt'), $text.ToString())
Write-Host "Collected Rust notices for $($index.Count) third-party packages"
