@echo off
setlocal
cd /d "%~dp0"
if not exist "dist\GazChess-Rust\GazChess.exe" goto build
if not exist "dist\GazChess-Rust\onnxruntime.dll" goto build
if not exist "dist\GazChess-Rust\engine\stockfish.exe" goto build
goto run
:build
powershell.exe -NoProfile -ExecutionPolicy Bypass -File "native\build.ps1"
if errorlevel 1 goto failed
:run
start "" "dist\GazChess-Rust\GazChess.exe"
exit /b
:failed
echo GazChess build failed. Check Rust MSVC, Visual Studio C++ tools and Windows SDK.
pause
exit /b 1
