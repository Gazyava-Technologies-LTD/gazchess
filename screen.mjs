import { findBoard } from './vision.mjs'
import { recognize, readNext, reverse } from './recognition.mjs'

const delay = ms => new Promise(resolve => setTimeout(resolve, ms))

// Ignore compression noise but wait for dragging/animations to settle.
function sameFrame(a, b) {
  if (!a || a.width !== b.width || a.height !== b.height) return false
  const step = Math.max(1,Math.floor(a.width/160))
  let different = 0
  for (let y=0;y<a.height;y+=step) for (let x=0;x<a.width;x+=step) {
    const i = (y*a.width+x)*4
    if (Math.abs(a.data[i]-b.data[i]) + Math.abs(a.data[i+1]-b.data[i+1]) +
        Math.abs(a.data[i+2]-b.data[i+2]) > 50 && ++different >= 8) return false
  }
  return true
}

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
    clearTimeout(this.timer)
    this.sample = null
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
    this.width = w
    this.height = h
    let initial = this.frame(this.box)
    for (let n=0; n<7; n++) {
      await delay(165)
      if (this.cancelled) return
      const current = this.frame(this.box)
      if (sameFrame(initial,current)) {
        const result = await recognize(current, known, gaz.classify)
        if (this.cancelled) return
        this.sample = current
        this.model = result.model
        this.flipped = result.flipped
        this.raw = result.raw
        this.timer = setTimeout(()=>this.tick(),140)
        return result
      }
      initial = current
    }
    throw Error('Доска движется. Дождись конца анимации.')
  }

  async tick() {
    if (this.cancelled) return
    if (this.video.videoWidth !== this.width || this.video.videoHeight !== this.height) {
      return this.onEnd('Размер экрана изменился. Повтори поиск.')
    }
    try {
      const image = this.frame(this.box)
      if (!sameFrame(this.sample,image)) {
        this.sample = image
        this.changed = true
      } else if (this.changed) {
        const raw = await readNext(image, this.model, gaz.classify)
        if (this.cancelled) return
        this.raw = raw
        this.changed = false
        this.onFrame(raw && this.flipped ? reverse(raw) : raw)
      }
      this.timer = setTimeout(()=>this.tick(),145)
    } catch (error) {
      console.error(error)
      if (!this.cancelled) this.onEnd('Не удалось прочитать кадр. Повтори поиск.')
    }
  }
}
