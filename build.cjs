const { copyFileSync, cpSync, mkdirSync, readdirSync } = require('node:fs')
const path = require('node:path')
if (process.platform !== 'win32') throw Error('Run this build on Windows.')
const root = path.join(__dirname, 'dist', 'GazChess')
const app = path.join(root, 'resources', 'app')
const runtime = path.dirname(require('electron'))
mkdirSync(app, {recursive:true})
for (const name of readdirSync(runtime)) {
  if (name === 'resources') continue
  cpSync(path.join(runtime,name),path.join(root,name==='electron.exe'?'GazChess.exe':name),{recursive:true})
}
for (const name of readdirSync(__dirname)) {
  if (name !== 'build.cjs' && /\.(mjs|cjs|js|css|html)$/.test(name)) copyFileSync(name,path.join(app,name))
}
for (const name of [
  'LICENSE-onnxruntime.txt',
  'node_modules/@scoriiu/fenshot/LICENSE','node_modules/@scoriiu/fenshot/package.json',
  'node_modules/@scoriiu/fenshot/model/chess-tiles-v2.onnx',
  'node_modules/@scoriiu/fenshot/dist/tiles.js','node_modules/@scoriiu/fenshot/dist/fen.js',
  'node_modules/onnxruntime-web/dist/ort.wasm.bundle.min.mjs',
  'node_modules/onnxruntime-web/dist/ort-wasm-simd-threaded.wasm',
  'package.json','node_modules/chess.js/dist','node_modules/chess.js/package.json','node_modules/chess.js/LICENSE',
  'node_modules/stockfish/index.js','node_modules/stockfish/package.json','node_modules/stockfish/Copying.txt',
  'node_modules/stockfish/scripts/findEngine.js','node_modules/stockfish/bin/stockfish-19-single.js',
  'node_modules/stockfish/bin/stockfish-19-single.wasm','test/smoke.cjs'
]) cpSync(name,path.join(app,name),{recursive:true})
copyFileSync('README.md',path.join(root,'README.md'))
copyFileSync('LICENSE',path.join(app,'LICENSE'))
console.log(path.join(root,'GazChess.exe'))
