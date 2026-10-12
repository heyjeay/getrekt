<script setup lang="ts">
import { computed, nextTick, onMounted, onUnmounted, ref, watch } from 'vue'
import { getCurrentWindow } from '@tauri-apps/api/window'
import AppIcon from './icons/AppIcon.vue'
import { formatClock } from '@/composables/useRecorder'
import { log } from '@/config'

/** One thing to look at: a screenshot or a clip. */
export interface ViewerItem {
  key: string
  kind: 'shot' | 'video'
  /** Full-size picture, or the video itself. */
  src: string
  thumb: string
  title: string
  detail: string
  /** Clips only, for the badge on the filmstrip. */
  durationMs?: number
  starred?: boolean
  /** Screenshots only: in your feed, where friends can see it. */
  posted?: boolean
}

/**
 * Full-size viewer with a filmstrip: arrow keys or a click on the strip moves along, pictures slide
 * in from the side they came from, and a clip plays where the picture would be.
 */
const props = defineProps<{ items: ViewerItem[]; index: number; invertScroll?: boolean }>()
const emit = defineEmits<{
  close: []
  'update:index': [index: number]
  copy: [item: ViewerItem]
  reveal: [item: ViewerItem]
  open: [item: ViewerItem]
  delete: [item: ViewerItem]
  star: [item: ViewerItem, on: boolean]
  /** Opens the box for the title and caption; posting itself happens once that's filled in. */
  post: [item: ViewerItem]
  /** Copies a link anyone can watch this on, streamed from this PC. */
  share: [item: ViewerItem]
}>()

/**
 * Filling the screen: the window goes fullscreen and the viewer covers the app's own header, which
 * it otherwise leaves alone so the tabs and the record button stay reachable.
 */
const full = ref(false)

async function fill(on = !full.value) {
  try {
    await getCurrentWindow().setFullscreen(on)
    full.value = on
  } catch (e) {
    log('fullscreen failed', e)
  }
  wake()
}

/** Which way the last move went, so the picture slides in from the right side. */
const back = ref(false)
const strip = ref<HTMLElement>()
const stage = ref<HTMLElement>()
const picture = ref<HTMLImageElement>()

/**
 * Pictures are shown shrunk to fit, which for a 5120-wide screenshot hides most of the detail.
 * Zooming scales the picture where it stands rather than swapping it for a bigger one, so it can
 * grow out of the point you clicked and settle, and be dragged around once it's bigger than the gap.
 */
const scale = ref(1)
const offset = ref({ x: 0, y: 0 })
/** Where the growing happens, as a percentage across the picture: whatever was clicked. */
const origin = ref({ x: 50, y: 50 })
/** Off while dragging or wheeling, so those follow the hand instead of trailing behind it. */
const smooth = ref(true)
/** How much bigger than shown the picture really is, measured once it has loaded. */
const trueSize = ref(1)

const zoomed = computed(() => scale.value > 1.001)

/** The rungs the plus and minus buttons climb, as a percentage of the picture's own pixels. */
const STEPS = [100, 125, 150, 200, 250, 300, 400, 600, 800, 1200, 1600]
/** How big the picture is on screen against its own pixels: 100% is one pixel to one pixel. */
const percent = computed(() => (scale.value / trueSize.value) * 100)
const zoomLabel = computed(() => `${Math.round(percent.value)}%`)

/** Up or down a rung. Below the bottom rung it goes back to fitting the window. */
function step(way: 1 | -1) {
  const now = percent.value
  if (way > 0) {
    const up = STEPS.find((rung) => rung > now + 0.5) ?? STEPS[STEPS.length - 1]
    return zoomTo((trueSize.value * up) / 100)
  }
  const down = [...STEPS].reverse().find((rung) => rung < now - 0.5)
  zoomTo(down ? (trueSize.value * down) / 100 : 1)
}

/** Measured at rest, so the maths below is against the shrunk-to-fit size. */
function measure() {
  const img = picture.value
  if (!img?.naturalWidth) return
  const shown = img.getBoundingClientRect().width / (scale.value || 1)
  trueSize.value = shown ? Math.max(1, img.naturalWidth / shown) : 1
}

