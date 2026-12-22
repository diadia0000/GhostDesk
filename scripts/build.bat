@echo off
REM 用法: scripts\build.bat [release^|debug^|test^|clean]，預設為 release
setlocal
cd /d "%~dp0.."

if /i "%~1"=="clean" (
    cargo clean
    exit /b
)
if /i "%~1"=="test" (
    cargo test
    exit /b
)

set "PROFILE=release"
set "FLAGS=--release"
if /i "%~1"=="debug" (
    set "PROFILE=debug"
    set "FLAGS="
)

cargo build %FLAGS% --target-dir target
if errorlevel 1 exit /b 1

if not exist dist mkdir dist
copy /y "target\%PROFILE%\GhostDesk.exe" dist\ >nul
if errorlevel 1 (
    echo Copy failed. Is GhostDesk still running? Exit it with Ctrl+Shift+Q first.
    exit /b 1
)
echo Built dist\GhostDesk.exe (%PROFILE%)
