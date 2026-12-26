@echo off
REM notepadpp-rs — Windows installer / setup batch script
REM
REM Copies the binary, installs file associations and adds the
REM install directory to PATH (user-level).
REM
REM Usage:
REM   build first:  cargo build --release --features windows -p npp-app
REM   then run:     packaging\windows\install.bat
REM
REM GPL-3.0-or-later — Notepad++ RS project.

setlocal enabledelayedexpansion

set "APP_NAME=notepadpp-rs"
set "BIN_DIR=%USERPROFILE%\.%APP_NAME%\bin"
set "INSTALL_DIR=%ProgramFiles%\%APP_NAME%"

if not exist "%~dp0..\..\target\release\%APP_NAME%.exe" (
    echo [ERROR] Binary not found at target\release\%APP_NAME%.exe
    echo   Build first: cargo build --release --features windows -p npp-app
    pause
    exit /b 1
)

echo == notepadpp-rs Windows Setup ==
echo.

REM ----- Step 1: Copy binary -----
echo [1/3] Installing binary to %INSTALL_DIR%...
if not exist "%INSTALL_DIR%" mkdir "%INSTALL_DIR%"
copy /Y "%~dp0..\..\target\release\%APP_NAME%.exe" "%INSTALL_DIR%\" >nul
if errorlevel 1 (
    echo [ERROR] Could not copy to %INSTALL_DIR%
    echo   Try running as Administrator.
    pause
    exit /b 1
)

REM ----- Step 2: File associations -----
echo [2/3] Registering file associations...
regedit /s "%~dp0notepadpp-rs-assoc.reg"
if errorlevel 1 (
    echo [WARNING] Could not import registry file.
    echo   Try running as Administrator for system-wide registration.
)

REM ----- Step 3: PATH (user-level) -----
echo [3/3] Adding to user PATH...
set "PATH_KEY=HKEY_CURRENT_USER\Environment"
for /f "skip=2 tokens=2*" %%A in ('reg query "%PATH_KEY%" /v PATH 2^>nul') do (
    if "%%A"=="REG_EXPAND_SZ" set "CURRENT_PATH=%%B"
)
if "!CURRENT_PATH!"=="" (
    set "CURRENT_PATH=%INSTALL_DIR%"
) else (
    echo "!CURRENT_PATH!" | find /I "%INSTALL_DIR%" >nul
    if errorlevel 1 (
        set "CURRENT_PATH=!CURRENT_PATH!;%INSTALL_DIR%"
    ) else (
        echo   PATH already contains %INSTALL_DIR%, skipping.
        goto :path_done
    )
)
reg add "%PATH_KEY%" /v PATH /t REG_EXPAND_SZ /d "!CURRENT_PATH!" /f >nul
if errorlevel 1 (
    echo [WARNING] Could not update PATH.
) else (
    echo   PATH updated. Restart your terminal for changes to take effect.
)
:path_done

echo.
echo == Setup complete ==
echo   Binary: %INSTALL_DIR%\%APP_NAME%.exe
echo   Config: %%APPDATA%%\%APP_NAME%\
echo.
echo You may now run %APP_NAME% from any terminal.
echo To open files with %APP_NAME%, right-click -^> Open with -^> notepadpp-rs.
echo.
pause