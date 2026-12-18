@echo off
setlocal EnableExtensions
pushd "%~dp0"
set "EXE=lhmc-hub.exe"
if not exist "%EXE%" set "EXE=target\release\lhmc-hub.exe"
if not exist "%EXE%" (
    echo [INFO] Baue LHMC Desktop Hub [lhmc-hub.exe]...
    cargo build --release -p lhmc-hub
    if errorlevel 1 (
        echo [FEHLER] Build fehlgeschlagen!
        popd
        pause
        exit /b 1
    )
)
start "" "%~dp0%EXE%" %*
popd
exit /b 0
