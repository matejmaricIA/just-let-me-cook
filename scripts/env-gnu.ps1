# Sets up this shell to build with the windows-gnu toolchain on a PC without
# Visual Studio Build Tools. Dot-source it: . .\scripts\env-gnu.ps1
#
# Why each step is needed:
# - The `windows` crate links through `raw-dylib`. On windows-gnu, rustc 1.94
#   makes those import libraries with `dlltool`, which runs an assembler named
#   `as` from its own folder, and the rustup toolchain doesn't ship one. So
#   this stages the toolchain's `dlltool.exe` next to Cygwin's `as.exe` (GNU
#   binutils, PE x86-64 output).
# - dlltool doesn't quote paths when it runs `as`, so neither the tools folder
#   nor cargo's target folder may contain spaces ("Just Let Me Cook!" does).
#   CARGO_TARGET_DIR therefore points to a sibling folder without spaces.
# - C:\MinGW (32-bit MinGW.org) and Cygwin come off the front of PATH, so
#   their `dlltool`, `gcc` and `link` aren't picked up by mistake. Cygwin goes
#   back at the very end, because the staged `as.exe` needs `cygwin1.dll`.
# - rusqlite's `bundled` feature compiles SQLite's C source, and the rustup
#   toolchain's gcc can only link (it has no `cc1`). The cc crate is pointed at
#   a separate 64-bit mingw-w64 GCC instead. Its headers (mingw-w64 v6) default
#   to Windows XP, so `_WIN32_WINNT` is raised to Windows 10 for SQLite to see
#   `GetTickCount64`.

param(
    [string]$Toolchain = '1.94.1-x86_64-pc-windows-gnu',
    [string]$TargetDir = (Join-Path (Split-Path (Split-Path $PSScriptRoot -Parent) -Parent) 'just-let-me-cook-target'),
    [string]$CygwinBin = 'C:\cygwin64\bin',
    [string]$MingwBin = 'C:\mingw64\bin'
)

if ($TargetDir -match ' ') { throw "CARGO_TARGET_DIR must not contain spaces: $TargetDir" }

$rustupHome = if ($env:RUSTUP_HOME) { $env:RUSTUP_HOME } else { Join-Path $env:USERPROFILE '.rustup' }
$selfContained = Join-Path $rustupHome "toolchains\$Toolchain\lib\rustlib\x86_64-pc-windows-gnu\bin\self-contained"
if (-not (Test-Path (Join-Path $selfContained 'dlltool.exe'))) { throw "Toolchain $Toolchain is not installed (rustup toolchain install $Toolchain)" }
if (-not (Test-Path (Join-Path $CygwinBin 'as.exe'))) { throw "No GNU assembler at $CygwinBin\as.exe" }

$tools = Join-Path $TargetDir 'gnu-tools'
New-Item -ItemType Directory -Force $tools | Out-Null
Copy-Item (Join-Path $selfContained 'dlltool.exe'), (Join-Path $selfContained 'libwinpthread-1.dll'), (Join-Path $CygwinBin 'as.exe') $tools -Force

$kept = ($env:PATH -split ';') | Where-Object { $_ -and $_ -notlike 'C:\MinGW*' -and $_ -notlike "$CygwinBin*" -and $_ -notlike 'C:\cygwin64*' }
$env:PATH = (@($tools, $selfContained) + $kept + @($CygwinBin)) -join ';'
$env:CARGO_TARGET_DIR = $TargetDir
$env:RUSTUP_TOOLCHAIN = $Toolchain

if (Test-Path (Join-Path $MingwBin 'gcc.exe')) {
    $env:CC_x86_64_pc_windows_gnu = Join-Path $MingwBin 'gcc.exe'
    $env:AR_x86_64_pc_windows_gnu = Join-Path $MingwBin 'ar.exe'
    $env:CFLAGS_x86_64_pc_windows_gnu = '-D_WIN32_WINNT=0x0A00'
} else {
    Write-Warning "No 64-bit mingw-w64 gcc at $MingwBin; crates with C code (SQLite) won't build"
}
Write-Host "windows-gnu build env: toolchain $Toolchain, target dir $TargetDir, C compiler $env:CC_x86_64_pc_windows_gnu"
