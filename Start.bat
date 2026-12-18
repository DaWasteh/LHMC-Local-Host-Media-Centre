@echo off
setlocal EnableExtensions
pushd "%~dp0"
chcp 65001 >nul

title LHMC Server

set "EXE=lhmc-server.exe"
if not exist "%EXE%" set "EXE=target\release\lhmc-server.exe"
set "CFG=lhmc.toml"
if not exist "%CFG%" if exist "lhmc.local-pc.toml" set "CFG=lhmc.local-pc.toml"
if not exist "%CFG%" set "CFG=lhmc.example.toml"

:: Falls noch ein alter Terminal-Server (lhmc-core.exe) laeuft, sauber beenden
tasklist /FI "IMAGENAME eq lhmc-core.exe" 2>nul | find /I "lhmc-core.exe" >nul
if "%ERRORLEVEL%"=="0" (
    echo [INFO] Beende alten Terminal-Server [lhmc-core.exe] fuer Umstieg auf Tray-App...
    powershell -NoProfile -ExecutionPolicy Bypass -Command "Get-Process -Name 'lhmc-core' -ErrorAction SilentlyContinue | Stop-Process -Force" >nul 2>&1
    ping -n 2 127.0.0.1 >nul
)

:: Falls Release-Binary fehlt, automatisch bauen
if not exist "%EXE%" (
    echo ============================================================
    echo   LHMC - Local Host Media Centre [Server-App Build]
    echo ============================================================
    echo [INFO] Baue LHMC Server Tray-App [lhmc-server.exe]...
    cargo build --release -p lhmc-server
    if errorlevel 1 (
        echo.
        echo [FEHLER] Build fehlgeschlagen!
        popd
        pause
        exit /b 1
    )
)

if not exist "data" mkdir "data" >nul 2>&1

:: Startet die native Tray- & Kontroll-App (laeuft bereits eine Instanz, wird deren Fenster geoeffnet)
start "" "%~dp0%EXE%" --workdir "%~dp0." --config "%~dp0%CFG%" %*

popd
exit /b 0
