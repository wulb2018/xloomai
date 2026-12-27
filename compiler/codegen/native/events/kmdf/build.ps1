[CmdletBinding()]
param([switch]$FailAdd, [switch]$Observe)
if ($FailAdd -and $Observe) { throw 'Select only one variant' }
$ErrorActionPreference = 'Stop'
function Invoke-Checked([string]$Program, [string[]]$Arguments) {
    & $Program @Arguments
    if ($LASTEXITCODE -ne 0) { throw "$Program failed ($LASTEXITCODE)" }
}
$repo = (Resolve-Path "$PSScriptRoot\..\..\..\..\..").Path
$src = Split-Path $PSScriptRoot
$kit = "${env:ProgramFiles(x86)}\Windows Kits\10"
$version = '10.0.26100.0'
$include = "$kit\Include\$version"
$lib = "$kit\Lib\$version\km\x64"
$wdf = "$kit\Lib\wdf\kmdf\x64\1.35"
$vs = & "${env:ProgramFiles(x86)}\Microsoft Visual Studio\Installer\vswhere.exe" -latest -products * -requires Microsoft.VisualStudio.Component.VC.Tools.x86.x64 -property installationPath
$vc = "$vs\VC\Tools\MSVC\$((Get-Content "$vs\VC\Auxiliary\Build\Microsoft.VCToolsVersion.default.txt" -Raw).Trim())"
$bin = "$vc\bin\Hostx64\x64"
$variant = if ($FailAdd) { 'fail-add' } elseif ($Observe) { 'observe' } else { 'normal' }
$out = Join-Path "$repo\target\r38\$variant" ([guid]::NewGuid().ToString('N'))
$package = (New-Item -ItemType Directory -Path "$out\package" -Force).FullName
Push-Location $out
try {
    Invoke-Checked python.exe @("$src\emit.py",'--x',"$repo\target\debug\x.exe",'--target','x86_64-pc-windows-msvc','--out','count.h')
    $flags = @('/nologo','/c','/kernel','/TC','/std:c17','/W4','/WX','/O2','/GS','/Z7','/Zl','/D_AMD64_','/DAMD64','/D_WIN64','/D_WIN32_WINNT=0x0A00','/DNTDDI_VERSION=0x0A000010','/DKMDF_VERSION_MAJOR=1','/DKMDF_VERSION_MINOR=35',"/I$out","/I$include\km","/I$include\shared","/I$include\km\crt","/I$vc\include","/I$kit\Include\wdf\kmdf\1.35")
    if ($FailAdd) { $flags += '/DR38_FAIL_ADD' }
    if ($Observe) { $flags += '/DR38_OBSERVE' }
    Invoke-Checked "$bin\cl.exe" ($flags + @("$src\event.c","$PSScriptRoot\driver.c"))
    Invoke-Checked "$bin\link.exe" @('/nologo','/WX','/driver','/subsystem:native,10.00','/machine:x64','/entry:FxDriverEntry','/nodefaultlib','/incremental:no','/dynamicbase','/nxcompat','/integritycheck','/debug:full','/pdb:XR38.pdb','/map:XR38.map','/out:package\XR38.sys','event.obj','driver.obj',"$wdf\WdfDriverEntry.lib","$wdf\WdfLdr.lib","$lib\ntoskrnl.lib","$lib\hal.lib","$lib\BufferOverflowFastFailK.lib")
    [IO.File]::WriteAllText("$package\XR38.inf",([IO.File]::ReadAllText("$PSScriptRoot\XR38.inf") -replace '\r?\n',"`r`n"),[Text.Encoding]::Unicode)
    Invoke-Checked "$kit\Tools\$version\x64\InfVerif.exe" @('/w',"$package\XR38.inf")
    Invoke-Checked "$bin\dumpbin.exe" @('/headers','/imports','/unwindinfo','package\XR38.sys') | Set-Content inspection.txt
    Invoke-Checked "$bin\dumpbin.exe" @('/disasm','event.obj') | Set-Content event.asm
    $map = Get-Content XR38.map -Raw
    foreach ($symbol in 'FxDriverEntry','WdfFunctions_01035','x_transition','Count','Stop','DestroyWork','DestroyLock','DestroyDevice') {
        if ($map -notmatch "\s$symbol\s") { throw "Missing symbol $symbol" }
    }
    $pe = Get-Content inspection.txt -Raw
    if ($pe -notmatch '8664 machine' -or $pe -notmatch 'subsystem \(Native\)' -or
        $pe -notmatch 'entry point .*FxDriverEntry') { throw 'Unexpected PE target' }
    $imports = [regex]::Matches($pe,'(?im)^\s+([\w.-]+\.(?:sys|dll|exe))\s*$') |
        ForEach-Object { $_.Groups[1].Value.ToLowerInvariant() } | Sort-Object -Unique
    if (($imports -join ',') -ne 'ntoskrnl.exe,wdfldr.sys') { throw "Unexpected imports: $imports" }
    Get-FileHash -Algorithm SHA256 -Path package\*,XR38.pdb,XR38.map,count.h | ForEach-Object { "$($_.Hash)  $($_.Path.Substring($out.Length+1))" } | Set-Content SHA256.txt -Encoding ascii
    Write-Output $out
} finally {
    Pop-Location
}
