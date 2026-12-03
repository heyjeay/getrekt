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
 * How often a field is painted, and how long a simulation step lasts. The front moves one cell
 * per step, so STEP_MS is the ripple's speed.
 *
 * STEP_MS has to be well above PAINT_MS, and that is the whole point of it. Each paint draws the
 * blend between the last two steps, so several paints per step is what carries the water
 * smoothly from one to the next. Set them equal — 30 against 33, as this first was — and the
 * blend clamps to 1 every single frame: no interpolation at all, and the waves jump a whole cell
 * at a time. That is what made it look broken next to the menu it came from.
 */
const PAINT_MS = 1000 / 30
const STEP_MS = 160

/** Pressed, the water runs at this instead for FAST_MS, so the answer arrives at once. */
const FAST_STEP_MS = 45
const FAST_MS = 1400

/** How long a field outlives the last thing that disturbed it. */
const HOLD_MS = 2600

/**
 * Lone pixels that glow up and back down on their own, over this many paints. Most of what makes
 * the surface look alive rather than computed, and it costs a pass over cells already being
 * walked. Only ever on water that something is already disturbing, since a field exists at all
 * only while that is true.
 */
const TWINKLE_RATE = 0.0016
const TWINKLE_LIFE = 75

/** A wave weaker than this draws nothing. */
const FLOOR = 0.03

/*
 * Crest and trough, and the alphas, cell size, damping, step times, hold, floor and twinkle
 * above: all of them the menu's own numbers, not ones chosen again here. Every value this was
 * first shipped with was a little off one of them, and the difference is the whole of why it did
 * not look like the thing it was copied from.
 */
const CREST: [number, number, number] = [255, 120, 80]
const TROUGH: [number, number, number] = [70, 0, 12]
const CREST_A = 170
const TROUGH_A = 190

/** Strength of the drop a press makes. */
const PRESS = 3

/**
 * A field held open on purpose drops its own ripple this often, so the surface is never quite
 * still. The menu's numbers again. Nothing switches this on by itself: a component asks for it
 * through keepRippling and is answerable for turning it off.
 */
const IDLE_MIN_MS = 1500
const IDLE_SPREAD_MS = 2000
const IDLE_POWER = 0.9
const WAKE_POWER = 1.4

type Field = {
  host: HTMLElement
  /** Clips the canvas's one-cell overhang to the button's rounded shape. */
  clip: HTMLElement
  /** The grid without its dead boundary ring: what actually covers the button. */
  live: { w: number; h: number }
  canvas: HTMLCanvasElement
  ctx: CanvasRenderingContext2D
  image: ImageData
  w: number
  h: number
  a: Float32Array
  b: Float32Array
  pop: Float32Array
  stepped: number
  nextStep: number
  stepMs: number
  fastUntil: number
  holdUntil: number
  idle: boolean
  nextDrop: number
}

const fields = new Map<HTMLElement, Field>()
const calmer = window.matchMedia('(prefers-reduced-motion: reduce)')
let frame: number | null = null