/** Keeps the picture over the gap it was shown in rather than letting it be flung off the side. */
function rein() {
  const img = picture.value
  if (!img) return
  const box = img.getBoundingClientRect()
  const limitX = Math.max(0, (box.width - box.width / scale.value) / 2)
  const limitY = Math.max(0, (box.height - box.height / scale.value) / 2)
  offset.value = {
    x: Math.min(limitX, Math.max(-limitX, offset.value.x)),
    y: Math.min(limitY, Math.max(-limitY, offset.value.y)),
  }
}

function zoomTo(next: number, at?: { x: number; y: number }, animate = true) {
  if (current.value?.kind !== 'shot') return
  const img = picture.value
  // Growing out of the point under the mouse, but only when starting from rest: moving the origin
  // while it's already big would make the picture jump.
  if (img && at && !zoomed.value) {
    const box = img.getBoundingClientRect()
    origin.value = { x: ((at.x - box.left) / box.width) * 100, y: ((at.y - box.top) / box.height) * 100 }
  }
  smooth.value = animate
  scale.value = Math.min(trueSize.value * 16, Math.max(1, next))
  if (!zoomed.value) {
    scale.value = 1
    offset.value = { x: 0, y: 0 }
    origin.value = { x: 50, y: 50 }
  } else {
    rein()
  }
  wake()
}

/** The button, Z, and a click on the picture: actual pixels, or back to fitting the window. A
 *  picture small enough to fit whole is already at its own size, so that one just gets bigger. */
function zoom(at?: { x: number; y: number }) {
  zoomTo(zoomed.value ? 1 : trueSize.value > 1.02 ? trueSize.value : 2, at)
}

const current = computed(() => props.items[props.index])

/** The bar and the arrows sit over the picture, so they're out of the way until the mouse moves. */
const chrome = ref(true)
/** While the pointer is on the bar itself it stays put, however long it's held still. */
const onBar = ref(false)
const IDLE_MS = 2200
let idle: number | undefined

function wake() {
  chrome.value = true
  clearTimeout(idle)
  if (!onBar.value) idle = window.setTimeout(() => (chrome.value = false), IDLE_MS)
}

function go(to: number) {
  if (to < 0 || to >= props.items.length || to === props.index) return
  back.value = to < props.index
  armed.value = false
  // The next one is its own picture, shown whole to begin with.
  scale.value = 1
  offset.value = { x: 0, y: 0 }
  origin.value = { x: 50, y: 50 }
  smooth.value = true
  emit('update:index', to)
}

/** Dragging a zoomed picture around, the way every other viewer does it. */
const dragging = ref(false)
let from = { x: 0, y: 0, left: 0, top: 0 }
/** Set once the hand has moved, so letting go after a drag doesn't also count as a click. */
let shifted = false

function grab(event: PointerEvent) {
  if (!zoomed.value) return
  dragging.value = true
  shifted = false
  smooth.value = false
  from = { x: event.clientX, y: event.clientY, left: offset.value.x, top: offset.value.y }
  ;(event.target as HTMLElement).setPointerCapture?.(event.pointerId)
}

function drag(event: PointerEvent) {
  wake()
  if (!dragging.value) return
  const moved = { x: event.clientX - from.x, y: event.clientY - from.y }
  if (Math.abs(moved.x) > 3 || Math.abs(moved.y) > 3) shifted = true
  offset.value = { x: from.left + moved.x, y: from.top + moved.y }
  rein()
}

function drop() {
  dragging.value = false
}

/** A click zooms; a click that was really the end of a drag doesn't. */
function tap(event: MouseEvent) {
  if (shifted) {
    shifted = false
    return
  }
  zoom({ x: event.clientX, y: event.clientY })
}

/**
 * The wheel walks along the list. The deltas are added up and only counted once they amount to a
 * proper turn, so a trackpad's handful of tiny ones doesn't fly past ten pictures at once.
 */
