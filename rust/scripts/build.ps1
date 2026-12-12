param([ValidateSet('core','desktop')][string]$Target='core',[string]$ToolchainRoot,[string]$RustToolchain,[switch]$Release)
$ErrorActionPreference='Stop'
$projectRoot=Split-Path -Parent $PSScriptRoot
$taskTemp=Join-Path $projectRoot 'target/test-tmp'
New-Item -ItemType Directory -Path $taskTemp -Force | Out-Null
$env:TMP=$taskTemp
$env:TEMP=$taskTemp
if($ToolchainRoot){
 $taskTools=(Resolve-Path -LiteralPath $ToolchainRoot).Path
 $env:RUSTUP_HOME=Join-Path $taskTools 'rustup'
 $env:CARGO_HOME=Join-Path $taskTools 'cargo'
 $taskCargo=Join-Path $env:CARGO_HOME 'bin/cargo.exe'
 if(-not $RustToolchain){$RustToolchain=if($Target -eq 'desktop'){'1.99.1-x86_64-pc-windows-msvc'}else{'stable-x86_64-pc-windows-gnu'}}
 $toolchain=& (Join-Path $env:CARGO_HOME 'bin/rustup.exe') which --toolchain $RustToolchain rustc
 if($LASTEXITCODE -ne 0){throw 'The isolated Rust toolchain is unavailable.'}
 $hostInfo=& $toolchain -vV
 $hostLine=$hostInfo|Where-Object {$_ -like 'host:*'}
 $hostTarget=$hostLine.Substring(6).Trim()
 if($Target -eq 'desktop' -and $hostTarget -ne 'x86_64-pc-windows-msvc'){throw 'Use the MSVC Rust toolchain and Microsoft C++ Build Tools for the Windows preview.'}
 $hostBin=Join-Path (Split-Path (Split-Path $toolchain)) ('lib/rustlib/'+$hostTarget+'/bin')
 $gcc=Get-ChildItem -LiteralPath $hostBin -Filter x86_64-w64-mingw32-gcc.exe -Recurse|Select-Object -First 1
 $llvm=Get-ChildItem -LiteralPath $taskTools -Directory -Filter 'llvm-mingw-*-ucrt-x86_64'|Sort-Object Name|Select-Object -Last 1
 if($hostTarget -eq 'x86_64-pc-windows-gnu' -and $gcc -and $llvm){
  $env:PATH=(Join-Path $env:CARGO_HOME 'bin')+';'+$gcc.DirectoryName+';'+(Join-Path $llvm.FullName 'bin')+';'+$env:PATH
  $env:CARGO_TARGET_X86_64_PC_WINDOWS_GNU_LINKER=$gcc.FullName
  $env:RUSTFLAGS='-C dlltool='+(Join-Path $llvm.FullName 'bin/llvm-dlltool.exe')
 }else{$env:PATH=(Join-Path $env:CARGO_HOME 'bin')+';'+$env:PATH}
}else{$taskCargo=(Get-Command cargo -ErrorAction Stop).Source}
$taskCargoArgs=@()
if($RustToolchain){$taskCargoArgs+=('+'+$RustToolchain)}
if(-not $env:CARGO_BUILD_JOBS){$env:CARGO_BUILD_JOBS='2'}
if($Target -eq 'desktop'){
 $taskVsWhere=Join-Path ${env:ProgramFiles(x86)} 'Microsoft Visual Studio/Installer/vswhere.exe'
 if(Test-Path -LiteralPath $taskVsWhere){
  $taskCompiler=& $taskVsWhere -latest -products '*' -requires Microsoft.VisualStudio.Component.VC.Tools.x86.x64 -property installationPath
  if(-not $taskCompiler){throw 'Microsoft C++ Build Tools are missing. Complete their Windows administrator approval before building the Tauri preview.'}
 }
 node (Join-Path $PSScriptRoot 'prepare-ui.cjs')
 if($LASTEXITCODE -ne 0){throw 'Could not prepare the shared UI.'}
 node (Join-Path $PSScriptRoot 'check-bridge.cjs')
 if($LASTEXITCODE -ne 0){throw 'The staged UI differs from its owning source.'}
 node --test (Join-Path $PSScriptRoot 'check-ui-regressions.cjs')
 if($LASTEXITCODE -ne 0){throw 'A repaired UI behavior regressed.'}
 node (Join-Path $PSScriptRoot 'audit-fix-preservation.cjs')
 if($LASTEXITCODE -ne 0){throw 'A recorded fix needs review before building.'}
 $taskProfileArgs=@()
 if($Release){$taskProfileArgs+='--release'}
 & $taskCargo @taskCargoArgs build --manifest-path (Join-Path $projectRoot 'Cargo.toml') -p orbit-rust-preview --locked @taskProfileArgs
}else{& $taskCargo @taskCargoArgs test --manifest-path (Join-Path $projectRoot 'Cargo.toml') -p orbit-core --locked}
if($LASTEXITCODE -ne 0){throw 'Rust checks or build failed.'}
