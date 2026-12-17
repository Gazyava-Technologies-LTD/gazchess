const { Worker } = require('node:worker_threads')
const path = require('node:path')
let worker, sequence = 0
const waiting = new Map()

function closeClassifier() {
  const running = worker
  worker = null
  running?.terminate()
  for (const { reject } of waiting.values()) reject(Error('Распознавание остановлено.'))
  waiting.clear()
}

function start() {
  const instance = worker = new Worker(path.join(__dirname, 'classifier.mjs'))
  instance.on('message', ({ id, result, error }) => {
    const job = waiting.get(id)
    if (!job) return
    waiting.delete(id)
    if (error) job.reject(Error(error))
    else job.resolve(result)
  })
  instance.on('error', error => {
    console.error(error)
    if (worker === instance) closeClassifier()
  })
  instance.on('exit', () => {
    if (worker === instance) closeClassifier()
  })
}

function classify(data) {
  if (!(data instanceof Float32Array) || data.length !== 64*1024) throw Error('Invalid board dimensions')
  if (!worker) start()
  return new Promise((resolve, reject) => {
    const id = ++sequence
    waiting.set(id, { resolve, reject })
    worker.postMessage({ id, data }, [data.buffer])
  })
}

module.exports = { classify, closeClassifier }
