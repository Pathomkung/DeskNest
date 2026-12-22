[CmdletBinding()]
param([switch]$Remove)
$ErrorActionPreference = 'Stop'
$exe = Join-Path $PSScriptRoot 'DeskNest.exe'
if (!(Test-Path -LiteralPath $exe)) { $exe=Join-Path $PSScriptRoot 'dist\DeskNest.exe' }
$command = '"{0}" --new-group' -f $exe
$path = 'Software\Classes\DesktopBackground\Shell\DeskNest.NewGroup'
$cu = [Microsoft.Win32.Registry]::CurrentUser
if ($Remove) {
    $key = $cu.OpenSubKey("$path\command")
    if (!$key) { return }
    try { $owner=$key.GetValue('') } finally { $key.Dispose() }
    if ($owner -ne $command) { throw 'This menu belongs to another DeskNest copy.' }
    $cu.DeleteSubKey("$path\command")
    $cu.DeleteSubKey($path)
    return
}
if (!(Test-Path -LiteralPath $exe -PathType Leaf)) { throw 'DeskNest.exe not found.' }
$key = $cu.CreateSubKey($path)
try {
    $key.SetValue('', 'สร้างกลุ่มใหม่ (DeskNest)')
    $key.SetValue('Icon', ('"{0}",0' -f $exe))
    $verb = $key.CreateSubKey('command')
    try { $verb.SetValue('', $command) } finally { $verb.Dispose() }
} finally { $key.Dispose() }