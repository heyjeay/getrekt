import { log } from './config'

/**
 * The press ripple.
 *
 * Rings spread from the point pressed and fade as they travel, the way water answers something
 * dropped in it. There is no Button component to hang this on — 107 buttons across 23 files are
 * plain `<button>` carrying one of the two fill classes — so it listens once at the window and
 * finds its host from the event instead. Nothing to add at a call site, and nothing to forget.
 *
 * Drawn in CSS rather than simulated: one element, animating transform and opacity only, so it
 * stays on the compositor and never touches layout. A per-button canvas would be the honest way
 * to model a wavefront and would cost a frame budget this app spends on recording.
 */

/** Both fill classes are only ever used on something that behaves like a button. */
const HOSTS = '.gr-fill-soft, .gr-fill-muted'

/** Matches the animation in style.css. The node drops itself when it ends; this is the net. */
const LIFE_MS = 620

/** A fast clicker outruns the animation, so past this the oldest goes rather than piling up. */
const MOST = 3

const calmer = window.matchMedia('(prefers-reduced-motion: reduce)')

function spawn(event: PointerEvent) {
  if (event.button !== 0 || calmer.matches) return

  const on = (event.target as Element | null)?.closest?.(HOSTS) as HTMLElement | null
  if (!on) return
  // A disabled button does nothing, so it should not look like it did something.
  if (on.matches(':disabled') || on.getAttribute('aria-disabled') === 'true') return

  const box = on.getBoundingClientRect()
  if (!box.width || !box.height) return

  const x = event.clientX - box.left
  const y = event.clientY - box.top
  // Far enough to leave the button from wherever it was pressed: the distance to its far corner.
  const reach = Math.hypot(Math.max(x, box.width - x), Math.max(y, box.height - y))

  const older = on.getElementsByClassName('gr-ripple')
  while (older.length >= MOST) older[0].remove()

  const clip = document.createElement('span')
  clip.className = 'gr-ripple'
  const rings = document.createElement('span')
  rings.style.left = `${x}px`
  rings.style.top = `${y}px`
  rings.style.width = `${reach * 2}px`
  rings.style.height = `${reach * 2}px`
  clip.append(rings)
  on.append(clip)
  log('ripple at', Math.round(x), Math.round(y), 'reaching', Math.round(reach))

  let timer = 0
  const done = () => {
    window.clearTimeout(timer)
    clip.remove()
  }
  rings.addEventListener('animationend', done, { once: true })
  // An animation never starts on a hidden element, and then the node would stay for good.
  timer = window.setTimeout(done, LIFE_MS + 200)
}

/** Listens for the life of the window; there is nothing to tear down. */
export function installRipples() {
  // Captured, so a button whose own handler stops the event still answers the press.
  window.addEventListener('pointerdown', spawn, { capture: true, passive: true })
}
