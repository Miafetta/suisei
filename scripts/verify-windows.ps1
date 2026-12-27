param([string]$Setup, [string]$Application, [string]$Version)
$ErrorActionPreference = 'Stop'
$mode = $env:SUISEI_WINDOWS_SIGNING ?? 'unsigned'
$channel = $env:SUISEI_CHANNEL ?? 'test'
if ($channel -cnotin 'test','preview','stable' -or $mode -cnotin 'unsigned','authenticode') { throw 'Invalid Windows signing policy' }
if ($mode -ceq 'authenticode' -and ($channel -cne 'stable' -or $env:WINDOWS_THUMBPRINT -notmatch '^[a-f0-9]{40}$')) {
    throw 'Missing stable signer identity'
}
if ($mode -ceq 'unsigned' -and $env:WINDOWS_THUMBPRINT) { throw 'Unexpected signer identity' }
foreach ($file in @($Setup, $Application)) {
    $info = (Get-Item -LiteralPath $file).VersionInfo
    if ($info.ProductName -cne 'Suisei' -or $info.ProductVersion -cne $Version) { throw 'Wrong product or version' }
    $signature = Get-AuthenticodeSignature -LiteralPath $file
    Write-Output "$($info.OriginalFilename) $($info.ProductName) $Version Authenticode $($signature.Status)"
    if ($mode -ceq 'authenticode') {
        if ($signature.Status -ne 'Valid' -or !$signature.TimeStamperCertificate -or
            $signature.SignerCertificate.Thumbprint -ne $env:WINDOWS_THUMBPRINT) {
            throw 'A timestamped signature from the release certificate is required'
        }
    } elseif ($signature.Status -ne 'NotSigned') { throw 'Expected an unsigned file' }
}
