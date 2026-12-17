@echo off
setlocal
cd /d "%~dp0"
if not exist "node_modules\@scoriiu\fenshot\model\chess-tiles-v2.onnx" goto setup
if not exist "node_modules\onnxruntime-web\dist\ort-wasm-simd-threaded.wasm" goto setup
if exist "node_modules\electron\dist\electron.exe" goto launch
:setup
  call npm.cmd ci --no-audit --no-fund || goto error
  node.exe node_modules\electron\install.js || goto error
:launch
set ELECTRON_RUN_AS_NODE=
start "" "node_modules\electron\dist\electron.exe" .
exit /b
:error
echo GazChess setup failed. Check Node.js and internet access.
pause
exit /b 1
