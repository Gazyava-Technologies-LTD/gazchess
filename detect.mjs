// All coordinates are pixels in the video frame. Only look at the small
// checkerboard intersections, so occupied ranks work as well as empty ones.
const radius = 3
const minCell = 22

function delta(data, i, j) {
  return Math.max(Math.abs(data[i] - data[j]), Math.abs(data[i+1] - data[j+1]), Math.abs(data[i+2] - data[j+2]))
}

function crossing(data, index, stride) {
  const left = index - radius*4, right = index + radius*4
  const dy = stride*radius
  return delta(data, left-dy, right-dy) >= 18 &&
    delta(data, left-dy, right+dy) < 14 && delta(data, right-dy, left+dy) < 14
}

function intersections(data, w, h) {
  const stride = 4*w, rows = new Map()
  for (let y = radius; y < h-radius; y += radius) {
    let start
    for (let x = radius; x <= w-radius; x++) {
      if (x < w-radius && crossing(data, y*stride+x*4, stride)) {
        start ??= x
        continue
      }
      if (start === undefined) continue
      const center = Math.floor((start+x)/2), length = x-start
      start = undefined
      if (length < 2 || length > radius*2+1) continue
      // Collapse each cluster of matching pixels to a single corner.
      const i = y*stride + center*4
      let a = 0, b = 0
      while (a > -radius && y+a > radius && crossing(data,i+(a-1)*stride,stride)) a--
      if (a <= -radius) continue
      while (b < 2*radius && y+b+1 < h-radius && crossing(data,i+(b+1)*stride,stride)) b++
      const row = y + Math.round((a+b)/2)
      if (!rows.has(row)) rows.set(row, [])
      rows.get(row).push(center)
    }
  }
  return rows
}

// Fit at least four of the seven internal boundaries. Selection highlights,
// coordinates and arrows can hide some of the other intersections.
function* grids(xs, y, w, h) {
  const maxCell = (Math.min(w,h)+3)/8
  for (let l = 0; l+3 < xs.length; l++) {
    for (let r = l+3; r < xs.length; r++) {
      const span = xs[r]-xs[l]
      if (span > 6*maxCell+2) break
      for (let steps = 6; steps >= 3; steps--) {
        const cell = span/steps
        if (cell < minCell || cell > maxCell) continue
        let matches = 2, j = l+1
        for (let k = 1; k < steps; k++) {
          const x = xs[l]+cell*k
          while (j < r && xs[j] < x-2) j++
          if (j < r && xs[j] <= x+2) matches++
        }
        if (matches < Math.max(4,steps-1)) continue
        const size = Math.round(8*cell)
        for (let file = 1; file+steps <= 7; file++) {
          const left = Math.round(xs[l]-file*cell)
          if (left < -3 || left+size > w+3) continue
          for (let rank = 1; rank <= 7; rank++) {
            const top = Math.round(y-rank*cell)
            if (top < -3 || top+size > h+3) continue
            yield {x:Math.max(0,left), y:Math.max(0,top), size}
          }
        }
      }
    }
  }
}

// Estimate the two dominant square colours independently. No particular
// square has to be empty, nor does the top left need to be the lighter one.
function scoreGrid(data, w, {x,y,size}) {
  const cell = size/8, refs = [0,0], votes = [0,0]
  const samples = []
  for (let row = 0; row < 8; row++) {
    for (let col = 0; col < 8; col++) {
      const parity = (row+col)%2
      const px = x + Math.floor((col + (col === 0 ? .9 : .1))*cell)
      const py = y + Math.floor((row + (row === 0 ? .9 : .1))*cell)
      const offset = 4*(py*w+px)
      samples.push(offset)
      if (!votes[parity]) refs[parity] = offset
      votes[parity] += delta(data, refs[parity], offset) < 16 ? 1 : -1
    }
  }
  if (delta(data,refs[0],refs[1]) < 18) return 0
  let score = 0
  const matches = new Uint8Array(16)
  for (let i = 0; i < 64; i++) {
    const r = i >> 3, c = i%8
    if (delta(data, samples[i], refs[(r+c)%2]) < 16) {
      matches[r]++
      matches[8+c]++
      score++
    }
  }
  if (score < 48 || matches.some(n=>n<3)) return 0
  return score
}

// Fractional square sizes can introduce a pixel or two of drift when
// extrapolating from internal lines. Snap to the closest strong outer edges.
function refine({data,width:w,height:h}, {x,y,size}) {
  function edge(estimate, origin, limit, stride, step) {
    let best = estimate < 4 ? 0 : estimate > limit-4 ? limit : estimate
    // At the frame boundary avoid snapping inward to a nearby row of pieces.
    let high = best === 0 || best === limit ? 750 : 450
    for (let p = Math.max(1,estimate-4); p <= Math.min(limit-1,estimate+4); p++) {
      let strength = 0
      for (let i = 0; i < 32; i++) {
        const index = p*stride + (origin + Math.floor((i+.5)*size/32))*step
        strength += Math.min(42,delta(data,index,index-stride))
      }
      const score = strength - Math.abs(p-estimate)*30
      if (score > high) { high = score; best = p }
    }
    return best
  }
  const left = edge(x,y,w,4,4*w), right = edge(x+size,y,w,4,4*w)
  const top = edge(y,x,h,4*w,4), bottom = edge(y+size,x,h,4*w,4)
  return {x:left, y:top, size:Math.min(w-left,h-top,Math.round((right-left+bottom-top)/2))}
}

export function findBoard({data, width:w, height:h}) {
  if (Math.min(w,h) < 8*minCell) return
  const rows = intersections(data,w,h)
  let best, bestScore = 0
  const seen = new Set()
  for (const [y,xs] of rows) {
    if (xs.length < 4 || xs.length > w/minCell*2) continue
    for (const box of grids(xs, y, w, h)) {
      const key = (box.x*h+box.y)*w+box.size
      if (seen.has(key)) continue
      seen.add(key)
      const quality = scoreGrid(data, w, box)
      const score = quality * box.size
      if (score <= bestScore) continue
      bestScore = score
      best = box
    }
  }
  return best && refine({data,width:w,height:h},best)
}
