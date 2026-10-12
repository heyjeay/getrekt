import { ref } from 'vue'
import { invoke, convertFileSrc } from '@tauri-apps/api/core'
import { log } from '@/config'
import { useSharing } from './useSharing'
import { useStorage } from './useStorage'
import { clipVideoUrl } from '@/p2p/host'

export interface Recording {
  id: string
  title: string
  caption: string
  createdAt: number
  durationMs: number
  width: number
  height: number
  posted: boolean
  /** Kept out of the way of a clear-out, and findable from the Starred pill. */
  starred: boolean
  /** What was recorded, e.g. "Fortnite" or "Display 1". */
  source: string
  isGame: boolean
  /** File size on disk, measured when the library is read. */
  bytes: number
  /** Smart highlights found in it. */
  highlights: number
  /** Frames a second the game drew while it was captured; missing on older clips. */
  sourceFps?: number
  videoPath: string
  thumbPath: string
}

export interface RecordingPatch {
  title?: string
  caption?: string
  posted?: boolean
  starred?: boolean
}

const recordings = ref<Recording[]>([])
const loading = ref(false)
const loaded = ref(false)

async function refresh() {
  loading.value = true
  // Clips changed, so the space they take has too.
  useStorage().invalidate()
  try {
    recordings.value = await invoke<Recording[]>('list_recordings')
    loaded.value = true
    log('library', recordings.value.length, 'clips')
  } finally {
    loading.value = false
  }
}

function replace(next: Recording) {
  const i = recordings.value.findIndex((r) => r.id === next.id)
  if (i >= 0) recordings.value[i] = next
  else recordings.value.unshift(next)
}

async function get(id: string) {
  const cached = recordings.value.find((r) => r.id === id)
  if (cached) return cached
  const fresh = await invoke<Recording>('get_recording', { id })
  replace(fresh)
  return fresh
}

async function update(id: string, patch: RecordingPatch) {
  const next = await invoke<Recording>('update_recording', { id, patch })
  replace(next)
  return next
}

async function remove(id: string) {
  await invoke('delete_recording', { id })
  recordings.value = recordings.value.filter((r) => r.id !== id)
  useStorage().invalidate()
  useStorage().load()
}

function reveal(id: string) {
  return invoke('reveal_recording', { id })
}

/** The clip's file on the clipboard, so it can be pasted into Discord like a screenshot. */
function copy(id: string) {
  return invoke('copy_recording', { id })
}

/**
 * Plays through this PC's local streaming server when it's up: proper HTTP range requests keep large
 * 1440p60 clips smooth, where the webview's file protocol can stutter. Falls back to the file protocol.
 */
export const videoSrc = (r: Recording) => {
  const host = useSharing().localHost.value
  return host ? clipVideoUrl(host, r.id) : convertFileSrc(r.videoPath)
}
export const thumbSrc = (r: Recording) => (r.thumbPath ? convertFileSrc(r.thumbPath) : '')

export function useLibrary() {
  return { recordings, loading, loaded, refresh, get, update, remove, reveal, copy }
}
