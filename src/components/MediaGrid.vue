<script setup lang="ts" generic="T">
import { computed, nextTick, onBeforeUnmount, onMounted, ref, watch } from 'vue'
import { debug } from '@/config'

/**
 * The media grid, drawing only the rows you can actually see.
 *
 * A card is not free: a component instance, a few dozen nodes and four inline SVGs each. A library
 * of a few thousand screenshots is hundreds of thousands of nodes, which is hundreds of megabytes
 * of webview sitting there whether or not you scroll to it — `loading="lazy"` defers the picture
 * but builds the card regardless. So past `windowFrom` items this renders the rows around the
 * viewport and holds the rest open with a spacer at each end, and the page costs about the same
 * whether the library is forty clips or forty thousand.
 *
 * Under that threshold the whole grid is cheap, so it stays a TransitionGroup and keeps its
 * animation; windowed, cards cross the viewport constantly as you scroll and animating them would
 * be both wrong and expensive.
 */
const props = withDefaults(
  defineProps<{
    items: readonly T[]
    keyOf: (item: T) => string | number
    /** The scrolling ancestor. Windowing waits for it. */
    scroller?: HTMLElement | null
    /** Below this many items, draw the lot and animate. */
    windowFrom?: number
  }>(),
  { scroller: null, windowFrom: 80 },
)

defineSlots<{ default(props: { item: T }): unknown }>()

/** Rows kept beyond the viewport at each end, so a flick doesn't show a gap. */
const OVERSCAN = 3
/** Drawn before anything has been measured, purely to have a card to measure. */
const PROBE = 24

/** Set by both branches below; TransitionGroup hands back a component, so unwrap to the element. */
const grid = ref<HTMLElement | null>(null)
const holdGrid = (el: unknown) => {
  grid.value = (el as { $el?: HTMLElement } | null)?.$el ?? (el as HTMLElement | null) ?? null
}

const columns = ref(1)
/** One row's pitch: the card plus the gap under it. */
const pitch = ref(0)
const gap = ref(0)
const measured = ref(false)
/** The window, in rows. */
const firstRow = ref(0)
const rowCount = ref(PROBE)

/** Whether this list is big enough to be worth windowing. Length alone decides it. */
const big = computed(() => props.items.length >= props.windowFrom)
const rows = computed(() => (columns.value ? Math.ceil(props.items.length / columns.value) : 0))
/**
 * Windowing needs all three: enough items to be worth it, a measured row, and the scroller whose
 * position decides which rows those are. Without the scroller it stands down and draws the lot —
 * slow, but a slow page beats one stuck on the first two rows with no way to reach the rest.
 */
const live = computed(() => big.value && measured.value && !!props.scroller)

const from = computed(() => (live.value ? firstRow.value * columns.value : 0))
const to = computed(() => {
  if (!big.value || (measured.value && !props.scroller)) return props.items.length
  if (!measured.value) return Math.min(props.items.length, PROBE)
  return Math.min(props.items.length, (firstRow.value + rowCount.value) * columns.value)
})
const shown = computed(() => props.items.slice(from.value, to.value))

/**
 * A spacer stands in for `count` rows. It takes a row of its own, which brings its own gap with
 * it, so it is that much shorter than the rows it replaces.
 */
const spacer = (count: number) => Math.max(0, count * pitch.value - gap.value)
const padTop = computed(() => (live.value ? spacer(firstRow.value) : 0))
const padBottom = computed(() => (live.value ? spacer(Math.max(0, rows.value - firstRow.value - rowCount.value)) : 0))

/**
 * Reads the column count and row pitch back off the laid-out grid rather than working out what
 * `auto-fill` would have done, so the two can't drift apart.
 */
