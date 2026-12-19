<#
.SYNOPSIS
  Build the bundled English-Chinese dictionary into src-tauri/resources/dict/.

.DESCRIPTION
  Downloads ECDICT's ecdict.csv (MIT, about 63 MB) at a pinned commit, checks
  its SHA256 and trims it with build-dict.py (needs Python 3) to ecdict.tsv,
  about 17 MB. Skipped when the output exists; pass -Force after changing
  build-dict.py.

.EXAMPLE
  ./scripts/fetch-dict.ps1
#>
param([switch]$Force)
$ErrorActionPreference = 'Stop'

$Commit = '39cfb9672c0906b63569e0453c2e6abfb9ab182a'
$CsvUrl = "https://raw.githubusercontent.com/skywind3000/ECDICT/$Commit/ecdict.csv"
$CsvSha = 'D1ECBDF9EE2B920AFB6F430CA6B6BB9F559588CF0DFF86E04BD255F9390843CC'
$LicenseUrl = "https://raw.githubusercontent.com/skywind3000/ECDICT/$Commit/LICENSE"

$Root = Split-Path -Parent $PSScriptRoot
$Dest = Join-Path $Root 'src-tauri/resources/dict'
$Out = Join-Path $Dest 'ecdict.tsv'
$Builder = Join-Path $PSScriptRoot 'build-dict.py'
New-Item -ItemType Directory -Force $Dest | Out-Null

if (-not $Force -and (Test-Path $Out) -and (Test-Path (Join-Path $Dest 'LICENSE-ECDICT'))) {
    Write-Host "Dictionary present: $Out (pass -Force to rebuild)"
    return
}

function Get-WithRetry([string]$Url, [string]$Path) {
    $maxAttempts = 4
    for ($attempt = 1; $attempt -le $maxAttempts; $attempt++) {
        try {
            Invoke-WebRequest -Uri $Url -OutFile $Path -UseBasicParsing
            return
        } catch {
            Remove-Item -Force -ErrorAction SilentlyContinue $Path
            if ($attempt -eq $maxAttempts) { throw }
            $wait = [math]::Pow(2, $attempt)
            Write-Warning "Attempt $attempt failed for ${Url}: $($_.Exception.Message). Retrying in ${wait}s..."
            Start-Sleep -Seconds $wait
        }
    }
}

$Work = Join-Path ([System.IO.Path]::GetTempPath()) "ecdict-$Commit"
New-Item -ItemType Directory -Force $Work | Out-Null
$Csv = Join-Path $Work 'ecdict.csv'
if (-not ((Test-Path $Csv) -and (Get-FileHash $Csv -Algorithm SHA256).Hash -eq $CsvSha)) {
    Write-Host 'download ecdict.csv'
    Get-WithRetry $CsvUrl $Csv
    $got = (Get-FileHash $Csv -Algorithm SHA256).Hash
    if ($got -ne $CsvSha) {
        Remove-Item -Force $Csv
        throw "SHA256 mismatch for ecdict.csv: $got"
    }
}
Get-WithRetry $LicenseUrl (Join-Path $Dest 'LICENSE-ECDICT')

python -I $Builder $Csv $Out
if ($LASTEXITCODE -ne 0) { throw "build-dict.py failed" }
Write-Host "Dictionary ready in $Dest"
