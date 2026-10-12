<script setup lang="ts">
import { computed, onMounted, onUnmounted, ref } from 'vue'
import { invoke, convertFileSrc } from '@tauri-apps/api/core'
import { listen, type UnlistenFn } from '@tauri-apps/api/event'
import { appLocalDataDir, join } from '@tauri-apps/api/path'
import { getCurrentWindow } from '@tauri-apps/api/window'
import { log } from '@/config'

/**
 * Dragging out a screenshot. The window covers one screen and shows the frame as it was the moment
 * the key was pressed, so the game can carry on underneath without changing what gets captured.
 */
const frozen = ref('')
/** Changes every time, so the window doesn't show the frame from the shot before. */
const stamp = ref(0)
const failed = ref('')
const start = ref<{ x: number; y: number } | null>(null)
const now = ref({ x: 0, y: 0 })
const dragging = ref(false)
const saving = ref(false)

/**
 * The frame is the screens' own pixels; the window is drawn in whatever Windows' scaling says, so
 * a 125% screen means every CSS pixel here is 1.25 real ones. Asked for rather than read off the
 * window, which Windows may still be sizing when the drag starts.
 */
const frame = ref({ width: 0, height: 0 })

const box = computed(() => {
  if (!start.value) return null
  const left = Math.min(start.value.x, now.value.x)
  const top = Math.min(start.value.y, now.value.y)
  return { left, top, width: Math.abs(now.value.x - start.value.x), height: Math.abs(now.value.y - start.value.y) }
})

/** CSS pixels to the pixels of the captured frame. */
function toFrame(value: number, axis: 'x' | 'y') {
  const across = axis === 'x'
  const theirs = across ? frame.value.width : frame.value.height
  const ours = across ? window.innerWidth : window.innerHeight
  // Windows' own scaling is the fallback, so a selection is never saved at the wrong size.
  return Math.round(value * (theirs && ours ? theirs / ours : window.devicePixelRatio || 1))
}

const sizeLabel = computed(() => (box.value ? `${toFrame(box.value.width, 'x')} × ${toFrame(box.value.height, 'y')}` : ''))

function down(event: PointerEvent) {
  if (event.button !== 0) return cancel()
  start.value = { x: event.clientX, y: event.clientY }
  now.value = { x: event.clientX, y: event.clientY }
  dragging.value = true
}

function move(event: PointerEvent) {
  now.value = { x: event.clientX, y: event.clientY }
}

async function up() {
  if (!dragging.value || !box.value || saving.value) return
  dragging.value = false
  const { left, top, width, height } = box.value
  // A click rather than a drag: nothing was chosen.
  if (width < 4 || height < 4) return cancel()
  saving.value = true
  try {
    await invoke('finish_region_screenshot', {
      x: toFrame(left, 'x'),
      y: toFrame(top, 'y'),
      width: toFrame(width, 'x'),
      height: toFrame(height, 'y'),
    })
  } catch (e) {
    log('region screenshot failed', e)
    cancel()
  }
}

function cancel() {
  invoke('cancel_region_screenshot').catch(() => getCurrentWindow().close())
}

function onKey(event: KeyboardEvent) {
  if (event.key === 'Escape') cancel()
}

/** The window stays hidden until the frame is up, so the screen never goes black underneath. */
async function ready() {
  await getCurrentWindow().show()
  await getCurrentWindow().setFocus()
}

/**
 * A frame is waiting. The window is kept for the whole session rather than built each time, since
 * building a webview is most of the wait, so this runs again for every area screenshot.
 */
async function present() {
  const size = await invoke<[number, number] | null>('region_frame').catch(() => null)
  if (!size) return
  frame.value = { width: size[0], height: size[1] }
  start.value = null
  dragging.value = false
  saving.value = false
  failed.value = ''
  stamp.value = Date.now()
  try {
    frozen.value = `${convertFileSrc(await join(await appLocalDataDir(), 'shots', 'frozen.jpg'))}?t=${stamp.value}`
  } catch (e) {
    log('frozen frame missing', e)
    failed.value = "Couldn't find the frozen screen"
    ready()
  }
}

function unreadable(event: Event) {
  failed.value = "Couldn't show the frozen screen"
  log('frozen frame failed to load', (event.target as HTMLImageElement)?.src)
  ready()
}

let stopListening: UnlistenFn | undefined
onMounted(async () => {
  window.addEventListener('keydown', onKey)
  stopListening = await listen('shot://region', present).catch((e) => {
    log('region listener failed', e)
    return undefined
  })
  await present()
})
onUnmounted(() => {
  window.removeEventListener('keydown', onKey)
  stopListening?.()
})
</script>

<template>
  <div
    class="fixed inset-0 cursor-crosshair overflow-hidden bg-black select-none"
    @pointerdown="down"
    @pointermove="move"
    @pointerup="up"
    @contextmenu.prevent="cancel"
  >
    <!-- The moment the key was pressed, held still while the area is chosen. -->
    <img v-if="frozen" :key="stamp" :src="frozen" alt="" draggable="false" class="h-full w-full object-fill" @load="ready" @error="unreadable" />

    <p v-if="failed" class="pointer-events-none absolute inset-x-0 top-20 text-center text-xs font-bold text-rose-300">
      {{ failed }} · drag anyway, or press Esc
    </p>

    <!-- Everything outside the selection is dimmed, so what's kept is obvious. -->
    <div class="pointer-events-none absolute inset-0 bg-black/45" :style="box ? { clipPath: `polygon(0 0, 100% 0, 100% 100%, 0 100%, 0 ${box.top}px, ${box.left}px ${box.top}px, ${box.left}px ${box.top + box.height}px, ${box.left + box.width}px ${box.top + box.height}px, ${box.left + box.width}px ${box.top}px, 0 ${box.top}px)` } : {}" />

    <div
      v-if="box"
      class="pointer-events-none absolute border-2 border-[rgb(var(--accent-rgb))]"
      :style="{ left: `${box.left}px`, top: `${box.top}px`, width: `${box.width}px`, height: `${box.height}px` }"
    >
      <span
        v-if="box.width > 70 && box.height > 28"
        class="absolute -top-7 left-0 rounded-md bg-black/80 px-2 py-0.5 font-mono text-[11px] font-bold text-white"
      >
        {{ sizeLabel }}
      </span>
    </div>

    <p v-if="!start" class="pointer-events-none absolute inset-x-0 top-10 text-center text-sm font-bold text-white drop-shadow-lg">
      Drag to choose an area · Esc to cancel
    </p>
  </div>
</template>
