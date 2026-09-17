import { ref } from 'vue'
import { invoke, convertFileSrc } from '@tauri-apps/api/core'
import { log } from '@/config'

export interface Recording {
  id: string
  title: string
  caption: string
  createdAt: number
  durationMs: number
  width: number
  height: number
  posted: boolean
  /** What was recorded, e.g. "Fortnite" or "Display 1". */
  source: string
  isGame: boolean
  videoPath: string
  thumbPath: string
}

export interface RecordingPatch {
  title?: string
  caption?: string
  posted?: boolean
}

const recordings = ref<Recording[]>([])
const loading = ref(false)
const loaded = ref(false)

async function refresh() {
  loading.value = true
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
}

function reveal(id: string) {
  return invoke('reveal_recording', { id })
}

export const videoSrc = (r: Recording) => convertFileSrc(r.videoPath)
export const thumbSrc = (r: Recording) => (r.thumbPath ? convertFileSrc(r.thumbPath) : '')

export function useLibrary() {
  return { recordings, loading, loaded, refresh, get, update, remove, reveal }
}
