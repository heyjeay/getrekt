import { computed, ref } from 'vue'
import { invoke } from '@tauri-apps/api/core'
import { listen } from '@tauri-apps/api/event'

export interface ReplayStatus {
  enabled: boolean
  running: boolean
  seconds: number
  source: string | null
  bufferedMs: number
  diskBytes: number
  saving: boolean
  error: string | null
}

export interface ReplaySaved {
  recordingId: string | null
  source: string | null
  durationMs: number
  error: string | null
}

const status = ref<ReplayStatus | null>(null)
const lastError = ref<string | null>(null)
let started: Promise<void> | undefined

/** Follows the backend buffer for this window's lifetime; one listener per window. */
function load() {
  started ??= (async () => {
    await listen<ReplayStatus>('replay://status', (event) => (status.value = event.payload))
    status.value = await invoke<ReplayStatus>('replay_status')
  })()
  return started
}

export function formatBytes(bytes: number) {
  if (bytes >= 1024 ** 3) return `${(bytes / 1024 ** 3).toFixed(1)} GB`
  return `${Math.round(bytes / 1024 ** 2)} MB`
}

export function formatSeconds(seconds: number) {
  return seconds >= 60 ? `${seconds / 60}m` : `${seconds}s`
}

export function useReplay() {
  return {
    status,
    lastError,
    load,
    ready: computed(() => !!status.value?.running && !status.value.saving),
    /** Saves the last N seconds. The result also arrives as a `replay://saved` event. */
    save: async () => {
      lastError.value = null
      try {
        return await invoke<ReplaySaved>('replay_save')
      } catch (error) {
        lastError.value = String(error)
        return null
      }
    },
  }
}
