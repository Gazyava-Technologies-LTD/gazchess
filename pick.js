let start, area
const outline = document.querySelector('div')
window.onkeydown = e => { if (e.key === 'Escape') gaz.selected(null) }
window.onpointerdown = e => {
  if (e.button !== 0) return gaz.selected(null)
  start = { x: e.clientX, y: e.clientY }
  document.querySelector('p').hidden = true
  document.body.setPointerCapture(e.pointerId)
}
window.onpointermove = e => {
  if (!start) return
  const dx = e.clientX - start.x, dy = e.clientY - start.y
  const size = Math.min(Math.round((Math.abs(dx) + Math.abs(dy)) / 2),
    dx < 0 ? start.x : innerWidth - start.x, dy < 0 ? start.y : innerHeight - start.y)
  const x = start.x - (dx < 0 ? size : 0), y = start.y - (dy < 0 ? size : 0)
  Object.assign(outline.style, { left: x+'px', top: y+'px', width: size+'px', height: size+'px' })
  area = size < 180 ? null : { x: x/innerWidth, y: y/innerHeight, size: size/innerWidth }
}
window.onpointerup = () => gaz.selected(area)
