<#
.SYNOPSIS
    Reads and appends tests/nightly-history.tsv, the record of when each nightly suite last passed.

.DESCRIPTION
    Dot sourced by `packaging/nightly.ps1`, which runs every tier each night, and by
    `tools/run-nightly.ps1`, which runs the nightly tier alone by hand. Both append the same rows, so
    the code that writes them is here once.

    Each script used to write its own rows, and both got a sharded target wrong. The runner names a
    share `inillucent-compat::nightly::matrix#6/20`, and both looked the target up as
    `inillucent-compat::nightly::matrix`, so a target whose shares failed was recorded as a pass. The
    night of 2026-12-09 stopped eight of the twenty matrix shares and wrote `pass` for the matrix.
#>

# How old the newest row may be before a night with no code change runs the nightly tier anyway.
# `tooling::workload_freshness` fails when the newest row is eight days old, so four days leaves
# three more nights to try again when the machine is off or a night fails.
$NightlyTierMaxAgeDays = 4

function Get-MachineLabel {
    <#
    .SYNOPSIS
        A stable label for this machine that is not its name.

    .DESCRIPTION
        The rule `tests/performance-history.tsv` uses: the first eight hex digits of a digest of the
        machine's name, so one machine keeps its label and the name is not committed.
        `INILLUCENT_MACHINE` overrides it.
    #>
    if ($env:INILLUCENT_MACHINE) { return $env:INILLUCENT_MACHINE }
    $bytes = [System.Text.Encoding]::UTF8.GetBytes([System.Environment]::MachineName)
    $digest = [System.Security.Cryptography.SHA256]::Create().ComputeHash($bytes)
    return "machine-" + (($digest | ForEach-Object { $_.ToString('x2') }) -join '').Substring(0, 8)
}

function Get-TargetVerdict {
    <#
    .SYNOPSIS
        One target's verdict, from the runner's --summary: fail, skipped or pass.

    .DESCRIPTION
        A share's `#6/20` is taken off its name first, so a target is a fail when any of its shares
        failed or was stopped, and skipped when any share lacked a prerequisite and none failed.

    .PARAMETER Summary
        The runner's summary, as an object.

    .PARAMETER Target
        The target as `--list` prints it, with no share.
    #>
    param($Summary, [string] $Target)
    $failed = @(@($Summary.failed) + @($Summary.undetermined) | ForEach-Object { "$_" -replace '#\d+/\d+$', '' })
    if ($failed -contains $Target) { return 'fail' }
    $skipped = @(@($Summary.hollow) + @($Summary.not_evidenced_by_declaration) | Where-Object { $_ } |
        ForEach-Object { "$($_.target)" -replace '#\d+/\d+$', '' })
    if ($skipped -contains $Target) { return 'skipped' }
    return 'pass'
}

function Read-RecordedSeconds {
    <#
    .SYNOPSIS
        How long each target took, from tests/timings.toml, as a hashtable of seconds.

    .PARAMETER Path
        The timings file.
    #>
    param([string] $Path)
    $times = @{}
    if (-not (Test-Path -LiteralPath $Path)) { return $times }
    $current = $null
    foreach ($line in (Get-Content -LiteralPath $Path)) {
        if ($line -match '^\s*target\s*=\s*"(.+)"\s*$') { $current = $Matches[1] }
        elseif ($line -match '^\s*milliseconds\s*=\s*(\d+)\s*$' -and $current) {
            $times[$current] = [math]::Round([double]$Matches[1] / 1000.0, 1)
            $current = $null
        }
    }
    return $times
}

function Add-NightlyLedgerRows {
    <#
    .SYNOPSIS
        Appends one row per nightly tier target to tests/nightly-history.tsv.

    .DESCRIPTION
        `seconds` is written only for a target that passed: a failure's duration is how long it took
        to fail. A sharded target has one time per share in tests/timings.toml, so its row has `-`.

    .PARAMETER Root
        The checkout whose ledger is appended to.

    .PARAMETER Targets
        The nightly tier's targets, from Get-NightlyTierTargets.

    .PARAMETER Summary
        The runner's summary, as an object.

    .PARAMETER Commit
        What the commit column says.
    #>
    param([string] $Root, [string[]] $Targets, $Summary, [string] $Commit)
    $path = Join-Path $Root 'tests/nightly-history.tsv'
    if (-not (Test-Path -LiteralPath $path)) { throw "$path is not there, so the run cannot be recorded" }
    $times = Read-RecordedSeconds -Path (Join-Path $Root 'tests/timings.toml')
    $when = (Get-Date).ToUniversalTime().ToString('yyyy-MM-ddTHH:mm:ssZ')
    $machine = Get-MachineLabel
    # The statement matrix's random layer writes the seed it ran and how many cases, which is what a
    # person needs to replay the run.
    $randomNote = Join-Path $Root '_agent_output/nightly/matrix-random.txt'
    $rows = @(foreach ($target in ($Targets | Sort-Object)) {
        $verdict = Get-TargetVerdict -Summary $Summary -Target $target
        $seconds = if ($verdict -eq 'pass' -and $times.ContainsKey($target)) { $times[$target] } else { '-' }
        $note = '-'
        if ($target -like '*::matrix_random' -and (Test-Path -LiteralPath $randomNote)) {
            $note = (Get-Content -Raw -LiteralPath $randomNote).Trim()
        }
        "$when`t$Commit`t$machine`t$target`t$verdict`t$seconds`t$note"
    })
    if ($rows.Count -eq 0) { return }
    [System.IO.File]::AppendAllText($path, (($rows -join "`n") + "`n"), (New-Object System.Text.UTF8Encoding $false))
    Write-Host "appended $($rows.Count) row(s) to tests/nightly-history.tsv"
}

function Get-NightlyTierTargets {
    <#
    .SYNOPSIS
        The targets the nightly tier selects, as `package::name`.

    .PARAMETER Runner
        The built `inillucent-testrun`.
    #>
    param([string] $Runner)
    return @(& $Runner --tier nightly --list 2>$null | ForEach-Object {
        $fields = @(("$_" -split '\s+') | Where-Object { $_ })
        if ($fields.Count -ge 2 -and $fields[1] -match '::') { $fields[1] }
    })
}

function Test-NightlyTierDue {
    <#
    .SYNOPSIS
        Whether the newest row of the ledger is old enough that the nightly tier has to run again.

    .DESCRIPTION
        True when the newest row is $NightlyTierMaxAgeDays days old or older, and when the ledger has
        no row that can be read. A night with no code change asks this. The nightly used to do
        nothing on such a night however long it went on, and `tooling::workload_freshness` then
        failed every GitHub run from the eighth day, with nothing else red.

    .PARAMETER Path
        The ledger.

    .PARAMETER Now
        The time to measure from, in UTC.
    #>
    param([string] $Path, [datetime] $Now = (Get-Date).ToUniversalTime())
    $newest = $null
    if (Test-Path -LiteralPath $Path) {
        foreach ($line in (Get-Content -LiteralPath $Path)) {
            if ($line -notmatch '^(\d{4}-\d{2}-\d{2}T\d{2}:\d{2}:\d{2})Z\t') { continue }
            $stamp = [datetime]::ParseExact($Matches[1], 'yyyy-MM-ddTHH:mm:ss', [cultureinfo]::InvariantCulture)
            if ($null -eq $newest -or $stamp -gt $newest) { $newest = $stamp }
        }
    }
    if ($null -eq $newest) { return $true }
    return ($Now - $newest).TotalDays -ge $NightlyTierMaxAgeDays
}
