# Dot-source this file before invoking Cargo or the Tauri build.
# All compiler files stay inside the project; this changes only this process environment.
$ErrorActionPreference = 'Stop'
$toolRoot = Join-Path $PSScriptRoot '.tools'
$msvcRoot = Join-Path $toolRoot 'msvc'
# Przenośny toolchain w .tools (msvc + rustup + cargo) jest opcjonalny.
# Bez niego używamy systemowego rustup i Visual Studio Build Tools (C++), które cargo wykrywa samo.
if (-not (Test-Path -LiteralPath (Join-Path $msvcRoot 'VC\Tools\MSVC')) -or -not (Test-Path -LiteralPath (Join-Path $toolRoot 'rustup\toolchains'))) {
    if (-not (Get-Command cargo.exe -ErrorAction SilentlyContinue)) {
        throw 'Brak toolchainu Rust. Zainstaluj rustup (https://rustup.rs) i Visual Studio Build Tools z obciazeniem "Desktop development with C++" albo przygotuj przenosny toolchain w .tools (README, sekcja Budowanie).'
    }
    Write-Host 'build-env: brak przenosnego toolchainu w .tools, uzywam systemowego cargo i MSVC.'
    return
}
$env:CARGO_HOME = Join-Path $toolRoot 'cargo'
$env:RUSTUP_HOME = Join-Path $toolRoot 'rustup'
$vcVersion = Get-ChildItem -LiteralPath (Join-Path $msvcRoot 'VC\Tools\MSVC') -Directory | Sort-Object Name -Descending | Select-Object -First 1 -ExpandProperty Name
$sdkVersion = Get-ChildItem -LiteralPath (Join-Path $msvcRoot 'Windows Kits\10\Include') -Directory | Sort-Object Name -Descending | Select-Object -First 1 -ExpandProperty Name
if (-not $vcVersion -or -not $sdkVersion) { throw 'Portable MSVC/Windows SDK is not ready.' }
$vcRoot = Join-Path $msvcRoot "VC\Tools\MSVC\$vcVersion"
$sdkRoot = Join-Path $msvcRoot 'Windows Kits\10'
$env:VSCMD_ARG_HOST_ARCH = 'x64'
$env:VSCMD_ARG_TGT_ARCH = 'x64'
$env:VCToolsVersion = $vcVersion
$env:WindowsSDKVersion = "$sdkVersion\"
$env:VCToolsInstallDir = "$vcRoot\"
$env:WindowsSdkDir = "$sdkRoot\"
$env:WindowsSdkBinPath = Join-Path $sdkRoot 'bin'
$env:PATH = @(
    (Join-Path $env:CARGO_HOME 'bin'),
    (Join-Path $vcRoot 'bin\Hostx64\x64'),
    (Join-Path $sdkRoot "bin\$sdkVersion\x64"),
    (Join-Path $sdkRoot "bin\$sdkVersion\x64\ucrt"),
    $env:PATH
) -join ';'
$env:INCLUDE = @(
    (Join-Path $vcRoot 'include'),
    (Join-Path $sdkRoot "Include\$sdkVersion\ucrt"),
    (Join-Path $sdkRoot "Include\$sdkVersion\shared"),
    (Join-Path $sdkRoot "Include\$sdkVersion\um"),
    (Join-Path $sdkRoot "Include\$sdkVersion\winrt"),
    (Join-Path $sdkRoot "Include\$sdkVersion\cppwinrt")
) -join ';'
$env:LIB = @(
    (Join-Path $vcRoot 'lib\x64'),
    (Join-Path $sdkRoot "Lib\$sdkVersion\ucrt\x64"),
    (Join-Path $sdkRoot "Lib\$sdkVersion\um\x64")
) -join ';'
# Avoid MSVC discovery through a globally installed Visual Studio instance.
$env:CC = Join-Path $vcRoot 'bin\Hostx64\x64\cl.exe'
$env:CXX = $env:CC
$env:AR = Join-Path $vcRoot 'bin\Hostx64\x64\lib.exe'
$env:CARGO_TARGET_X86_64_PC_WINDOWS_MSVC_LINKER = Join-Path $vcRoot 'bin\Hostx64\x64\link.exe'
