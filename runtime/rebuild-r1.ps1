# 在独立的构建目录复用阶段 0 的镜像源码和原有回归用例。正式构建不依赖 xrt。
[CmdletBinding()]
param(
    [string]$Prototype = (Join-Path $PSScriptRoot '../../xrt'),
    [switch]$Release,
    [switch]$Lifecycle
)
$ErrorActionPreference = 'Stop'
$repo = Split-Path -Parent $PSScriptRoot
$work = Join-Path $repo 'target/r1-regression'
$source = Join-Path $Prototype 'capsules'
$inputs = Get-ChildItem -LiteralPath $source -Directory |
    Where-Object { Test-Path -LiteralPath (Join-Path $_.FullName 'Cargo.toml') }
if (!$inputs) { throw "未找到阶段 0 的镜像源码 $source" }

function Write-R1Source([string]$RelativePath, [string]$Content) {
    $path = Join-Path $work $RelativePath
    [void][IO.Directory]::CreateDirectory((Split-Path -Parent $path))
    if (!(Test-Path -LiteralPath $path) -or [IO.File]::ReadAllText($path) -cne $Content) {
        [IO.File]::WriteAllText($path, $Content)
    }
}

Write-R1Source 'Cargo.toml' @'
[workspace]
resolver = "2"
members = ["strands/*"]
[workspace.package]
version = "0.1.0"
edition = "2021"
[profile.dev]
panic = "abort"
[profile.release]
panic = "abort"
[package]
name = "r1-regression"
version.workspace = true
edition.workspace = true
publish = false
[dependencies]
x_runtime = { path = "../../runtime/core" }
x_abi = { path = "../../runtime/abi" }
'@
Write-R1Source 'strands/strand_build.rs' (Get-Content -LiteralPath (Join-Path $source 'capsule_build.rs') -Raw -Encoding UTF8)
foreach ($dir in $inputs) {
    $name = $dir.Name
    $manifest = [IO.File]::ReadAllText((Join-Path $dir.FullName 'Cargo.toml'))
    $manifest = $manifest.Replace('../../crates/xcrt', '../../../../runtime/support')
    Write-R1Source "strands/$name/Cargo.toml" ($manifest.Replace('xcrt','x_support').Replace('capsule_build','strand_build'))
    $lib = [IO.File]::ReadAllText((Join-Path $dir.FullName 'src/lib.rs'))
    Write-R1Source "strands/$name/src/lib.rs" ($lib.Replace('xcrt','x_support').Replace('capsule','strand').Replace('extern "C" fn','extern "win64" fn'))
}
if ($Lifecycle) {
    # 只适配入口名、文件后缀和 Rust API 名称，沿用原有断言。
    $suite = Get-Content -LiteralPath (Join-Path $Prototype 'crates/xrt/tests/lifecycle.rs') -Raw -Encoding UTF8
    $suite = $suite.Replace('xrt::','x_runtime::').Replace('xabi::','x_abi::').Replace('x_capsule_v0','x_strand_v0')
    $suite = $suite.Replace('FiberId','StrandId').Replace('fiber_count','strand_count').Replace('{name}.dll','{name}.xs')
    $suite = $suite.Replace('rt.insert(', 'rt.weave(').Replace('rt.retire(', 'rt.unweave(').Replace('rt.replace(', 'rt.reweave(')
    Write-R1Source 'tests/lifecycle.rs' $suite
}

$options = @('--manifest-path', (Join-Path $work 'Cargo.toml'), '--target-dir', (Join-Path $work 'target'))
$profileName = 'debug'
if ($Release) {
    $options += '--release'
    $profileName = 'release'
}
cargo build --workspace @options
if ($LASTEXITCODE) { throw 'R1 镜像构建失败' }
$out = Join-Path $work "target/$profileName"
foreach ($dir in $inputs) {
    $name = $dir.Name
    Copy-Item -LiteralPath (Join-Path $out "$name.dll") -Destination (Join-Path $out "$name.xs")
}
Write-Output "已生成 $($inputs.Count) 份 .xs 镜像，位于 $out"
if ($Lifecycle) {
    cargo test --test lifecycle @options
    if ($LASTEXITCODE) { throw '原型回归未通过' }
}
