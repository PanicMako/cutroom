param([Parameter(Mandatory)][string] $Target)
$ErrorActionPreference = 'Stop'
$bytes = [Convert]::FromBase64String($env:WINDOWS_CERTIFICATE)
$cert = [System.Security.Cryptography.X509Certificates.X509Certificate2]::new(
    $bytes, $env:WINDOWS_CERTIFICATE_PASSWORD,
    [System.Security.Cryptography.X509Certificates.X509KeyStorageFlags]::UserKeySet)
try {
    if (-not $cert.HasPrivateKey) { throw "The signing certificate has no private key." }
    $items = if (Test-Path -LiteralPath $Target -PathType Container) {
        Get-ChildItem -LiteralPath $Target -Recurse -File -Filter '*.exe'
    } else {
        Get-Item -LiteralPath $Target
    }
    foreach ($item in $items) {
        $result = Set-AuthenticodeSignature -LiteralPath $item.FullName -Certificate $cert `
            -TimestampServer 'http://timestamp.digicert.com' -HashAlgorithm SHA256
        if ($result.Status -ne 'Valid') { throw "Signature verification failed for $($item.Name)." }
    }
} finally {
    $cert.Dispose()
    [Array]::Clear($bytes, 0, $bytes.Length)
}
