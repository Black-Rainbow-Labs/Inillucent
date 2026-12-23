<#
.SYNOPSIS
    What the nightly writes in tests/nightly-history.tsv, and when that file makes a quiet night run.

.DESCRIPTION
    The first cases use the summary of the night of 2026-12-09, whose stopped matrix shares were
    recorded as a pass. The later ones hold the day at which a night with no code change runs the
    nightly tier, and when that night may replace latest.json.

    Written for Pester 3.4, the version Windows ships, so it runs without installing anything:

        Invoke-Pester packaging/tests
#>

$here = Split-Path -Parent $MyInvocation.MyCommand.Path
. (Join-Path (Split-Path -Parent $here) 'nightly-ledger.ps1')
. (Join-Path (Split-Path -Parent $here) 'nightly-evidence.ps1')

$matrix = 'inillucent-compat::nightly::matrix'
$summary = @'
{
  "failed": ["inillucent-compat::matrix_deep::ddl_table#2/3", "inillucent-compat::nightly::storm_nightly"],
  "undetermined": ["inillucent-compat::nightly::matrix#6/20", "inillucent-compat::nightly::matrix#16/20"],
  "hollow": [{"target": "inillucent-compat::nightly::release_format_history", "missing": ["no release"]}],
  "not_evidenced_by_declaration": [{"target": "inillucent-remote::transport", "missing": ["no openssl"]}]
}
'@ | ConvertFrom-Json

function New-FixtureRoot {
    <#
    .SYNOPSIS
        Makes a folder with a ledger of one row and a timings file, and returns its path.

    .PARAMETER Stamp
        The row's stamp.
    #>
    param([string] $Stamp = '2026-12-09T15:45:23Z')
    $root = Join-Path ([System.IO.Path]::GetTempPath()) ("nightly-ledger-" + [guid]::NewGuid().ToString('N').Substring(0, 8))
    New-Item -ItemType Directory -Path (Join-Path $root 'tests') -Force | Out-Null
    [System.IO.File]::WriteAllText((Join-Path $root 'tests/nightly-history.tsv'),
        "# a comment`nstamp`tcommit`tmachine`ttarget`tverdict`tseconds`tnote`n2026-12-01T00:00:00Z`tabc`tm`tone`tpass`t1`t-`n$Stamp`tabc`tm`tone`tpass`t1`t-`n")
    [System.IO.File]::WriteAllText((Join-Path $root 'tests/timings.toml'),
        "[[timing]]`ntarget = `"inillucent::story_ledger_day_nightly`"`nmilliseconds = 612340`n")
    return $root
}

Describe 'Get-TargetVerdict' {
    It 'is a fail when a share of the target was stopped' {
        Get-TargetVerdict -Summary $summary -Target $matrix | Should Be 'fail'
    }

    It 'does not read a share of one target as another target with a longer name' {
        Get-TargetVerdict -Summary $summary -Target 'inillucent-compat::nightly::matrix_random' | Should Be 'pass'
    }

    It 'is a fail for a failed target with no shares' {
        Get-TargetVerdict -Summary $summary -Target 'inillucent-compat::nightly::storm_nightly' | Should Be 'fail'
    }

    It 'is skipped when a prerequisite was missing' {
        Get-TargetVerdict -Summary $summary -Target 'inillucent-compat::nightly::release_format_history' | Should Be 'skipped'
    }
}

Describe 'Add-NightlyLedgerRows' {
    It 'appends seven columns, with seconds only for a pass that has a time' {
        $root = New-FixtureRoot
        Add-NightlyLedgerRows -Root $root -Targets @($matrix, 'inillucent::story_ledger_day_nightly') -Summary $summary -Commit 'abc1234'
        $rows = @(Get-Content -LiteralPath (Join-Path $root 'tests/nightly-history.tsv') | Select-Object -Last 2 | ForEach-Object { ,($_ -split "`t") })
        # Windows PowerShell and PowerShell 7 sort `:` and `-` differently, so each row is found by name.
        $failed = @($rows | Where-Object { $_[3] -eq $matrix })[0]
        $passed = @($rows | Where-Object { $_[3] -eq 'inillucent::story_ledger_day_nightly' })[0]
        $failed.Count | Should Be 7
        ($failed[1, 4, 5, 6] -join ' ') | Should Be 'abc1234 fail - -'
        ($passed[1, 4, 5, 6] -join ' ') | Should Be 'abc1234 pass 612.3 -'
        Remove-Item -LiteralPath $root -Recurse -Force
    }
}

Describe 'Test-NightlyTierDue' {
    $root = New-FixtureRoot
    $ledger = Join-Path $root 'tests/nightly-history.tsv'

    It 'is not due just under four days after the newest row' {
        Test-NightlyTierDue -Path $ledger -Now ([datetime]'2026-12-13T15:45:22') | Should Be $false
    }

    It 'is due four days after the newest row' {
        Test-NightlyTierDue -Path $ledger -Now ([datetime]'2026-12-13T15:45:23') | Should Be $true
    }

    It 'is due when the ledger has no row' {
        Test-NightlyTierDue -Path (Join-Path $root 'missing.tsv') | Should Be $true
    }

    Remove-Item -LiteralPath $root -Recurse -Force
}

Describe 'Test-NightlyEvidenceReplaced' {
    $green = [pscustomobject]@{ result = 'green' }
    $red = [pscustomobject]@{ result = 'red' }

    It 'replaces it after a full night, whatever the results' {
        Test-NightlyEvidenceReplaced -TierOnly $false -Result 'green' -Previous $red | Should Be $true
    }

    It 'keeps a red full night when the tier alone passes' {
        Test-NightlyEvidenceReplaced -TierOnly $true -Result 'green' -Previous $red | Should Be $false
    }

    It 'turns a green full night red when the tier alone fails' {
        Test-NightlyEvidenceReplaced -TierOnly $true -Result 'red' -Previous $green | Should Be $true
    }
}