function makeField(host: HTMLElement): Field | null {
  /*
   * A ring of cells wider and taller than the button needs, because the simulation never writes
   * its own boundary: `simulate` runs 1..w-2, so the outermost cells hold zero for ever. Sized to
   * the button exactly, that dead ring is a cell of blank all the way round — 7px of 36 on a
   * header button, which is a third of its height and reads as the ripple being cut off before it
   * reaches the edge. So the grid is grown by one cell on each side and the canvas hung one cell
   * outside the button, which puts the dead ring beyond it and the live water edge to edge.
   */
  const live = { w: Math.ceil(host.clientWidth / CELL), h: Math.ceil(host.clientHeight / CELL) }
  if (live.w < 2 || live.h < 2) return null
  const w = live.w + 2
  const h = live.h + 2

  // The wrapper is what clips, so the overhang is cut to the button's own rounded shape without
  // the button itself having to hide what it is meant to let out.
  const clip = document.createElement('span')
  clip.className = 'gr-ripple'

  const canvas = document.createElement('canvas')
  canvas.width = w
  canvas.height = h
  canvas.style.left = `${-100 / live.w}%`
  canvas.style.top = `${-100 / live.h}%`
  canvas.style.width = `${(100 * w) / live.w}%`
  canvas.style.height = `${(100 * h) / live.h}%`
  clip.append(canvas)

  const ctx = canvas.getContext('2d')
  if (!ctx) return null

  return {
    host,
    clip,
    live,
    canvas,
    ctx,
    image: ctx.createImageData(w, h),
    w,
    h,
    a: new Float32Array(w * h),
    b: new Float32Array(w * h),
    pop: new Float32Array(w * h),
    stepped: 0,
    nextStep: 0,
    stepMs: STEP_MS,
    fastUntil: 0,
    holdUntil: 0,
    idle: false,
    nextDrop: 0,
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
  if (f.idle && now >= f.nextDrop) {
    f.nextDrop = now + IDLE_MIN_MS + Math.random() * IDLE_SPREAD_MS
    drop(f, 1 + Math.floor(Math.random() * (f.w - 2)), 1 + Math.floor(Math.random() * (f.h - 2)), IDLE_POWER)
  }
  if (now >= f.nextStep) {
    simulate(f)
    f.stepped = now
    f.stepMs = now < f.fastUntil ? FAST_STEP_MS : STEP_MS
    f.nextStep = now + f.stepMs
  }

  // Between two simulation steps, so the waves travel rather than move in jumps.
  const blend = Math.min(1, (now - f.stepped) / f.stepMs)
  const newer = f.a
  const older = f.b
  const data = f.image.data
  const pop = f.pop

  // Start a few more lone pixels glowing, somewhere.
  let starting = f.w * f.h * TWINKLE_RATE
  while (starting > Math.random()) {
    const at = Math.floor(Math.random() * f.w * f.h)
    if (pop[at] === 0) pop[at] = 1
    starting -= 1
  }

  for (let c = 0; c < f.w * f.h; c++) {
    const wave = older[c] + (newer[c] - older[c]) * blend
    let glow = 0
    if (pop[c] > 0) {
      glow = Math.sin((pop[c] / TWINKLE_LIFE) * Math.PI) * 0.6
      pop[c] = pop[c] >= TWINKLE_LIFE ? 0 : pop[c] + 1
    }
    const p = c * 4
    // Whichever of the two is stronger wins the cell, so a twinkle can lift a shallow trough
    // without ever brightening a deep one.
    const light = Math.min(1, Math.max(0, wave) + glow)
    const dark = Math.min(1, Math.max(0, -wave))
    if (light >= dark) {
      data[p] = CREST[0]
      data[p + 1] = CREST[1]
      data[p + 2] = CREST[2]
      data[p + 3] = light < FLOOR ? 0 : light * CREST_A
    } else {
      data[p] = TROUGH[0]
      data[p + 1] = TROUGH[1]
      data[p + 2] = TROUGH[2]
      data[p + 3] = dark < FLOOR ? 0 : dark * TROUGH_A
    }
  }

  f.ctx.putImageData(f.image, 0, 0)
  // Held for a fixed time rather than until the water reads as still. A wave field passes through
  // near-zero every time it inverts, so asking "is anything still moving" catches it flat and
  // throws the ripple away in the middle of itself.
  return f.idle || now < f.holdUntil
}

function loop(now: number) {
  fields.forEach((f, host) => {
    // Gone from the page, or no longer a button of the kind this draws on: a tab loses its fill
    // class the moment another is chosen, and its water should go with it.
    if (!f.clip.isConnected || !f.host.matches(HOSTS) || !step(f, now)) {
      f.clip.remove()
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
  // Into the live region, which starts one cell in: the button's top-left corner is cell (1, 1).
  const at = (along: number, of: number, cells: number) =>
    Math.max(1, Math.min(cells, 1 + Math.floor((along / of) * cells)))
  return {
    x: at(event.clientX - box.left, box.width, f.live.w),
    y: at(event.clientY - box.top, box.height, f.live.h),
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

  // The same clock the frame loop runs on, rather than the event's own.
  const now = performance.now()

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
  if (!f.clip.isConnected) host.append(f.clip)

  const at = cellUnder(f, event)
  if (!at) return
  drop(f, at.x, at.y, PRESS)
  // Answer the press on the next frame, at the faster speed, and keep the water for a while.
  f.nextStep = 0
  f.fastUntil = now + FAST_MS
  f.holdUntil = now + HOLD_MS
  start()
  log('ripple at cell', at.x, at.y, 'of', f.w, 'x', f.h)
}

/**
 * Listens for the life of the window; there is nothing to tear down.
 *
 * Presses only. Hovering used to leave a wake behind the cursor, which is what the menu this
 * came from does, but on a window you are moving a mouse across all day it reads as something
 * chasing the pointer rather than as water. A button answers being pressed, and the record
 * button moves on its own; nothing else moves because you went past it.
 */
export function installRipples() {
  // Captured, so a button whose own handler stops the event still answers the press.
  window.addEventListener('pointerdown', press, { capture: true, passive: true })
}

/**
 * Holds a button's water open, idling, until it is asked to stop. For the one or two places where
 * the movement is the point rather than an answer to being touched.
 *
 * Deliberately not something a button opts into by a class: a field that never expires is the one
 * kind that can quietly cost frames forever, so it is held by a component that can see when it
 * should stop, and released by that same component.
 */
export function keepRippling(host: HTMLElement | null, on: boolean) {
  const had = host ? fields.get(host) : undefined
  if (!on) {
    // Left to run down on its own clock rather than cut off, so it ebbs instead of vanishing.
    if (had) {
      had.idle = false
      had.holdUntil = performance.now() + HOLD_MS
    }
    return
  }
  if (!host || calmer.matches) return

  let f = had
  if (!f) {
    const made = makeField(host)
    if (!made) return
    f = made
    fields.set(host, f)
    host.classList.add('gr-rippling')
    drop(f, f.w >> 1, f.h >> 1, WAKE_POWER)
  }
  if (!f.clip.isConnected) host.append(f.clip)
  f.idle = true
  f.nextDrop = performance.now() + IDLE_MIN_MS
  start()
}
