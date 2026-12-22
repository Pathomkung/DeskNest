# Run with Windows PowerShell under the release maintainer's Windows account.
param([string]$File = "$PSScriptRoot\dist\DeskNest.exe")
$ErrorActionPreference = 'Stop'
$p = [Security.Cryptography.CspParameters]::new(24)
$p.KeyContainerName = 'DeskNest.Pathomkung.Updates'
$p.Flags = [Security.Cryptography.CspProviderFlags]::UseExistingKey
$rsa = [Security.Cryptography.RSACryptoServiceProvider]::new($p)
try {
    if ($rsa.ToXmlString($false) -cne (Get-Content -LiteralPath "$PSScriptRoot\src\update-public.xml" -Raw).Trim()) {
        throw 'Wrong signing key'
    }
    $data = [IO.File]::ReadAllBytes((Get-Item -LiteralPath $File).FullName)
    $sig = $rsa.SignData($data,'SHA256')
    if (!$rsa.VerifyData($data,'SHA256',$sig)) { throw 'Invalid signature' }
    [IO.File]::WriteAllBytes((Get-Item -LiteralPath $File).FullName + '.sig',$sig)
} finally {
    $rsa.Dispose()
}
