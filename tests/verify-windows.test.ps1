$ErrorActionPreference = 'Stop'
# Exercise the verifier with synthetic signatures in this script's scope only.
function Get-Item([string]$LiteralPath) {
    @{VersionInfo=@{ProductName='Suisei'; ProductVersion='0.1.0'}}
}
function Get-AuthenticodeSignature([string]$LiteralPath) {
    $state = if ($LiteralPath -eq 'setup') { $SetupState } else { $AppState }
    @{Status=$state; TimeStamperCertificate=$Timestamp; SignerCertificate=@{Thumbprint=$Signer}}
}
function Test-SuiseiSignaturePolicy($Channel,$Mode,$SetupState,$AppState,$Expected,$Timestamp=$true,$Signer=('a'*40)) {
    $env:SUISEI_CHANNEL = $Channel
    $env:SUISEI_WINDOWS_SIGNING = $Mode
    $env:WINDOWS_THUMBPRINT = if ($Mode -eq 'authenticode') { 'a'*40 } else { $null }
    $passed = $true
    try { $null = & "$PSScriptRoot/../scripts/verify-windows.ps1" setup app 0.1.0 }
    catch { $passed = $false }
    if ($passed -ne $Expected) { throw "Wrong outcome for $Channel $Mode $SetupState $AppState" }
}
Test-SuiseiSignaturePolicy stable unsigned NotSigned NotSigned $true
Test-SuiseiSignaturePolicy stable unsigned Valid NotSigned $false
Test-SuiseiSignaturePolicy stable unsigned NotSigned UnknownError $false
Test-SuiseiSignaturePolicy stable authenticode Valid Valid $true
Test-SuiseiSignaturePolicy stable authenticode Valid NotSigned $false
Test-SuiseiSignaturePolicy stable authenticode Valid Valid $false $false
Test-SuiseiSignaturePolicy stable authenticode Valid Valid $false $true ('b'*40)
Test-SuiseiSignaturePolicy preview authenticode Valid Valid $false
Test-SuiseiSignaturePolicy stable auto NotSigned NotSigned $false
Write-Output 'Windows signing policy checks passed'
