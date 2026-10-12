<script setup lang="ts">
import { computed, onMounted, onUnmounted, ref, watch } from 'vue'
import { formatClock } from '@/composables/useRecorder'

export interface Segment {
  startMs: number
  endMs: number
}

const props = withDefaults(
  defineProps<{
    src: string
    durationMs: number
    segments: Segment[]
    selected: number
    currentMs: number
    /** Smart highlights, drawn as markers above the strip. */
    moments?: { startMs: number; endMs: number; score: number }[]
    /** Per-second intensity 0..100, drawn as a graph along the bottom of the strip. */
    intensity?: number[]
  }>(),
  { moments: () => [], intensity: () => [] },
)
const emit = defineEmits<{
  seek: [ms: number]
  moment: [index: number]
  select: [index: number]
  /** Live while dragging a handle; `done` is true on release, when it becomes an undo step. */
  resize: [segments: Segment[], done: boolean]
}>()

/** Shortest section a handle can make, so a section can't collapse to nothing. */
const MIN_MS = 200

const track = ref<HTMLDivElement>()
const width = ref(0)
const frames = ref<HTMLCanvasElement[]>([])
const frameCount = computed(() => Math.max(4, Math.min(40, Math.round(width.value / 88))))

const pct = (ms: number) => (props.durationMs ? (ms / props.durationMs) * 100 : 0)
const cuts = computed(() => {
  // The gaps between kept sections, drawn as struck-out regions.
  const out: Segment[] = []
  let at = 0
  for (const s of props.segments) {
    if (s.startMs > at) out.push({ startMs: at, endMs: s.startMs })
    at = s.endMs
  }
  if (at < props.durationMs) out.push({ startMs: at, endMs: props.durationMs })
  return out
})

// --- Filmstrip -------------------------------------------------------------------------------
// Frames are drawn from a second, muted video element, seeking to evenly spaced times. The canvases
// are only displayed, never read back, so the video's origin doesn't matter.
let stripToken = 0
async function drawFilmstrip() {
  const token = ++stripToken
  const count = frameCount.value
  if (!props.src || !props.durationMs || !count) return
  const probe = document.createElement('video')
  probe.muted = true
  probe.preload = 'auto'
  probe.src = props.src
  try {
    await new Promise<void>((resolve, reject) => {
      probe.addEventListener('loadeddata', () => resolve(), { once: true })
      probe.addEventListener('error', () => reject(new Error('video failed')), { once: true })
    })
    for (let i = 0; i < count; i++) {
      if (token !== stripToken) return
      const canvas = frames.value[i]
      if (!canvas) continue
      probe.currentTime = ((i + 0.5) / count) * (props.durationMs / 1000)
      await new Promise((resolve) => probe.addEventListener('seeked', resolve, { once: true }))
      const ctx = canvas.getContext('2d')
      ctx?.drawImage(probe, 0, 0, canvas.width, canvas.height)
    }
  } catch {
    // A missing strip is cosmetic; the timeline still works.
  } finally {
    probe.removeAttribute('src')
    probe.load()
  }
}

let resizeObserver: ResizeObserver | undefined
let redrawTimer: number | undefined
onMounted(() => {
  resizeObserver = new ResizeObserver(([entry]) => {
    width.value = entry.contentRect.width
    clearTimeout(redrawTimer)
    redrawTimer = window.setTimeout(drawFilmstrip, 200)
  })
  if (track.value) resizeObserver.observe(track.value)
})
watch(() => [props.src, props.durationMs], () => drawFilmstrip())

// --- Scrubbing and handles ---------------------------------------------------------------------
function msAt(clientX: number) {
  const rect = track.value?.getBoundingClientRect()
  if (!rect || !rect.width) return 0
  return Math.min(props.durationMs, Math.max(0, ((clientX - rect.left) / rect.width) * props.durationMs))
}

let stopDrag: (() => void) | undefined

function follow(onMove: (ms: number) => void, onDone?: () => void) {
  stopDrag?.()
  const move = (e: PointerEvent) => onMove(msAt(e.clientX))
  const up = () => {
    stop()
    onDone?.()
  }
  const stop = () => {
    window.removeEventListener('pointermove', move)
    window.removeEventListener('pointerup', up)
    stopDrag = undefined
  }
  window.addEventListener('pointermove', move)
  window.addEventListener('pointerup', up)
  stopDrag = stop
}

function scrub(e: PointerEvent) {
  const ms = msAt(e.clientX)
  const hit = props.segments.findIndex((s) => ms >= s.startMs && ms <= s.endMs)
  if (hit >= 0) emit('select', hit)
  emit('seek', ms)
  follow((at) => emit('seek', at))
}

function grab(index: number, edge: 'start' | 'end', e: PointerEvent) {
  e.stopPropagation()
  emit('select', index)
  let latest = props.segments
  const resize = (ms: number) => {
    const next = props.segments.map((s) => ({ ...s }))
    const seg = next[index]
    const prevEnd = index > 0 ? next[index - 1].endMs : 0
    const nextStart = index < next.length - 1 ? next[index + 1].startMs : props.durationMs
    if (edge === 'start') seg.startMs = Math.round(Math.min(Math.max(ms, prevEnd), seg.endMs - MIN_MS))
    else seg.endMs = Math.round(Math.max(Math.min(ms, nextStart), seg.startMs + MIN_MS))
    latest = next
    emit('resize', next, false)
    emit('seek', edge === 'start' ? seg.startMs : seg.endMs)
  }
  follow(resize, () => emit('resize', latest, true))
}

