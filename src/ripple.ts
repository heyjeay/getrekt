import { log } from './config'

/**
 * The press ripple: a small water simulation, one canvas pixel per cell of button, stretched up
 * without smoothing so it reads as pixels rather than as a gradient.
 *
 * Ported from the menu effect in krp_spectre, which is the look this is meant to match. The
 * simulation is the same classic one — each cell is pulled toward the average of its four
 * neighbours, minus where it was last step, damped a little every time — and the same trick of
 * stepping slowly while painting smoothly, blending between the last two steps so slow waves
 * travel instead of jumping.
 *
 * What is deliberately not carried over is everything that runs when nobody has pressed
 * anything: there, chosen buttons hold a field for as long as they are on screen, dropping a
 * ripple of their own every few seconds and twinkling lone pixels. That is a menu, and the
 * animation is the point of looking at it. This is a recorder, and a canvas repainting behind
 * every visible button while a game is being captured costs frames that belong to the capture.
 * So a field exists only between a press and the water going still, and the frame loop stops
 * dead when the last one goes.
 */

/** Both fill classes are only ever used on something that behaves like a button. */
const HOSTS = '.gr-fill-soft, .gr-fill-muted'

/** On-screen size of one pixel, as in the menu this came from. */
const CELL = 7

/** How much of a wave survives each step. Lower settles sooner. */
const DAMP = 0.94

/**
 * Milliseconds per simulation step, and how often the blend between steps is painted. The front
 * moves one cell per step, so this is the ripple's speed: a 240px button is 34 cells across and
 * takes about a second to cross.
 */
const STEP_MS = 30
const PAINT_MS = 1000 / 30

/**
 * A wave weaker than FLOOR draws nothing, and a field with no wave above QUIET is finished.
 * QUIET sits above FLOOR on purpose: under it only a handful of cells are drawing, at an alpha
 * in the teens, so what is thrown away is a second of simulation nobody can see.
 */
const FLOOR = 0.04
const QUIET = 0.09

/** Crest and trough, on the wordmark's hue: a lift and a deep. */
const CREST: [number, number, number] = [255, 125, 105]
const TROUGH: [number, number, number] = [68, 5, 3]
const CREST_A = 155
const TROUGH_A = 150

/** Strength of the drop a press makes, and of the one a drag across a cell makes. */
const PRESS = 3
const DRAG = 0.35

type Field = {
  host: HTMLElement
  canvas: HTMLCanvasElement
  ctx: CanvasRenderingContext2D
  image: ImageData
  w: number
  h: number
  a: Float32Array
  b: Float32Array
  stepped: number
  nextStep: number
  cell: number
}

const fields = new Map<HTMLElement, Field>()
const calmer = window.matchMedia('(prefers-reduced-motion: reduce)')
let frame: number | null = null

function makeField(host: HTMLElement): Field | null {
  const w = Math.ceil(host.clientWidth / CELL)
  const h = Math.ceil(host.clientHeight / CELL)
  if (w < 3 || h < 3) return null

  const canvas = document.createElement('canvas')
  canvas.className = 'gr-ripple'
  canvas.width = w
  canvas.height = h
  const ctx = canvas.getContext('2d')
  if (!ctx) return null

  return {
    host,
    canvas,
    ctx,
    image: ctx.createImageData(w, h),
    w,
    h,
    a: new Float32Array(w * h),
    b: new Float32Array(w * h),
    stepped: 0,
    nextStep: 0,
    cell: -1,
  }
}

/** A press lands over three cells each way, so it starts as a blob rather than a single point. */
function drop(f: Field, x: number, y: number, power: number) {
  for (let dy = -1; dy <= 1; dy++) {
    for (let dx = -1; dx <= 1; dx++) {
      const cx = x + dx
      const cy = y + dy
      if (cx > 0 && cy > 0 && cx < f.w - 1 && cy < f.h - 1) f.a[cy * f.w + cx] += power
    }
  }
}

function simulate(f: Field) {
  const { w, h, a, b } = f
  for (let y = 1; y < h - 1; y++) {
    for (let x = 1; x < w - 1; x++) {
      const i = y * w + x
      b[i] = ((a[i - 1] + a[i + 1] + a[i - w] + a[i + w]) / 2 - b[i]) * DAMP
    }
  }
  // The newest step becomes a; the one before it stays in b, to blend from while painting.
  f.a = b
  f.b = a
}

