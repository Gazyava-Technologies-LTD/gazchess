# Run the portable GUI, never change the user's clipboard or save a desktop image.
param(
    [ValidateRange(1,10)][int]$Runs = 1,
    [string]$Package = (Join-Path $PSScriptRoot '../dist/GazChess-Rust')
)
$ErrorActionPreference = 'Stop'
$exe = (Resolve-Path -LiteralPath (Join-Path $Package 'GazChess.exe')).Path
$engine = (Resolve-Path -LiteralPath (Join-Path $Package 'engine/stockfish.exe')).Path
$root = Join-Path $PSScriptRoot '../.smoke'
if (Get-Process -Name GazChess -ErrorAction SilentlyContinue | Where-Object Path -eq $exe) {
    throw 'Close the running GazChess widget before the test.'
}
for ($index=1; $index -le $Runs; $index++) {
    $location = Join-Path $root ("native-{0:yyyyMMdd-HHmmssfff}" -f (Get-Date))
    New-Item -ItemType Directory -Force -Path $location | Out-Null
    $log = Join-Path $location 'gazchess-smoke.log'
    $app = $null
    try {
        $app = Start-Process -FilePath $exe -WorkingDirectory $location -ArgumentList '--smoke' -WindowStyle Hidden -PassThru
        $watch = [Diagnostics.Stopwatch]::StartNew()
        $seen = @{}
        while (!$app.HasExited -and $watch.Elapsed.TotalSeconds -lt 50) {
            Start-Sleep -Milliseconds 50
            if (!(Test-Path -LiteralPath $log)) { continue }
            $line = Get-Content -LiteralPath $log -Tail 1 -Encoding UTF8 -ErrorAction SilentlyContinue
            if (!$line -or $line -notmatch '(analysis complete|reply complete)' -or $seen[$line]) { continue }
            $seen[$line] = $true
            $running = Get-Process -Name GazChess,stockfish -ErrorAction SilentlyContinue |
                Where-Object { $_.Id -eq $app.Id -or $_.Path -eq $engine }
            $privateBytes = ($running | Measure-Object -Property PrivateMemorySize64 -Sum).Sum
            $workingSet = ($running | Measure-Object -Property WorkingSet64 -Sum).Sum
            Write-Host ('{0}   private {1:N0} MiB   working set {2:N0} MiB' -f $line,($privateBytes/1MB),($workingSet/1MB))
        }
        if (!$app.HasExited) { throw "Timeout, see $log" }
    } finally {
        if ($app -and !$app.HasExited) {
            try {
                if ($PSVersionTable.PSEdition -eq 'Core') {
                    $app.Kill($true)
                } else {
                    taskkill.exe /PID $app.Id /T /F 2>&1 | Out-Null
                }
            } catch {
                Write-Warning "Could not terminate the widget process tree: $_"
            } finally {
                if (!$app.HasExited) {
                    Stop-Process -InputObject $app -Force -ErrorAction SilentlyContinue
                }
            }
        }
    }
    if (!(Test-Path -LiteralPath $log)) { throw "No log. Check for an existing GazChess instance. Exit code $($app.ExitCode)" }
    Get-Content -LiteralPath $log -Encoding UTF8
    if ($app.ExitCode -ne 0 -or (Get-Content -LiteralPath $log -Tail 1) -notmatch 'SMOKE PASS$') {
        throw "GUI check failed, see $log"
    }
    Start-Sleep -Milliseconds 350
    if (Get-Process -Name stockfish -ErrorAction SilentlyContinue | Where-Object Path -eq $engine) {
        throw "Stockfish process still running after GazChess closed."
    }
}