onUnmounted(() => {
  stripToken++
  stopDrag?.()
  resizeObserver?.disconnect()
  clearTimeout(redrawTimer)
})
</script>

<template>
  <div class="select-none">
    <div class="mb-1.5 flex justify-between px-0.5 text-[10px] font-bold text-stone-500 tabular-nums">
      <span>0:00</span>
      <span>{{ formatClock(durationMs) }}</span>
    </div>

    <!-- Highlight markers -->
    <div v-if="moments.length" class="relative mb-1 h-4">
      <button
        v-for="(m, i) in moments"
        :key="`m-${i}`"
        type="button"
        class="absolute top-0 flex h-4 items-center justify-center rounded-md bg-[rgb(var(--accent-rgb)/0.35)] text-[9px] font-black text-white ring-1 ring-[rgb(var(--accent-tint-rgb)/0.6)] transition hover:bg-[rgb(var(--accent-rgb)/0.6)]"
        :style="{ left: `${pct(m.startMs)}%`, width: `${pct(m.endMs - m.startMs)}%` }"
        :title="`Highlight ${i + 1}`"
        @click="emit('moment', i)"
      >
        ✦ {{ i + 1 }}
      </button>
    </div>

    <div
      ref="track"
      class="relative h-16 cursor-pointer overflow-hidden rounded-xl bg-black/40 ring-1 ring-white/[0.06] sm:h-[72px]"
      role="slider"
      aria-label="Timeline"
      :aria-valuemax="durationMs"
      :aria-valuenow="Math.round(currentMs)"
      @pointerdown="scrub"
    >
      <!-- Filmstrip -->
      <div class="absolute inset-0 flex">
        <canvas
          v-for="i in frameCount"
          :key="`${i}-${frameCount}`"
          :ref="(el) => (frames[i - 1] = el as HTMLCanvasElement)"
          width="160"
          height="90"
          class="h-full min-w-0 flex-1 object-cover opacity-80"
        />
      </div>

      <!-- How intense each second sounds -->
      <div v-if="intensity.length" class="pointer-events-none absolute inset-x-0 bottom-0 flex h-1/3 items-end opacity-80">
        <span
          v-for="(v, i) in intensity"
          :key="`i-${i}`"
          class="min-w-0 flex-1 bg-gradient-to-t from-[rgb(var(--accent-rgb)/0.9)] to-[rgb(var(--accent-tint-rgb)/0.5)]"
          :style="{ height: `${Math.max(4, v)}%` }"
        />
      </div>

      <!-- Cut regions -->
      <div
        v-for="(cut, i) in cuts"
        :key="`cut-${i}`"
        class="cut absolute inset-y-0"
        :style="{ left: `${pct(cut.startMs)}%`, width: `${pct(cut.endMs - cut.startMs)}%` }"
      />

      <!-- Kept sections with handles -->
      <div
        v-for="(seg, i) in segments"
        :key="`seg-${i}`"
        class="absolute inset-y-0 rounded-lg border-2 transition-colors"
        :class="i === selected ? 'border-[rgb(var(--accent-tint-rgb))] bg-[rgb(var(--accent-rgb)/0.08)]' : 'border-white/35'"
        :style="{ left: `${pct(seg.startMs)}%`, width: `${pct(seg.endMs - seg.startMs)}%` }"
      >
        <button
          type="button"
          class="handle left-0 -translate-x-1/2"
          :class="{ 'handle--on': i === selected }"
          :aria-label="`Move start of section ${i + 1}`"
          @pointerdown="grab(i, 'start', $event)"
        />
        <button
          type="button"
          class="handle right-0 translate-x-1/2"
          :class="{ 'handle--on': i === selected }"
          :aria-label="`Move end of section ${i + 1}`"
          @pointerdown="grab(i, 'end', $event)"
        />
      </div>

      <!-- Playhead -->
      <div class="pointer-events-none absolute inset-y-0 w-0.5 bg-white shadow-[0_0_8px_rgba(0,0,0,0.8)]" :style="{ left: `${pct(currentMs)}%` }">
        <div class="absolute -top-0.5 left-1/2 size-2.5 -translate-x-1/2 rounded-full bg-white" />
      </div>
    </div>
  </div>
</template>

<style scoped>
.cut {
  background: repeating-linear-gradient(135deg, rgb(0 0 0 / 0.72) 0 6px, rgb(0 0 0 / 0.55) 6px 12px);
}
.handle {
  position: absolute;
  top: 50%;
  width: 14px;
  height: 34px;
  margin-top: -17px;
  border-radius: 6px;
  background: rgb(255 255 255 / 0.55);
  cursor: ew-resize;
  touch-action: none;
}
.handle::after {
  content: '';
  position: absolute;
  inset: 9px 5px;
  border-left: 1px solid rgb(0 0 0 / 0.45);
  border-right: 1px solid rgb(0 0 0 / 0.45);
}
.handle--on {
  background: rgb(var(--accent-tint-rgb));
}
</style>
