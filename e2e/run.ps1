# Builds the app, the gallery and the fake process, then runs every scenario on the real desktop, one at a time.
# Extra arguments go to the test binaries, for example: ./e2e/run.ps1 sh05
# Exit code: 0 only if everything ran and passed. A skipped scenario is not a pass.
$ErrorActionPreference = 'Continue'
Set-Location (Join-Path $PSScriptRoot '..')
cargo build -p tinytoys
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
cargo build -p tt-ui --example gallery
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
cargo build -p tt-win --features test-support --bin tt-fake-process
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

$log = Join-Path ([IO.Path]::GetTempPath()) "tinytoys-e2e-$PID.log"
# through cmd so that PowerShell 5.1 does not turn stderr lines into errors
cmd /c "cargo test -p e2e --no-fail-fast -- $args --ignored --test-threads=1 --nocapture 2>&1" |
    Tee-Object -FilePath $log
$code = $LASTEXITCODE
$skipped = @(Select-String -Path $log -Pattern 'SKIPPED.*' | ForEach-Object { $_.Matches[0].Value })
Remove-Item $log
if ($skipped.Count -gt 0) {
    Write-Output '', 'Not verified:'
    $skipped
    if ($code -eq 0) { $code = 2 }
}
exit $code