function measure() {
  const el = grid.value
  const scroller = props.scroller
  if (!el) return
  const style = getComputedStyle(el)
  const tracks = style.gridTemplateColumns.split(' ').filter(Boolean).length
  const card = el.querySelector<HTMLElement>(':scope > :not([data-spacer])')
  if (!card || !tracks) return
  gap.value = parseFloat(style.rowGap) || 0
  columns.value = tracks
  pitch.value = card.offsetHeight + gap.value
  // Where the grid starts in the scroller's content, below the heading and the filter pills.
  // Cached here rather than read on every scroll, which would measure the page mid-flick.
  if (scroller) gridTop = el.getBoundingClientRect().top - scroller.getBoundingClientRect().top + scroller.scrollTop
  measured.value = true
  if (debug) console.log('[getrekt] grid measured', { columns: tracks, pitch: pitch.value, top: gridTop, items: props.items.length })
}

/** How far down the scroller the grid begins. Only `measure` moves it. */
let gridTop = 0

/**
 * Which rows the viewport is over, plus the overscan at each end.
 *
 * Deliberately synchronous: batching this behind requestAnimationFrame means a frame that never
 * comes — a hidden window, a minimised one — leaves the guard set and every later scroll ignored,
 * which strands the grid on rows that have long since scrolled away. It reads two cached numbers
 * and does arithmetic, so there is nothing to save by deferring it.
 */
function reframe() {
  const scroller = props.scroller
  if (!scroller || !pitch.value) return
  const past = Math.max(0, scroller.scrollTop - gridTop)
  firstRow.value = Math.max(0, Math.min(Math.floor(past / pitch.value) - OVERSCAN, Math.max(0, rows.value - 1)))
  rowCount.value = Math.ceil(scroller.clientHeight / pitch.value) + OVERSCAN * 2 + 1
}

/** Re-measure, then re-frame with the new numbers. For whenever the layout could have moved. */
async function resettle() {
  await nextTick()
  measure()
  reframe()
}

/**
 * Watches the scroller, not the grid: the grid's own height is what the spacers change, so
 * observing it would start a loop of measure, resize, measure.
 */
let watcher: ResizeObserver | undefined

onMounted(() => {
  resettle()
  watcher = new ResizeObserver(() => resettle())
  if (props.scroller) watcher.observe(props.scroller)
})

onBeforeUnmount(() => {
  watcher?.disconnect()
  props.scroller?.removeEventListener('scroll', reframe)
})

// The scroller is a parent's template ref, so it arrives after our own mount, not before it.
watch(
  () => props.scroller,
  (now, before) => {
    before?.removeEventListener('scroll', reframe)
    if (before) watcher?.unobserve(before)
    now?.addEventListener('scroll', reframe, { passive: true })
    if (now) watcher?.observe(now)
    resettle()
  },
  { immediate: true },
)

// Switching tab or filter changes how many rows there are, and can leave the window off the end.
watch(() => props.items.length, resettle)
</script>

<template>
  <TransitionGroup
    v-if="!big"
    :ref="holdGrid"
    tag="div"
    name="grid"
    class="relative grid grid-cols-[repeat(auto-fill,minmax(min(100%,270px),1fr))] gap-3 sm:gap-5 lg:gap-6"
  >
    <template v-for="item in shown" :key="props.keyOf(item)">
      <slot :item="item" />
    </template>
  </TransitionGroup>

  <div
    v-else
    :ref="holdGrid"
    class="relative grid grid-cols-[repeat(auto-fill,minmax(min(100%,270px),1fr))] gap-3 sm:gap-5 lg:gap-6"
  >
    <div v-if="padTop" data-spacer aria-hidden="true" class="col-[1/-1]" :style="{ height: `${padTop}px` }" />
    <template v-for="item in shown" :key="props.keyOf(item)">
      <slot :item="item" />
    </template>
    <div v-if="padBottom" data-spacer aria-hidden="true" class="col-[1/-1]" :style="{ height: `${padBottom}px` }" />
  </div>
</template>

<style scoped>
.grid-enter-active,
.grid-leave-active {
  transition:
    opacity 220ms ease,
    transform 260ms cubic-bezier(0.22, 1, 0.36, 1);
}
.grid-enter-from,
.grid-leave-to {
  opacity: 0;
  transform: scale(0.96);
}
.grid-move {
  transition: transform 300ms cubic-bezier(0.22, 1, 0.36, 1);
}
</style>
