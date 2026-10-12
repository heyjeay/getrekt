import { computed, ref } from 'vue'
import { invoke } from '@tauri-apps/api/core'
import { log } from '@/config'

export interface StorageUsage {
  dir: string
  clipBytes: number
  clipCount: number
  /** Videos left behind by recordings that never finished (a crash or a forced quit). */
  orphanBytes: number
  orphanCount: number
  /** What the Reclip buffer is holding in the temp folder right now. */
  bufferBytes: number
  driveTotal: number
  driveFree: number
  /** e.g. "C:" */
  drive: string
}

/** Walking the folder costs a few file reads; don't redo it on every navigation. */
const MIN_REFRESH_MS = 15 * 1000

const usage = ref<StorageUsage | null>(null)
const loading = ref(false)
let fetchedAt = 0

async function load(force = false) {
  if (loading.value || (!force && usage.value && Date.now() - fetchedAt < MIN_REFRESH_MS)) return
  loading.value = true
  try {
    usage.value = await invoke<StorageUsage>('storage_usage')
    fetchedAt = Date.now()
  } catch (e) {
    log('storage usage failed', e)
  } finally {
    loading.value = false
  }
}

/** "1.4 GB", "820 MB", "12 KB". */
export function formatSize(bytes: number) {
  if (bytes >= 1024 ** 4) return `${(bytes / 1024 ** 4).toFixed(2)} TB`
  if (bytes >= 1024 ** 3) return `${(bytes / 1024 ** 3).toFixed(bytes >= 10 * 1024 ** 3 ? 0 : 1)} GB`
  if (bytes >= 1024 ** 2) return `${Math.round(bytes / 1024 ** 2)} MB`
  if (bytes >= 1024) return `${Math.round(bytes / 1024)} KB`
  return `${bytes} B`
}

/** Bins leftover videos and re-measures. Returns the bytes reclaimed. */
async function cleanLeftovers() {
  const freed = await invoke<number>('clean_leftovers')
  await load(true)
  return freed
}

/** Forces the next `load` to re-measure: a clip was recorded or deleted. */
function invalidate() {
  fetchedAt = 0
}

export function useStorage() {
  return {
    usage,
    loading,
    load,
    invalidate,
    cleanLeftovers,
    /** Clips as a share of the whole drive, for the bar. */
    clipShare: computed(() => {
      const u = usage.value
      return u && u.driveTotal > 0 ? (u.clipBytes / u.driveTotal) * 100 : 0
    }),
    /** Everything else on the drive that isn't GetRekt's clips or free space. */
    otherShare: computed(() => {
      const u = usage.value
      if (!u || u.driveTotal <= 0) return 0
      const other = Math.max(0, u.driveTotal - u.driveFree - u.clipBytes)
      return (other / u.driveTotal) * 100
    }),
  }
}
