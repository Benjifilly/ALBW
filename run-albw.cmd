@echo off
setlocal
cd /d "%~dp0"
if not exist "overrides\albw_hooks.c" (
    echo Missing overrides. Extract the entire project folder and try again.
    exit /b 1
)
if exist "%USERPROFILE%\.cargo\bin" set "PATH=%USERPROFILE%\.cargo\bin;%PATH%"
where cargo >nul 2>nul || (
    echo Install Rust from https://rustup.rs/ and reopen your terminal.
    exit /b 1
)
echo Building ALBW. The first build may take several minutes.
cargo build --locked --release --bin zakuro --bin 3dsrecomp || exit /b 1
set "OUT=target"
if defined CARGO_TARGET_DIR set "OUT=%CARGO_TARGET_DIR%"
copy /Y "%OUT%\release\zakuro.exe" "ALBW.exe" >nul || exit /b 1
if /I "%~1"=="--build-only" exit /b 0
start "" "%~dp0ALBW.exe" %*