const WHEEL_STEP = 60
const WHEEL_GAP_MS = 220
let rolled = 0
let rolledAt = 0

function onWheel(event: WheelEvent) {
  // Zoomed in, the wheel belongs to the picture: it zooms further in or back out to fit.
  if (zoomed.value) {
    event.preventDefault()
    return zoomTo(scale.value * Math.exp(-event.deltaY * 0.0016), { x: event.clientX, y: event.clientY }, false)
  }
  event.preventDefault()
  const now = performance.now()
  // A pause means a new flick rather than more of the last one.
  if (now - rolledAt > WHEEL_GAP_MS) rolled = 0
  rolledAt = now
  // Reversed for anyone whose mouse feels backwards here; it's a setting.
  rolled += (event.deltaY || event.deltaX) * (props.invertScroll ? -1 : 1)
  wake()
  if (rolled <= -WHEEL_STEP) {
    rolled = 0
    go(props.index - 1)
  } else if (rolled >= WHEEL_STEP) {
    rolled = 0
    go(props.index + 1)
  }
}

/** Two goes to delete, the same as the cards in the grid. */
const armed = ref(false)
let disarm: number | undefined

function remove() {
  if (!current.value) return
  if (!armed.value) {
    armed.value = true
    clearTimeout(disarm)
    disarm = window.setTimeout(() => (armed.value = false), 3000)
    return
  }
  clearTimeout(disarm)
  armed.value = false
  emit('delete', current.value)
}

function onKey(event: KeyboardEvent) {
  wake()
  if (event.key === 'Escape') {
    if (armed.value) armed.value = false
    else if (full.value) fill(false)
    else emit('close')
    return
  }
  if (event.key === 'f' || event.key === 'F') return fill()
  if (event.key === 'ArrowLeft') return go(props.index - 1)
  if (event.key === 'ArrowRight') return go(props.index + 1)
  if (event.key === 'Home') return go(0)
  if (event.key === 'End') return go(props.items.length - 1)
  if (event.key === 'Delete') return remove()
  if (event.key === 'z' || event.key === 'Z') return zoom()
  if (event.key === '+' || event.key === '=') return step(1)
  if (event.key === '-' || event.key === '_') return step(-1)
  if (event.key === 's' || event.key === 'S') return star()
}

/** Stars this one, or takes the star off. */
function star() {
  if (current.value) emit('star', current.value, !current.value.starred)
}

/** Keeps the one being looked at in view as the arrows walk along the strip. */
async function followAlong() {
  await nextTick()
  strip.value?.querySelector('[data-current="true"]')?.scrollIntoView({ behavior: 'smooth', block: 'nearest', inline: 'center' })
}

watch(
  () => props.index,
  () => {
    followAlong()
    // Moving along says what you've landed on, then gets out of the way again.
    wake()
  },
)
watch(onBar, (over) => (over ? clearTimeout(idle) : wake()))

onMounted(() => {
  window.addEventListener('keydown', onKey)
  followAlong()
  wake()
})
onUnmounted(() => {
  // Never leave the app stuck fullscreen because the viewer closed while it was.
  if (full.value) fill(false)
  window.removeEventListener('keydown', onKey)
  clearTimeout(idle)
  clearTimeout(disarm)
})
</script>

