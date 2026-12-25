# Build the X application with the existing X toolchain. Never rebuild or overwrite ide/dist/X.
param([string]$Bin = "$PSScriptRoot\..\dist\X")
$ErrorActionPreference = 'Stop'
$dest = "$PSScriptRoot\..\dist\X-Studio"
$null = New-Item -ItemType Directory -Force "$dest\guide"
foreach ($name in 'x.exe','xhost.exe','xtest.exe') {
    Copy-Item -LiteralPath "$Bin\$name" -Destination $dest
}
& "$dest\x.exe" build $PSScriptRoot --offline --locked --out $dest
if ($LASTEXITCODE) { throw 'X compilation failed.' }
$oldEncoding = [Console]::OutputEncoding
try {
    [Console]::OutputEncoding = [Text.UTF8Encoding]::new($false)
    $line = & "$dest\xhost.exe" "$dest\xide.Settings.xs" --call-json '1.providers={}' | Where-Object { $_.StartsWith('1.providers = ') }
} finally { [Console]::OutputEncoding = $oldEncoding }
if ($LASTEXITCODE -or !$line) { throw 'Missing provider catalog.' }
$line.Substring('1.providers = '.Length) | Set-Content -Encoding UTF8 "$dest\providers.json"
Copy-Item -LiteralPath "$PSScriptRoot\..\..\skills\x-lang\SKILL.md" -Destination "$dest\guide"
foreach ($name in 'X-IDE.ico','window.xaml','start.ps1','X.cmd') {
    Copy-Item -LiteralPath "$PSScriptRoot\$name" -Destination $dest
}
$folder = (Resolve-Path $dest).Path
$shortcut = (New-Object -ComObject WScript.Shell).CreateShortcut("$folder\X.lnk")
$shortcut.TargetPath = "$env:WINDIR\System32\WindowsPowerShell\v1.0\powershell.exe"
$shortcut.Arguments = '-NoProfile -STA -WindowStyle Hidden -File "' + $folder + '\start.ps1"'
$shortcut.IconLocation = "$folder\X-IDE.ico,0"
$shortcut.WorkingDirectory = $folder
$shortcut.Save()
Write-Output "$folder\X.lnk"
