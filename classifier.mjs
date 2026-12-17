import { parentPort } from 'node:worker_threads'
import { readFile } from 'node:fs/promises'
import * as ort from './node_modules/onnxruntime-web/dist/ort.wasm.bundle.min.mjs'
import { probsToPlacement } from './node_modules/@scoriiu/fenshot/dist/fen.js'

// Keep inference off the window and main threads. Only normalized 32×32
// tiles reach this worker. Both files are part of the offline build.
const asset = path => readFile(new URL('./node_modules/' + path, import.meta.url))
ort.env.wasm.numThreads = 1
ort.env.wasm.wasmBinary = await asset('onnxruntime-web/dist/ort-wasm-simd-threaded.wasm')
const session = await ort.InferenceSession.create(
  await asset('@scoriiu/fenshot/model/chess-tiles-v2.onnx'),
  { executionProviders: ['wasm'] }
)
parentPort.on('message', async ({ id, data }) => {
  try {
    const tiles = new ort.Tensor('float32', data, [64, 1024])
    const { probs } = await session.run({ tiles })
    parentPort.postMessage({ id, result: probsToPlacement(probs.data) })
  } catch (error) {
    parentPort.postMessage({ id, error: error.message })
  }
})
