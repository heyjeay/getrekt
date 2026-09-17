import { computed, ref } from 'vue'
import { invoke } from '@tauri-apps/api/core'
import { listen, type UnlistenFn } from '@tauri-apps/api/event'
import { log } from '@/config'

export type Phase = 'idle' | 'recording' | 'paused' | 'finished'

export interface RecorderStatus {
  phase: Phase
  elapsedMs: number
  recordingId: string | null
  /** What is being recorded, e.g. "Fortnite" or "Display 1". */
  source: string | null
  error: string | null
}

// Shared per window: every component reads the same status and only one listener exists.
const status = ref<RecorderStatus>({ phase: 'idle', elapsedMs: 0, recordingId: null, source: null, error: null })
const elapsedMs = ref(0)
const busy = ref(false)

let receivedAt = 0
let ticker: number | undefined
let unlisten: UnlistenFn | undefined
let users = 0

function apply(next: RecorderStatus) {
  status.value = next
  receivedAt = performance.now()
  elapsedMs.value = next.elapsedMs
  // Only tick while time is actually moving; paused/idle costs nothing.
  if (next.phase === 'recording') {
    if (ticker === undefined) {
      ticker = window.setInterval(() => {
        elapsedMs.value = status.value.elapsedMs + (performance.now() - receivedAt)
      }, 250)
    }
  } else if (ticker !== undefined) {
    clearInterval(ticker)
    ticker = undefined
  }
}

async function attach() {
  if (users++ > 0) return
  const off = await listen<RecorderStatus>('recorder://status', (event) => {
    log('status', event.payload)
    apply(event.payload)
  })
  // Everyone detached while we were awaiting: don't leave an orphaned listener behind.
  if (users === 0) return off()
  unlisten = off
  apply(await invoke<RecorderStatus>('recorder_status'))
}

function detach() {
  if (--users > 0) return
  unlisten?.()
  unlisten = undefined
  if (ticker !== undefined) clearInterval(ticker)
  ticker = undefined
}

const lastError = ref<string | null>(null)

/** Resolves true when the command succeeded; failures land in lastError instead of throwing. */
async function run(command: string) {
  if (busy.value) return false
  busy.value = true
  lastError.value = null
  try {
    apply(await invoke<RecorderStatus>(command))
    return true
  } catch (error) {
    lastError.value = String(error)
    log(command, 'failed', error)
    return false
  } finally {
    busy.value = false
  }
}

export function formatClock(ms: number, forceHours = false) {
  const total = Math.max(0, Math.floor(ms / 1000))
  const h = Math.floor(total / 3600)
  const m = Math.floor((total % 3600) / 60)
  const s = total % 60
  const pad = (n: number) => String(n).padStart(2, '0')
  return h > 0 || forceHours ? `${pad(h)}:${pad(m)}:${pad(s)}` : `${pad(m)}:${pad(s)}`
}

/** Call attach() in onMounted and detach() in onUnmounted of the owning component. */
export function useRecorder() {
  return {
    status,
    elapsedMs,
    busy,
    lastError,
    clock: computed(() => formatClock(elapsedMs.value)),
    isActive: computed(() => status.value.phase === 'recording' || status.value.phase === 'paused'),
    attach,
    detach,
    start: () => run('recorder_start'),
    stop: () => run('recorder_stop'),
    togglePause: () => run('recorder_toggle_pause'),
  }
}