<template>
  <div
    class="viewer fixed inset-x-0 bottom-0 z-50 flex flex-col bg-black/85 backdrop-blur-sm"
    :class="full ? 'top-0' : 'top-16 lg:top-[72px]'"
    @click.self="emit('close')"
    @pointermove="wake"
    @wheel="onWheel"
  >
    <!-- Over the picture, so it's only there when the mouse is. -->
    <Transition name="chrome">
      <div v-if="current && chrome" class="pointer-events-none absolute inset-x-0 top-0 z-10 flex items-start gap-4 px-5 pt-4 pb-12">
        <div class="min-w-0 flex-1 drop-shadow-[0_2px_8px_rgba(0,0,0,0.9)]">
          <p class="truncate text-sm font-bold">{{ current.title }}</p>
          <p class="truncate text-[11px] text-stone-400">{{ current.detail }} &middot; {{ index + 1 }} of {{ items.length }}</p>
        </div>
        <div
          class="pointer-events-auto flex shrink-0 items-center gap-2 rounded-2xl bg-black/55 p-1.5 backdrop-blur-md"
          @pointerenter="onBar = true"
          @pointerleave="onBar = false"
        >
          <button
            type="button"
            :title="current.kind === 'shot' ? 'Copy the picture' : 'Copy the file, to paste into Discord'"
            class="gr-fill-soft gr-shine h-9 rounded-xl px-4 text-xs font-bold"
            @click="emit('copy', current)"
          >
            <AppIcon name="stack" :size="13" class="mr-1 inline" />
            Copy
          </button>
          <button
            v-if="current.kind === 'video'"
            type="button"
            title="Copy a link anyone can watch it on, straight from this PC"
            class="gr-fill-muted h-9 rounded-xl px-4 text-xs font-bold"
            @click="emit('share', current)"
          >
            <AppIcon name="send" :size="13" class="mr-1 inline" />
            Share
          </button>
          <button v-if="current.kind === 'video'" type="button" class="gr-fill-muted h-9 rounded-xl px-4 text-xs font-bold" @click="emit('open', current)">
            Open clip
          </button>
          <!-- Out, how big it is now, in. The middle one swaps between fitting and actual pixels. -->
          <div v-else class="flex items-center gap-0.5 rounded-xl bg-white/[0.06] p-0.5">
            <button
              type="button"
              aria-label="Zoom out"
              title="Zoom out (-)"
              class="grid size-8 place-items-center rounded-lg text-base leading-none font-bold text-stone-300 transition hover:bg-white/10 hover:text-white"
              @click="step(-1)"
            >
              &minus;
            </button>
            <button
              type="button"
              :title="zoomed ? 'Fit to the window (Z)' : 'Actual size (Z)'"
              class="h-8 w-14 rounded-lg text-xs font-bold tabular-nums transition hover:bg-white/10"
              @click="zoom()"
            >
              {{ zoomLabel }}
            </button>
            <button
              type="button"
              aria-label="Zoom in"
              title="Zoom in (+)"
              class="grid size-8 place-items-center rounded-lg text-base leading-none font-bold text-stone-300 transition hover:bg-white/10 hover:text-white"
              @click="step(1)"
            >
              +
            </button>
          </div>
          <!-- Screenshots go in the feed from here, the same as a clip does from its own page. -->
          <button
            v-if="current.kind === 'shot'"
            type="button"
            :title="current.posted ? 'Edit the title and caption, or take it out' : 'Put it in your feed, for friends'"
            class="h-9 rounded-xl px-4 text-xs font-bold transition"
            :class="current.posted ? 'bg-[rgb(var(--accent-rgb)/0.22)] text-white hover:bg-[rgb(var(--accent-rgb)/0.32)]' : 'gr-fill-muted'"
            @click="emit('post', current)"
          >
            <AppIcon :name="current.posted ? 'check' : 'upload'" :size="13" class="mr-1 inline" />
            {{ current.posted ? 'Posted' : 'Post' }}
          </button>
          <button
            type="button"
            :title="current.starred ? 'Starred (S)' : 'Star it (S)'"
            :aria-label="current.starred ? 'Remove star' : 'Star'"
            :aria-pressed="!!current.starred"
            class="grid size-9 place-items-center rounded-xl transition"
            :class="current.starred ? 'text-amber-300 hover:bg-white/10' : 'text-stone-400 hover:bg-white/10 hover:text-white'"
            @click="star"
          >
            <AppIcon name="star" :size="16" :filled="current.starred" :stroke="current.starred ? 0 : 2" />
          </button>
          <button type="button" class="gr-fill-muted h-9 rounded-xl px-4 text-xs font-bold" @click="emit('reveal', current)">
            Show in folder
          </button>
          <button
            type="button"
            :title="armed ? 'Click again to delete' : 'Delete (Del)'"
            :aria-label="armed ? 'Click again to delete' : 'Delete'"
            class="grid size-9 place-items-center rounded-xl transition"
            :class="armed ? 'bg-rose-500/25 text-rose-300' : 'text-stone-400 hover:bg-white/10 hover:text-white'"
            @click="remove"
          >
            <AppIcon name="trash" :size="15" />
          </button>
          <button
            type="button"
            :aria-label="full ? 'Leave fullscreen' : 'Fullscreen'"
            :title="full ? 'Leave fullscreen (F)' : 'Fullscreen (F)'"
            class="grid size-9 place-items-center rounded-xl text-stone-400 transition hover:bg-white/10 hover:text-white"
            @click="fill()"
          >
            <AppIcon :name="full ? 'minimize' : 'maximize'" :size="15" />
          </button>
          <button
            type="button"
            aria-label="Close"
            title="Close (Esc)"
            class="grid size-9 place-items-center rounded-xl text-stone-400 transition hover:bg-white/10 hover:text-white"
            @click="emit('close')"
          >
            <AppIcon name="close" :size="15" />
          </button>
        </div>
      </div>
    </Transition>

    <!-- The picture, or the clip, with whatever room is left over. -->
    <div
      ref="stage"
      class="relative flex min-h-0 flex-1 items-center justify-center overflow-hidden p-4"
      @click.self="emit('close')"
      @pointermove="drag"
      @pointerup="drop"
      @pointercancel="drop"
    >
      <Transition :name="back ? 'swap-back' : 'swap'" mode="out-in">
        <video
          v-if="current?.kind === 'video'"
          :key="current.key"
          :src="current.src"
          controls
          autoplay
          class="max-h-full max-w-full rounded-2xl bg-black"
        />
        <img
          v-else-if="current"
          :key="current.key"
          ref="picture"
          :src="current.src"
          :alt="current.title"
          draggable="false"
          class="max-h-full max-w-full rounded-2xl object-contain"
          :class="[zoomed ? (dragging ? 'cursor-grabbing' : 'cursor-grab') : 'look', percent > 105 ? 'pixels' : '']"
          :style="{
            transform: `translate(${offset.x}px, ${offset.y}px) scale(${scale})`,
            transformOrigin: `${origin.x}% ${origin.y}%`,
            transition: smooth && !dragging ? 'transform 320ms cubic-bezier(0.22, 1, 0.36, 1)' : 'none',
          }"
          @load="measure"
          @click="tap"
          @pointerdown="grab"
        />
      </Transition>

      <button
        v-if="index > 0"
        type="button"
        aria-label="Previous"
        title="Previous (left arrow, or scroll up)"
        class="arrow left-3"
        :class="chrome ? '' : 'pointer-events-none opacity-0'"
        @click="go(index - 1)"
      >
        <AppIcon name="back" :size="18" />
      </button>
      <button
        v-if="index < items.length - 1"
        type="button"
        aria-label="Next"
        title="Next (right arrow, or scroll down)"
        class="arrow right-3 rotate-180"
        :class="chrome ? '' : 'pointer-events-none opacity-0'"
        @click="go(index + 1)"
      >
        <AppIcon name="back" :size="18" />
      </button>
    </div>

    <!-- The filmstrip. -->
    <div ref="strip" class="strip flex shrink-0 gap-2 overflow-x-auto px-4 pt-1 pb-4">
      <button
        v-for="(item, i) in items"
        :key="item.key"
        type="button"
        :data-current="i === index"
        :aria-label="item.title"
        :aria-current="i === index"
        class="relative h-16 w-28 shrink-0 overflow-hidden rounded-lg border-2 transition-all duration-200"
        :class="i === index ? 'border-[rgb(var(--accent-rgb))] opacity-100' : 'border-transparent opacity-50 hover:opacity-90'"
        @click="go(i)"
      >
        <img :src="item.thumb" alt="" loading="lazy" class="h-full w-full object-cover" />
        <span v-if="item.kind === 'video'" class="absolute right-1 bottom-1 rounded bg-black/80 px-1 text-[9px] font-bold text-white">
          {{ formatClock(item.durationMs ?? 0) }}
        </span>
        <AppIcon v-if="item.starred" name="star" :size="11" filled :stroke="0" class="absolute top-1 left-1 text-amber-300 drop-shadow" />
      </button>
    </div>
  </div>
