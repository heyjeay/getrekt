import { ref, watch, type Ref } from 'vue'
import { log } from '@/config'

/**
 * A ref that remembers itself between runs: which pill was open, which filter was on, the page you
 * were last looking at. Kept in the webview's own storage rather than the settings file, because
 * none of it is a preference anyone would go looking for — it's just where you left off.
 *
 * Storage can be missing or refuse to answer, so every read and write is guarded and the fallback
 * is used when it does. Nothing here is important enough to be worth an error.
 */
const PREFIX = 'getrekt:'

function read<T>(key: string): T | undefined {
  try {
    const stored = window.localStorage.getItem(PREFIX + key)
    return stored === null ? undefined : (JSON.parse(stored) as T)
  } catch (e) {
    log('could not read remembered', key, e)
    return undefined
  }
}

function write(key: string, value: unknown) {
  try {
    window.localStorage.setItem(PREFIX + key, JSON.stringify(value))
  } catch (e) {
    log('could not remember', key, e)
  }
}

/** Reads one without making a ref of it, for a choice that's made before the view exists. */
export function recall<T>(key: string, fallback: T): T {
  return read<T>(key) ?? fallback
}

/** Writes one without a ref, the other half of `recall`. */
export function remember(key: string, value: unknown) {
  write(key, value)
}

/** A ref that writes itself down whenever it changes. */
export function remembered<T>(key: string, fallback: T): Ref<T> {
  const value = ref(read<T>(key) ?? fallback) as Ref<T>
  watch(value, (next) => write(key, next), { deep: typeof fallback === 'object' && fallback !== null })
  return value
}
