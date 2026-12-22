[CmdletBinding()]
param(
    [switch]$SkipBuild,
    [switch]$KeepMenu,
    [switch]$Test
)

$ErrorActionPreference = 'Stop'
$linkerVar = 'CARGO_TARGET_X86_64_PC_WINDOWS_MSVC_LINKER'
$saved = @{}
foreach ($key in @('PATH', 'LIB', 'INCLUDE', $linkerVar)) {
    $saved[$key] = [Environment]::GetEnvironmentVariable($key, 'Process')
}

function Set-DeskNestBuildEnvironment {
    # Prefer a complete VS 2022 installation over a partial preview toolchain.
    $x86 = [Environment]::GetFolderPath('ProgramFilesX86')
    $roots = @("$x86\Microsoft Visual Studio\2022", "$env:ProgramFiles\Microsoft Visual Studio\2022")
    $vc = foreach ($root in $roots) {
        Get-ChildItem -Path "$root\*\VC\Tools\MSVC\*" -Directory -ErrorAction SilentlyContinue |
            Where-Object {
                (Test-Path -LiteralPath "$($_.FullName)\lib\x64\msvcrt.lib") -and
                (Test-Path -LiteralPath "$($_.FullName)\bin\Hostx64\x64\link.exe")
            }
    }
    $vc = $vc | Sort-Object { $_.Name -as [version] } -Descending | Select-Object -First 1
    $kits = "$x86\Windows Kits\10"
    $sdk = Get-ChildItem -LiteralPath "$kits\Lib" -Directory -ErrorAction SilentlyContinue |
        Where-Object {
            (Test-Path -LiteralPath "$($_.FullName)\um\x64\kernel32.lib") -and
            (Test-Path -LiteralPath "$($_.FullName)\ucrt\x64\ucrt.lib") -and
            (Test-Path -LiteralPath "$kits\bin\$($_.Name)\x64\rc.exe")
        } | Sort-Object { $_.Name -as [version] } -Descending | Select-Object -First 1
    if (-not $vc -or -not $sdk) {
        Write-Warning 'VS 2022 or Windows SDK not found. Using the current Cargo environment.'
        return
    }

    $bin = "$($vc.FullName)\bin\Hostx64\x64"
    $inc = "$kits\Include\$($sdk.Name)"
    [Environment]::SetEnvironmentVariable($linkerVar, "$bin\link.exe", 'Process')
    $env:LIB = "$($vc.FullName)\lib\x64;$($sdk.FullName)\um\x64;$($sdk.FullName)\ucrt\x64"
    $env:INCLUDE = "$($vc.FullName)\include;$inc\ucrt;$inc\shared;$inc\um;$inc\winrt;$inc\cppwinrt"
    $env:PATH = "$bin;$kits\bin\$($sdk.Name)\x64;$env:PATH"
}

Push-Location -LiteralPath $PSScriptRoot
try {
    if (-not $SkipBuild -or $Test) { Set-DeskNestBuildEnvironment }
    if (-not $SkipBuild) {
        cargo build --release --locked
        if ($LASTEXITCODE -ne 0) { throw 'Cargo build failed.' }
    }
    if ($Test) {
        cargo test --release --locked
        if ($LASTEXITCODE -ne 0) { throw 'Cargo tests failed.' }
    }

    $null = New-Item -ItemType Directory -Force -Path 'dist'
    if (!(Test-Path -LiteralPath 'dist\DeskNest.exe') -or (Get-FileHash 'dist\DeskNest.exe').Hash -ne (Get-FileHash 'target\release\DeskNest.exe').Hash) {
        Copy-Item -LiteralPath 'target\release\DeskNest.exe' -Destination 'dist\DeskNest.exe' -Force
    }
    Copy-Item -LiteralPath 'DesktopMenu.ps1' -Destination 'dist\DesktopMenu.ps1' -Force
    $handler='dist\desknest_menu.dll'
    $compiled='target\release\desknest_menu.dll'
    if (!(Test-Path -LiteralPath $handler) -or (!$KeepMenu -and (Get-FileHash $handler).Hash -ne (Get-FileHash $compiled).Hash)) {
        Copy-Item -LiteralPath $compiled -Destination $handler -Force
    }
    $packer=Get-ChildItem -Path "${env:ProgramFiles(x86)}\Windows Kits\10\bin\*\x64\makeappx.exe" | Sort-Object FullName -Descending | Select-Object -First 1
    if ($packer) {
        $staging=New-Item -ItemType Directory -Path 'target\menu-msix' -Force
        Copy-Item -LiteralPath 'MenuManifest.xml' -Destination 'target\menu-msix\AppxManifest.xml' -Force
        Copy-Item -LiteralPath 'icons\icon.png' -Destination $staging.FullName -Force
        # External binaries live beside the sparse package.
        & $packer.FullName pack /o /nv /d $staging.FullName /p 'dist\DeskNestMenu.msix'
        if ($LASTEXITCODE -ne 0) { throw 'Desktop menu packaging failed.' }
    }
    Write-Output "Portable app: $PSScriptRoot\dist\DeskNest.exe"

    $nsis = @("$env:ProgramFiles\NSIS\makensis.exe", "${env:ProgramFiles(x86)}\NSIS\makensis.exe", "$env:LOCALAPPDATA\tauri\NSIS-3.13\makensis.exe") | Where-Object { Test-Path -LiteralPath $_ } | Select-Object -First 1
    if ($nsis) {
        $version = (Get-Item -LiteralPath 'dist\DeskNest.exe').VersionInfo.ProductVersion
        & $nsis '/V2' "/DAPP_VERSION=$version" 'installer.nsi'
        if ($LASTEXITCODE -ne 0) { throw 'NSIS packaging failed.' }
        Write-Output "Installer: $PSScriptRoot\dist\DeskNest-Setup.exe"
    } else {
        Write-Warning 'NSIS was not found. Only the portable app was built.'
    }
} finally {
    foreach ($key in $saved.Keys) {
        [Environment]::SetEnvironmentVariable($key, $saved[$key], 'Process')
    }
    Pop-Location
}