</template>

<style scoped>
@reference '../style.css';

/* The bar fades out of the way rather than vanishing. */
.chrome-enter-active,
.chrome-leave-active {
  transition:
    opacity 200ms ease,
    transform 240ms cubic-bezier(0.22, 1, 0.36, 1);
}
.chrome-enter-from,
.chrome-leave-to {
  opacity: 0;
  transform: translateY(-8px);
}

/* Past its own size, a picture is shown as the pixels it's made of rather than smoothed into mush,
   which is the point of zooming that far in. */
.pixels {
  image-rendering: pixelated;
}

/* A magnifier of our own: Windows' zoom-in pointer is a blunt little thing, and this one is
   readable on a bright screenshot as well as a dark one. */
.look {
  cursor:
    url('data:image/svg+xml;base64,PHN2ZyB4bWxucz0iaHR0cDovL3d3dy53My5vcmcvMjAwMC9zdmciIHdpZHRoPSIzMiIgaGVpZ2h0PSIzMiIgdmlld0JveD0iMCAwIDMyIDMyIj48ZyBmaWxsPSJub25lIiBzdHJva2U9IiMwMDAiIHN0cm9rZS1vcGFjaXR5PSIuNCIgc3Ryb2tlLXdpZHRoPSI0LjUiIHN0cm9rZS1saW5lY2FwPSJyb3VuZCI+PGNpcmNsZSBjeD0iMTMiIGN5PSIxMyIgcj0iOC40Ii8+PHBhdGggZD0iTTE5LjMgMTkuM0wyNyAyNyIvPjxwYXRoIGQ9Ik0xMyA5LjZ2Ni44TTkuNiAxM2g2LjgiLz48L2c+PGcgZmlsbD0ibm9uZSIgc3Ryb2tlPSIjZmZmIiBzdHJva2Utd2lkdGg9IjIiIHN0cm9rZS1saW5lY2FwPSJyb3VuZCI+PGNpcmNsZSBjeD0iMTMiIGN5PSIxMyIgcj0iOC40Ii8+PHBhdGggZD0iTTE5LjMgMTkuM0wyNyAyNyIvPjxwYXRoIGQ9Ik0xMyA5LjZ2Ni44TTkuNiAxM2g2LjgiLz48L2c+PC9zdmc+') 13 13,
    zoom-in;
}

