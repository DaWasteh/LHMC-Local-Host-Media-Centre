@echo off
setlocal EnableExtensions
pushd "%~dp0"
chcp 65001 >nul
title LHMC - App auf LG-Fernseher installieren

echo ============================================================
echo   LHMC - TV-App auf LG webOS Fernseher installieren
echo ============================================================
echo.

where ares-install >nul 2>&1
if errorlevel 1 (
    echo [FEHLER] webOS CLI nicht gefunden. Installieren mit:
    echo          npm install -g @webos-tools/cli
    popd
    pause
    exit /b 1
)

echo Bereits eingerichtete Fernseher:
echo.
call ares-setup-device --list
echo.
echo Noch keinen Fernseher eingerichtet? Dann zuerst einmalig:
echo   ares-setup-device -a wohnzimmer -i "host=TV-IP" -i "port=9922" -i "username=prisoner"
echo   ares-novacom --device wohnzimmer --getkey      (Passphrase aus der Developer-Mode-App)
echo.

set "DEV="
set /p "DEV=Name des Fernsehers (Enter = Standardgeraet): "

echo.
echo [1/3] Baue .ipk-Paket...
if not exist "dist" mkdir "dist"
del /q "dist\com.lhmc.mediacentre_*_all.ipk" 2>nul
set "PKG_TMP=%TEMP%\lhmc_webos_pkg"
if exist "%PKG_TMP%" rmdir /s /q "%PKG_TMP%"
mkdir "%PKG_TMP%"
copy /y appinfo.json "%PKG_TMP%\" >nul
copy /y index.html "%PKG_TMP%\" >nul
copy /y icon-80.png "%PKG_TMP%\" >nul
copy /y icon-130.png "%PKG_TMP%\" >nul
call ares-package "%PKG_TMP%" -o dist
if errorlevel 1 goto :FAIL

for %%F in (dist\com.lhmc.mediacentre_*_all.ipk) do set "IPK=%%F"

echo.
echo [2/3] Installiere %IPK% ...
if defined DEV (
    call ares-launch --device %DEV% --close com.lhmc.mediacentre >nul 2>&1
    call ares-install --device %DEV% -r com.lhmc.mediacentre >nul 2>&1
    call ares-install --device %DEV% "%IPK%"
) else (
    call ares-launch --close com.lhmc.mediacentre >nul 2>&1
    call ares-install -r com.lhmc.mediacentre >nul 2>&1
    call ares-install "%IPK%"
)
if errorlevel 1 goto :FAIL

echo.
echo [3/3] Starte LHMC auf dem Fernseher...
if defined DEV (
    call ares-launch --device %DEV% com.lhmc.mediacentre
) else (
    call ares-launch com.lhmc.mediacentre
)

echo.
echo [OK] LHMC ist jetzt als App auf dem Fernseher installiert!
popd
pause
exit /b 0

:FAIL
echo.
echo [FEHLER] Installation fehlgeschlagen. Ist Developer Mode am TV aktiv und das Geraet eingerichtet?
popd
pause
exit /b 1
