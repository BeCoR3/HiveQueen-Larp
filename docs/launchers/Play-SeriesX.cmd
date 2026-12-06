@echo off
setlocal
REM Hive Queen Hardened Launcher Script (Series X) - Zero PowerShell, Zero Admin, Offline Enforced
set "LARP_ROOT=%~dp0"
if "%LARP_ROOT:~-1%"=="\" set "LARP_ROOT=%LARP_ROOT:~0,-1%"
set "GAME_DIR="
if exist "%LARP_ROOT%\game-dir.txt" set /p GAME_DIR=<"%LARP_ROOT%\game-dir.txt"
if "%GAME_DIR%"=="" (
    echo Create game-dir.txt next to this script containing the full path to your game folder.
    pause
    exit /b 1
)
set "LARP_GAME_DIR=%GAME_DIR%"
set "LARP_DATA_DIR=%LARP_ROOT%\data"
set "LARP_CACHE_DIR=%LARP_ROOT%\cache"
set "LARP_SHADER_REPLACE=%LARP_ROOT%\shader-replace"
"%LARP_ROOT%\larp.exe" run "%GAME_DIR%\game_scarlett_master.exe" --console series-x --execute %*
exit /b %errorlevel%