/** Paints a field and answers whether there is still anything moving in it. */
function step(f: Field, now: number): boolean {
  if (now >= f.nextStep) {
    simulate(f)
    f.stepped = now
    f.nextStep = now + STEP_MS
  }

  // Between two simulation steps, so the waves travel rather than move in jumps.
  const blend = Math.min(1, (now - f.stepped) / STEP_MS)
  const newer = f.a
  const older = f.b
  const data = f.image.data
  // The tallest wave anywhere, not the average: an average over the whole grid falls below any
  // fixed threshold simply by the button being wide, and the field is swept away mid-ripple.
  let peak = 0

  for (let c = 0; c < f.w * f.h; c++) {
    const wave = older[c] + (newer[c] - older[c]) * blend
    if (Math.abs(wave) > peak) peak = Math.abs(wave)
    const p = c * 4
    if (wave >= 0) {
      const light = Math.min(1, wave)
      data[p] = CREST[0]
      data[p + 1] = CREST[1]
      data[p + 2] = CREST[2]
      data[p + 3] = light < FLOOR ? 0 : light * CREST_A
    } else {
      const dark = Math.min(1, -wave)
      data[p] = TROUGH[0]
      data[p + 1] = TROUGH[1]
      data[p + 2] = TROUGH[2]
      data[p + 3] = dark < FLOOR ? 0 : dark * TROUGH_A
    }
  }

  f.ctx.putImageData(f.image, 0, 0)
  return peak > QUIET
}

function loop(now: number) {
  fields.forEach((f, host) => {
    // The button may have been unmounted mid-ripple, which takes the canvas with it.
    if (!f.canvas.isConnected || !step(f, now)) {
      f.canvas.remove()
      host.classList.remove('gr-rippling')
      fields.delete(host)
    }
  })
}

/**
 * The one frame loop. It owns `frame` by itself: having the painting half schedule its own
 * callback as well left two chains running over the same variable, so the throttle below applied
 * to one of them and the other ran flat out.
 */
let painted = 0
function tick(now: number) {
  if (now - painted >= PAINT_MS) {
    painted = now
    loop(now)
  }
  if (fields.size === 0) {
    frame = null
    log('ripple loop stopped')
    return
  }
  frame = requestAnimationFrame(tick)
}

function start() {
  if (frame !== null) return
  painted = 0
  frame = requestAnimationFrame(tick)
  log('ripple loop started')
}

/** Where in a field's grid a pointer is, or null if it is not over one. */
function cellUnder(f: Field, event: PointerEvent) {
  const box = f.host.getBoundingClientRect()
  if (!box.width || !box.height) return null
  return {
    x: Math.floor(((event.clientX - box.left) / box.width) * f.w),
    y: Math.floor(((event.clientY - box.top) / box.height) * f.h),
  }
}

function hostOf(event: PointerEvent) {
  const on = (event.target as Element | null)?.closest?.(HOSTS) as HTMLElement | null
  if (!on) return null
  // A disabled button does nothing, so it should not look like it did something.
  if (on.matches(':disabled') || on.getAttribute('aria-disabled') === 'true') return null
  return on
}

function press(event: PointerEvent) {
  if (event.button !== 0 || calmer.matches) return
  const host = hostOf(event)
  if (!host) return

  // A second press goes into the water already there rather than starting a new canvas.
  let f = fields.get(host)
  if (!f) {
    const made = makeField(host)
    if (!made) return
    f = made
    fields.set(host, f)
    host.classList.add('gr-rippling')
  }
  // Re-attached as well as attached: a render can replace the button's children while its water
  // is still moving, and the canvas goes with them.
  if (!f.canvas.isConnected) host.append(f.canvas)

  const at = cellUnder(f, event)
  if (!at) return
  drop(f, at.x, at.y, PRESS)
  f.nextStep = 0
  start()
  log('ripple at cell', at.x, at.y, 'of', f.w, 'x', f.h)
}

/**
 * Hover. The cursor trails its own small wake across a button, one drop per cell it crosses, so
 * the water is already moving by the time anything is pressed.
 *
 * This costs nothing at rest, which is the whole reason it is allowed to start a field: stop
 * moving and no more drops go in, the water settles within the second, and the field and its
 * frame loop go with it. A button nobody is pointing at is never simulated.
 */
function hover(event: PointerEvent) {
  if (calmer.matches) return
  const host = hostOf(event)
  if (!host) return

  let f = fields.get(host)
  if (!f) {
    const made = makeField(host)
    if (!made) return
    f = made
    fields.set(host, f)
    host.classList.add('gr-rippling')
  }
  if (!f.canvas.isConnected) host.append(f.canvas)

  const at = cellUnder(f, event)
  if (!at) return
  // One drop per cell, not per event: a mouse reports far more often than the grid is wide.
  const cell = at.y * f.w + at.x
  if (cell === f.cell) return
  f.cell = cell
  drop(f, at.x, at.y, DRAG)
  start()
}

/** Listens for the life of the window; there is nothing to tear down. */
export function installRipples() {
  // Captured, so a button whose own handler stops the event still answers the press.
  window.addEventListener('pointerdown', press, { capture: true, passive: true })
  window.addEventListener('pointermove', hover, { capture: true, passive: true })
}
