@echo off
setlocal EnableExtensions
pushd "%~dp0"
chcp 65001 >nul

title LHMC - Server Stop

echo ============================================================
echo   LHMC - Local Host Media Centre (Beenden)
echo ============================================================
echo.

set "ANY_STOPPED=0"

tasklist /FI "IMAGENAME eq lhmc-server.exe" 2>nul | find /I "lhmc-server.exe" >nul
if "%ERRORLEVEL%"=="0" (
    set "ANY_STOPPED=1"
    echo [INFO] Beende LHMC Server-App sauber...
    if exist "lhmc-server.exe" (
        "lhmc-server.exe" --quit >nul 2>&1
    ) else if exist "target\release\lhmc-server.exe" (
        "target\release\lhmc-server.exe" --quit >nul 2>&1
    )
    powershell -NoProfile -ExecutionPolicy Bypass -Command ^
      "for ($i = 0; $i -lt 12; $i++) { if (-not (Get-Process -Name 'lhmc-server' -ErrorAction SilentlyContinue)) { exit 0 }; Start-Sleep -Milliseconds 500 }; Get-Process -Name 'lhmc-server' -ErrorAction SilentlyContinue | Stop-Process -Force"
)

tasklist /FI "IMAGENAME eq lhmc-core.exe" 2>nul | find /I "lhmc-core.exe" >nul
if "%ERRORLEVEL%"=="0" (
    set "ANY_STOPPED=1"
    echo [INFO] Stoppe LHMC Core-Prozess...
    powershell -NoProfile -ExecutionPolicy Bypass -Command ^
      "Get-Process -Name 'lhmc-core' -ErrorAction SilentlyContinue | Stop-Process -Force"
)

if "%ANY_STOPPED%"=="0" (
    echo [INFO] LHMC Server laeuft derzeit nicht.
) else (
    echo [OK] LHMC Server wurde sauber beendet.
)

echo.
popd
timeout /t 2 >nul 2>&1 || ping -n 3 127.0.0.1 >nul
exit /b 0
