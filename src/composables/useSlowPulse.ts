import { onUnmounted, ref, watch, type Ref } from 'vue'

const TICK_MS = 83

/**
 * An opacity that fades `max → min → max` every `periodMs` while `active` is true.
 *
 * For indicators that stay on for minutes or hours (recording, Reclip buffer). It updates ~12 times a
 * second from a timer instead of a CSS animation: Chromium repaints CSS animations on every display
 * refresh, even stepped ones, which on a 240 Hz screen held the WebView at half a CPU core.
 */
export function useSlowPulse(active: Ref<boolean>, { periodMs = 2800, min = 0.25, max = 1 } = {}) {
  const opacity = ref(max)
  const reducedMotion = window.matchMedia('(prefers-reduced-motion: reduce)')
  let timer: number | undefined

  function stop() {
    if (timer !== undefined) clearInterval(timer)
    timer = undefined
    opacity.value = max
  }

  watch(
    active,
    (on) => {
      stop()
      if (!on || reducedMotion.matches) return
      const start = performance.now()
      const mid = (max + min) / 2
      const amplitude = (max - min) / 2
      timer = window.setInterval(() => {
        const phase = ((performance.now() - start) % periodMs) / periodMs
        opacity.value = mid + amplitude * Math.cos(phase * 2 * Math.PI)
      }, TICK_MS)
    },
    { immediate: true },
  )

  onUnmounted(stop)
  return opacity
}
