import { onUnmounted, ref, shallowRef, watch, type Ref } from 'vue'
import { invoke } from '@tauri-apps/api/core'
import { log } from '@/config'

export interface VideoInfo {
  codec: string
  width: number
  height: number
  frames: number
  fps: number
  bitrateKbps: number
  keyframeIntervalMs: number
  longestFrameMs: number
}

export interface AudioInfo {
  codec: string
  sampleRate: number
  channels: number
  bitrateKbps: number
}

export interface ClipStats {
  fileBytes: number
  durationMs: number
  totalBitrateKbps: number
  video: VideoInfo
  audio: AudioInfo | null
}

export interface Smoothness {
  analyzedSeconds: number
  /** Frames per second that actually changed: what the eye reads as smoothness. */
  uniqueFps: number
  /** Frames that look like the one before: still moments plus duplicates. */
  repeatedPercent: number
  /** Bit-for-bit copies of the frame before: frames the capture had to fill in. */
  duplicatedPercent: number
  longestFreezeMs: number
  perSecond: number[]
}

export interface CaptureFormat {
  captureWidth: number
  captureHeight: number
  width: number
  height: number
  bitrateKbps: number
  fps: number
}

export interface LiveCapture {
  source: string
  deliveredFps: number
  encodedFps: number
  format: CaptureFormat | null
  encoder: string
}

export interface CaptureStats {
  recording: LiveCapture | null
  replay: LiveCapture | null
}

const LIVE_POLL_MS = 1000

export function formatBitrate(kbps: number) {
  return kbps >= 1000 ? `${(kbps / 1000).toFixed(1)} Mbps` : `${kbps} kbps`
}

/**
 * Stats for one clip while `active` is true: file info straight away, smoothness on request, and
 * live capture rates polled once a second. Polling stops as soon as the panel closes or unmounts.
 */
export function useClipStats(id: Ref<string>, active: Ref<boolean>) {
  const stats = shallowRef<ClipStats | null>(null)
  const smoothness = shallowRef<Smoothness | null>(null)
  const live = shallowRef<CaptureStats | null>(null)
  const error = ref<string | null>(null)
  const measuring = ref(false)
  let timer: number | undefined
  let disposed = false

  async function loadStats() {
    error.value = null
    try {
      const clipId = id.value
      const result = await invoke<ClipStats>('clip_stats', { id: clipId })
      if (!disposed && clipId === id.value) stats.value = result
    } catch (e) {
      error.value = String(e)
      log('clip_stats failed', e)
    }
  }

  async function measure() {
    if (measuring.value) return
    measuring.value = true
    try {
      const clipId = id.value
      const result = await invoke<Smoothness>('clip_smoothness', { id: clipId })
      if (!disposed && clipId === id.value) smoothness.value = result
    } catch (e) {
      error.value = String(e)
      log('clip_smoothness failed', e)
    } finally {
      measuring.value = false
    }
  }

  async function poll() {
    try {
      const result = await invoke<CaptureStats>('capture_stats')
      if (!disposed && active.value) live.value = result
    } catch (e) {
      log('capture_stats failed', e)
    }
  }

  function stopPolling() {
    if (timer !== undefined) clearInterval(timer)
    timer = undefined
  }

  watch(
    [active, id],
    ([on], previous) => {
      if (previous && previous[1] !== id.value) {
        stats.value = null
        smoothness.value = null
      }
      stopPolling()
      if (!on) return
      if (!stats.value) loadStats()
      // The first reading only primes the rate counters; real numbers arrive on the next tick.
      poll()
      timer = window.setInterval(poll, LIVE_POLL_MS)
    },
    { immediate: true },
  )

  onUnmounted(() => {
    disposed = true
    stopPolling()
  })

  return { stats, smoothness, live, error, measuring, measure }
}
