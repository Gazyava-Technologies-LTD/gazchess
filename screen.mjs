import { findBoard, calibrate, readBoard } from './vision.mjs'

const delay = ms => new Promise(resolve => setTimeout(resolve, ms))

export class Scanner {
  constructor(onFrame, onEnd) {
    this.onFrame = onFrame
    this.onEnd = onEnd
    this.video = document.createElement('video')
    this.video.muted = true
    this.canvas = document.createElement('canvas')
    this.context = this.canvas.getContext('2d', { willReadFrequently: true })
  }

  stop() {
    this.cancelled = true
    clearInterval(this.interval)
    this.stream?.getTracks().forEach(track => track.stop())
    this.video.srcObject = null
  }

  frame(box) {
    const { video, canvas, context } = this
    const width = box?.size || video.videoWidth
    const height = box?.size || video.videoHeight
    if (canvas.width !== width || canvas.height !== height) {
      canvas.width = width
      canvas.height = height
    }
    context.drawImage(video, box?.x || 0, box?.y || 0, width, height, 0, 0, width, height)
    return context.getImageData(0,0,width,height)
  }

  async start(manual, known) {
    const area = manual ? await gaz.pick() : null
    if (manual && !area) throw Error('Выделение отменено.')
    if (this.cancelled) return
    try {
      this.stream = await navigator.mediaDevices.getDisplayMedia({
        video: { frameRate: { ideal: 6, max: 10 }, width: { ideal: 3840 }, height: { ideal: 2160 } },
        audio: false
      })
      if (this.cancelled) return this.stop()
      this.stream.getVideoTracks()[0].onended = () => this.onEnd('Захват остановлен.')
      this.video.srcObject = this.stream
      await this.video.play()
    } catch { throw Error('Не удалось получить изображение экрана.') }
    await delay(240)
    if (this.cancelled) return
    const { videoWidth: w, videoHeight: h } = this.video
    this.box = area ? { x: Math.round(area.x*w), y: Math.round(area.y*h), size: Math.round(area.size*w) } : findBoard(this.frame())
    if (!this.box) throw Error('Доска не найдена. Выдели её рамкой.')
    const initial = this.frame(this.box)
    this.model = calibrate(initial, known)
    if (readBoard(initial, this.model) !== this.model.reference) throw Error('Не вижу фигуры. Проверь рамку и тему 2D.')
    this.interval = setInterval(() => {
      if (this.video.videoWidth !== w || this.video.videoHeight !== h) return this.onEnd('Размер экрана изменился. Повтори поиск.')
      const board = readBoard(this.frame(this.box), this.model)
      if (board === this.last) this.onFrame(board)
      this.last = board
    }, 160)
    return this.model
  }
}
