import test from 'node:test'
import assert from 'node:assert/strict'
import { findBoard } from '../detect.mjs'

function frame(width = 1920, height = 1080) {
  const data = new Uint8ClampedArray(width*height*4)
  data.fill(32)
  return {data,width,height}
}

// Keep a piece on every file and rank, including both central squares that
// used to provide the reference colours. Simulate highlighted moves and labels.
function draw(image, {x,y,size}, striped = false) {
  const {data,width} = image
  const pieces = [
    'r....rk.', '.p.q.ppp', 'p.bppn..', '..p.P...',
    '..PP....', '.PN..N..', 'P..Q.PPP', 'R....RK.'
  ]
  for (let j = 0; j < size; j++) {
    for (let i = 0; i < size; i++) {
      const u = (i+.5)*8/size, v = (j+.5)*8/size
      const col = Math.floor(u), row = Math.floor(v)
      const piece = pieces[row][col]
      const light = (col+(striped ? 0 : row))%2 === 0
      const selected = [18,20,27,42].includes(8*row+col)
      let colour = selected ? 160 : light ? 226 : 104
      if (piece !== '.' && Math.abs(u%1-.5)<.31 && Math.abs(v%1-.5)<.42) {
        colour = piece.toLowerCase()===piece ? 9 : 249
      }
      if ((col===0 && u<.16 && v%1<.18) || (row===7 && v>7.84 && u%1>.84)) colour = 245
      const p = 4*((j+y)*width+i+x)
      data[p] = colour
      data[p+1] = light ? 157 : 163
      data[p+2] = selected ? 57 : 178
    }
  }
}

test('Find a crowded midgame board at different sizes and offsets', () => {
  for (const box of [
    {x:457,y:264,size:656}, {x:30,y:81,size:240}, {x:0,y:0,size:800}, {x:3,y:2,size:216},
    {x:70,y:49,size:709}, {x:301,y:84,size:643}, {x:764,y:27,size:413}
  ]) {
    const image = frame()
    draw(image,box)
    const found = findBoard(image)
    assert.ok(found, JSON.stringify(box))
    for (const axis of ['x','y','size']) {
      assert.ok(Math.abs(found[axis]-box[axis]) <= (box.size%8 ? 1 : 0), JSON.stringify({box, found}))
    }
  }
})

test('Choose the main board over a small preview and ignore unrelated stripes', () => {
  const image = frame()
  draw(image,{x:40,y:20,size:360},true)
  assert.equal(findBoard(image),undefined)
  draw(image,{x:30,y:412,size:272})
  const main = {x:534,y:120,size:768}
  draw(image, main)
  assert.deepEqual(findBoard(image),main)
})

test('Blank and tiny frames have no board', () => {
  assert.equal(findBoard(frame()),undefined)
  assert.equal(findBoard(frame(100,100)),undefined)
})

test('Antialiased boundaries remain accurate to a video pixel', () => {
  const image = frame(953,847)
  const box = {x:145,y:47,size:655}
  draw(image, box)
  const {data,width} = image
  for (let i=data.length-1; i>=4*width+4; i--) {
    data[i] = (data[i]+data[i-4]+data[i-4*width]+data[i-4*width-4])/4
  }
  const found = findBoard(image)
  for (const axis of ['x','y','size']) assert.ok(Math.abs(found[axis]-box[axis]) <= 1)
})
