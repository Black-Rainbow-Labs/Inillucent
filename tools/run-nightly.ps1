<#
.SYNOPSIS
    Runs the nightly tier and appends the verdict per target to
    tests/nightly-history.tsv.

.DESCRIPTION
    The `nightly` tier holds the long forms: a hundred thousand ledger
    transactions checked against a model and against SQLite, and every published
    release's database read by this build and written for it to read. None of
    them fits in a change's test run, and all of them are the shape of thing
    that stops being true quietly.

    `packaging/nightly.ps1` runs them on a schedule, with every other tier. This
    runs the tier alone, by hand. Both append a row per target to
    `tests/nightly-history.tsv` - the date, the commit, the machine, the target,
    the verdict and how long it took. The file is the answer to "when did this
    last actually pass", which a green run that nobody recorded cannot give.

    `--strict` is always passed. Several nightly suites need something the
    workspace cannot build - the pinned SQLite oracle, a downloaded release
    binary - and they report success when it is absent. Without `--strict` a
    machine with none of them installed would append a month of passes having
    run nothing.

.PARAMETER SkipBuild
    Do not build the runner first. For a second run in the same session.

.EXAMPLE
    pwsh tools/run-nightly.ps1
#>
[CmdletBinding()]
param(
    [switch] $SkipBuild
)

$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot

. (Join-Path $root 'packaging/stage-layout.ps1')
. (Join-Path $root 'packaging/nightly-ledger.ps1')
# `onig_sys` compiles oniguruma with cl.exe, and a scheduled task has no INCLUDE.
Import-MsvcEnvironment | Out-Null

if (-not $SkipBuild) {
    & cargo build --manifest-path (Join-Path $root 'Cargo.toml') -p inillucent-compat `
        --bin inillucent-testrun --features testrun
    if ($LASTEXITCODE -ne 0) { throw 'the runner would not build' }
}

# **Cargo is asked where it put the binary rather than told.** `target/` beside
# the manifest is only the default: a `.cargo/config.toml` can move it to
# another drive, which is what an agent's worktree does to keep its builds off
# the repository, and this script then looked for a runner that was never going
# to be there. `cargo metadata` answers with the directory in use.
$metadata = & cargo metadata --manifest-path (Join-Path $root 'Cargo.toml') --no-deps --format-version 1 |
    ConvertFrom-Json
$target = if ($metadata.target_directory) { $metadata.target_directory } else { Join-Path $root 'target' }
$runner = Join-Path $target 'debug/inillucent-testrun.exe'
if (-not (Test-Path -LiteralPath $runner)) {
    throw "inillucent-testrun is not at $runner. Build it: cargo build -p inillucent-compat --bin inillucent-testrun --features testrun"
}

$targets = Get-NightlyTierTargets -Runner $runner
if (-not $targets) { throw 'the nightly tier selected no targets' }
Write-Host "nightly tier: $($targets -join ', ')"

$logs = Join-Path $root 'target/nightly'
New-Item -ItemType Directory -Force -Path $logs | Out-Null
$stamp = (Get-Date).ToUniversalTime().ToString('yyyyMMdd-HHmmss')
$log = Join-Path $logs "$stamp.log"
$summaryPath = Join-Path $logs "$stamp.json"

$output = & $runner --tier nightly --strict --record --summary $summaryPath 2>&1 | ForEach-Object {
    $text = "$_"
    Write-Host $text
    $text
}
$status = $LASTEXITCODE
[System.IO.File]::WriteAllText($log, ($output -join "`n") + "`n", (New-Object System.Text.UTF8Encoding $false))

if (Test-Path -LiteralPath $summaryPath) {
    # `--record` wrote tests/timings.toml before this reads the tree, and the rows
    # go into tests/nightly-history.tsv. Neither makes the commit dirty: they are
    # this run's own output and not a change to the code it tested.
    $commit = "$(& git -C $root rev-parse --short HEAD)".Trim()
    $ours = @('tests/nightly-history.tsv', 'tests/timings.toml')
    $changed = @(& git -C $root status --porcelain | Where-Object { $_.Trim() } |
        Where-Object { $ours -notcontains $_.Substring(3).Trim() })
    if ($changed.Count -gt 0) { $commit = "$commit-dirty" }
    Add-NightlyLedgerRows -Root $root -Targets $targets -Commit $commit -Summary (Get-Content -LiteralPath $summaryPath -Raw | ConvertFrom-Json)
} else {
    Write-Host 'the runner wrote no summary, so nothing was graded and no row was appended'
}
Write-Host "the run's output is in $log"
exit $status
