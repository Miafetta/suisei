param([string]$Setup, [string]$Application, [string]$Version)
$ErrorActionPreference = 'Stop'
foreach ($file in @($Setup, $Application)) {
    $info = (Get-Item -LiteralPath $file).VersionInfo
    if ($info.ProductName -cne 'Suisei' -or $info.ProductVersion -cne $Version) { throw 'Wrong product or version' }
    $signature = Get-AuthenticodeSignature -LiteralPath $file
    Write-Output "$($info.OriginalFilename) $($info.ProductName) $Version Authenticode $($signature.Status)"
    if ($env:SUISEI_CHANNEL -eq 'stable') {
        if ($signature.Status -ne 'Valid' -or !$signature.TimeStamperCertificate -or
            $signature.SignerCertificate.Thumbprint -ne $env:WINDOWS_THUMBPRINT) {
            throw 'A timestamped signature from the release certificate is required'
        }
    } elseif ($signature.Status -ne 'NotSigned') { throw 'Unexpected test signature' }
}