.arrow {
  @apply absolute top-1/2 grid size-11 -translate-y-1/2 place-items-center rounded-full bg-black/60 text-white/80 transition-all hover:bg-black/80 hover:text-white active:scale-95;
}

/* The picture slides in from the side it came from and the old one leaves the other way. */
.swap-enter-active,
.swap-leave-active,
.swap-back-enter-active,
.swap-back-leave-active {
  transition:
    opacity 160ms ease,
    transform 220ms cubic-bezier(0.22, 1, 0.36, 1);
}
.swap-enter-from {
  opacity: 0;
  transform: translateX(3%) scale(0.985);
}
.swap-leave-to {
  opacity: 0;
  transform: translateX(-3%) scale(0.985);
}
.swap-back-enter-from {
  opacity: 0;
  transform: translateX(-3%) scale(0.985);
}
.swap-back-leave-to {
  opacity: 0;
  transform: translateX(3%) scale(0.985);
}

.strip {
  scrollbar-width: none;
}
.strip::-webkit-scrollbar {
  height: 0;
}

/* Someone who asked Windows for less movement gets none of it. */
@media (prefers-reduced-motion: reduce) {
  .swap-enter-active,
  .swap-leave-active,
  .swap-back-enter-active,
  .swap-back-leave-active {
    transition: opacity 120ms ease;
  }
  .swap-enter-from,
  .swap-leave-to,
  .swap-back-enter-from,
  .swap-back-leave-to {
    transform: none;
  }
}
</style>
