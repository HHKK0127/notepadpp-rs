@echo off
REM notepadpp-rs - Windows per-user installer (no administrator rights needed)
REM
REM Copies notepadpp-rs.exe to %LOCALAPPDATA%\Programs\notepadpp-rs,
REM registers file associations under HKCU\Software\Classes, and adds the
REM install directory to the user PATH.
REM
REM Usage:
REM   cargo build --release --features windows -p npp-app
REM   packaging\windows\install.bat
REM
REM GPL-3.0-or-later - Notepad++ RS project.

setlocal enabledelayedexpansion

set "APP_NAME=notepadpp-rs"
set "SRC=%~dp0..\..\target\release\%APP_NAME%.exe"
set "INSTALL_DIR=%LOCALAPPDATA%\Programs\%APP_NAME%"
set "EXE=%INSTALL_DIR%\%APP_NAME%.exe"

if not exist "%SRC%" (
    echo [ERROR] Binary not found at %SRC%
    echo   Build first: cargo build --release --features windows -p npp-app
    exit /b 1
)

echo == notepadpp-rs Windows Setup ^(per-user^) ==
echo.

REM ----- Step 1: Copy the binary -----
echo [1/3] Installing binary to %INSTALL_DIR%...
if not exist "%INSTALL_DIR%" mkdir "%INSTALL_DIR%"
copy /Y "%SRC%" "%EXE%" >nul
if errorlevel 1 (
    echo [ERROR] Could not copy %SRC% to %EXE%
    exit /b 1
)

REM ----- Step 2: File associations (per-user) -----
echo [2/3] Registering file associations...
reg add "HKCU\Software\Classes\notepadpp-rs.txt" /ve /d "notepadpp-rs Text File" /f >nul
reg add "HKCU\Software\Classes\notepadpp-rs.txt\DefaultIcon" /ve /d "%EXE%,0" /f >nul
reg add "HKCU\Software\Classes\notepadpp-rs.txt\shell\open\command" /ve /d "\"%EXE%\" \"%%1\"" /f >nul
reg add "HKCU\Software\Classes\notepadpp-rs.txt\shell\open\drop-target" /ve /d "\"%EXE%\" \"%%1\"" /f >nul
for %%E in (.txt .md .rs .c .cpp .h .hpp .py .js .ts .json .xml .html .css .toml .yaml .yml .ini .cfg .conf .log .bat .ps1 .sh .sql) do (
    reg add "HKCU\Software\Classes\%%E\OpenWithProgids" /v "notepadpp-rs.txt" /t REG_SZ /d "" /f >nul
)
reg add "HKCU\Software\Microsoft\Windows\CurrentVersion\App Paths\notepadpp-rs.exe" /ve /d "%EXE%" /f >nul
reg add "HKCU\Software\Microsoft\Windows\CurrentVersion\App Paths\notepadpp-rs.exe" /v Path /d "%INSTALL_DIR%" /f >nul
if errorlevel 1 (
    echo [WARNING] Could not register file associations.
)

REM ----- Step 3: Add the install directory to the user PATH -----
echo [3/3] Adding to user PATH...
set "OLD_PATH="
for /f "tokens=2,*" %%A in ('reg query "HKCU\Environment" /v Path 2^>nul ^| findstr /i "REG_"') do set "OLD_PATH=%%B"
echo !OLD_PATH! | find /I "%INSTALL_DIR%" >nul
if errorlevel 1 (
    if defined OLD_PATH (
        set "NEW_PATH=!OLD_PATH!;%INSTALL_DIR%"
    ) else (
        set "NEW_PATH=%INSTALL_DIR%"
    )
    reg add "HKCU\Environment" /v Path /t REG_EXPAND_SZ /d "!NEW_PATH!" /f >nul
    if errorlevel 1 (
        echo [WARNING] Could not update PATH.
    ) else (
        echo   PATH updated. Restart your terminal for changes to take effect.
    )
) else (
    echo   PATH already contains %INSTALL_DIR%, skipping.
)

echo.
echo == Setup complete ==
echo   Binary: %EXE%
echo   Config: %APPDATA%\notepadpp-rs\
echo.
echo Run notepadpp-rs from a new terminal, or use "Open with" in Explorer.
