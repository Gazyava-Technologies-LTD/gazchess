@echo off
setlocal
cd /d "%~dp0"
if not exist "node_modules\electron\dist\electron.exe" (
  call npm.cmd ci --no-audit --no-fund || goto error
  node.exe node_modules\electron\install.js || goto error
)
set ELECTRON_RUN_AS_NODE=
start "" "node_modules\electron\dist\electron.exe" .
exit /b
:error
echo GazChess setup failed. Check Node.js and internet access.
pause
exit /b 1
