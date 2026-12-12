param([string]$ToolchainRoot,[string]$RustToolchain='1.99.1-x86_64-pc-windows-msvc',[switch]$Offline,[string]$MakeNsis)
$ErrorActionPreference='Stop'
$taskNative=Join-Path $PSScriptRoot '../../../Orbit-Rust-source/scripts/build.ps1'
if(-not(Test-Path -LiteralPath $taskNative)){throw 'Use the native Orbit-Rust-source project. This folder retains the historical Tauri preview only.'}
& $taskNative -ToolchainRoot $ToolchainRoot -RustToolchain $RustToolchain -Offline:$Offline -MakeNsis $MakeNsis
