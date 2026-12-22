# Embedded at compile time. Exit 0=current, 10=installed, 11=busy.
$ErrorActionPreference = 'Stop'
$exe = $env:DN_BINARY
$lock = [Threading.Mutex]::new($false,'Local\DeskNest.Update.Pathomkung')
try {
    if (!$lock.WaitOne(0)) { exit 11 }
    $current = [version][Diagnostics.FileVersionInfo]::GetVersionInfo($exe).ProductVersion
    $repo = 'Pathomkung/DeskNest'
    $tag = (Invoke-RestMethod "https://api.github.com/repos/$repo/releases/latest" -UserAgent DeskNest -TimeoutSec 20).tag_name
    if ($tag -cnotmatch '\Av[0-9]+\.[0-9]+\.[0-9]+\z') { throw 'Invalid release' }
    $next = [version]$tag.Substring(1)
    if ($next -le $current) { exit 0 }
    $base = "https://github.com/$repo/releases/download/$tag/DeskNest.exe"
    $tmp = "$exe.$([guid]::NewGuid()).tmp"
    $backup = "$exe.$([guid]::NewGuid()).previous"
    [Console]::WriteLine("download $tag")
    $request = [Net.HttpWebRequest]::Create($base)
    $request.UserAgent = 'DeskNest'
    $request.Timeout = 120000
    $request.ReadWriteTimeout = 30000
    $response = $request.GetResponse()
    try {
        $total = $response.ContentLength
        $stream = $response.GetResponseStream()
        $dest = [IO.File]::Open($tmp,[IO.FileMode]::CreateNew,[IO.FileAccess]::Write)
        try {
            $buf = New-Object byte[] 65536
            $elapsed = [Diagnostics.Stopwatch]::StartNew()
            $last = -100
            while (($n = $stream.Read($buf,0,$buf.Length)) -gt 0) {
                if ($elapsed.Elapsed.TotalSeconds -gt 120) { throw 'Download timed out' }
                $dest.Write($buf,0,$n)
                if ($elapsed.ElapsedMilliseconds - $last -ge 80) {
                    [Console]::WriteLine("bytes $($dest.Length) $total")
                    $last = $elapsed.ElapsedMilliseconds
                }
            }
            if ($total -ge 0 -and $dest.Length -ne $total) { throw 'Incomplete download' }
            [Console]::WriteLine("bytes $($dest.Length) $total")
        } finally { $dest.Dispose() }
    } finally { $response.Dispose() }
    [Console]::WriteLine('verify')
    $sig = (Invoke-WebRequest -UseBasicParsing -Uri "$base.sig" -TimeoutSec 30).Content
    $rsa = [Security.Cryptography.RSACryptoServiceProvider]::new()
    $rsa.PersistKeyInCsp = $false
    $rsa.FromXmlString($env:DN_KEY)
    if (!$rsa.VerifyData([IO.File]::ReadAllBytes($tmp),'SHA256',[byte[]]$sig)) { throw 'Signature mismatch' }
    if ([version][Diagnostics.FileVersionInfo]::GetVersionInfo($tmp).ProductVersion -ne $next) { throw 'Version mismatch' }
    if ([version][Diagnostics.FileVersionInfo]::GetVersionInfo($exe).ProductVersion -ne $current) { throw 'Installation changed' }
    [Console]::WriteLine('install')
    # Rename the mapped image. A running process keeps its original mapping.
    [IO.File]::Move($exe,$backup)
    try { [IO.File]::Move($tmp,$exe) }
    catch { [IO.File]::Move($backup,$exe); throw }
    exit 10
} catch {
    [Console]::Error.WriteLine($_.Exception.Message)
    exit 1
} finally {
    if ($tmp -and [IO.File]::Exists($tmp)) { [IO.File]::Delete($tmp) }
    if ($rsa) { $rsa.Dispose() }
    $lock.Dispose()
}
