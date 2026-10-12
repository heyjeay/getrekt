<script setup lang="ts">
import { computed, nextTick, onMounted, onUnmounted, ref, watch } from 'vue'
import { useRoute } from 'vue-router'
import AppIcon, { type IconName } from './icons/AppIcon.vue'
import { useNotch } from '@/composables/useNotch'

const route = useRoute()
const { alert, dismiss } = useNotch()
const emit = defineEmits<{ expanded: [open: boolean] }>()

const TABS: { name: string; label: string; icon: IconName }[] = [
  { name: 'library', label: 'Media', icon: 'clips' },
  { name: 'feed', label: 'Feed', icon: 'stack' },
  { name: 'settings', label: 'Settings', icon: 'sliders' },
]

// A clip page belongs to the library tab.
const active = computed(() => (route.name === 'clip' ? 'library' : String(route.name ?? '')))
const expanded = computed(() => !!alert.value)

const root = ref<HTMLElement>()
const inner = ref<HTMLElement>()
const face = ref<HTMLElement>()
const tabsWidth = ref(0)
const openWidth = ref(0)
const popping = ref(false)
const width = computed(() => (expanded.value ? openWidth.value : tabsWidth.value))

// One pill slides between tabs, so the selection reads as an object that moves.
const thumb = ref({ x: 0, y: 0, w: 0, h: 0 })
const thumbReady = ref(false)

function placeThumb() {
  const el = inner.value?.querySelector<HTMLElement>(`[data-tab="${active.value}"]`)
  if (!el) {
    thumb.value = { ...thumb.value, w: 0 }
    return
  }
  thumb.value = { x: el.offsetLeft, y: el.offsetTop, w: el.offsetWidth, h: el.offsetHeight }
}

const thumbStyle = computed(() => ({
  transform: `translate3d(${thumb.value.x}px, ${thumb.value.y}px, 0)`,
  width: `${thumb.value.w}px`,
  height: `${thumb.value.h}px`,
  opacity: thumb.value.w ? '1' : '0',
  transition: thumbReady.value
    ? 'transform 420ms cubic-bezier(0.34, 1.35, 0.38, 1), width 420ms cubic-bezier(0.34, 1.35, 0.38, 1), opacity 200ms ease'
    : 'none',
}))

// Width must be a number to animate, so both footprints are measured.
function measure() {
  if (face.value) tabsWidth.value = face.value.offsetWidth
  placeThumb()

  // Wide windows: the announcement morphs in place inside the tabs' footprint.
  if (window.innerWidth >= 1024) {
    openWidth.value = tabsWidth.value
    return
  }
  // Narrow windows: icon-only tabs are too small for a message, so the capsule takes the width
  // the logo and actions give up, minus the caption buttons, which never move.
  const row = root.value?.parentElement
  if (!row) return
  const styles = getComputedStyle(row)
  const gap = parseFloat(styles.columnGap) || 0
  const padding = parseFloat(styles.paddingLeft) + parseFloat(styles.paddingRight)
  const captions = row.querySelector<HTMLElement>('.cap-btn')?.parentElement?.getBoundingClientRect().width ?? 0
  const available = row.getBoundingClientRect().width - padding - gap * 2 - captions - 8
  openWidth.value = Math.max(180, Math.min(available, 420))
}

function onAlertClick() {
  alert.value?.action?.()
  dismiss()
}

watch(active, async () => {
  await nextTick()
  requestAnimationFrame(placeThumb)
})

watch(expanded, async (open) => {
  emit('expanded', open)
  await nextTick()
  measure()
})

watch(
  () => alert.value?.id,
  (id) => {
    if (!id) return
    popping.value = false
    requestAnimationFrame(() => (popping.value = true))
  },
)

let observer: ResizeObserver | undefined

onMounted(async () => {
  await nextTick()
  measure()
  // Two frames at rest first, so the initial placement doesn't slide in from nowhere.
  requestAnimationFrame(() => requestAnimationFrame(() => (thumbReady.value = true)))
  observer = new ResizeObserver(measure)
  if (face.value) observer.observe(face.value)
  window.addEventListener('resize', measure)
})

onUnmounted(() => {
  observer?.disconnect()
  observer = undefined
  window.removeEventListener('resize', measure)
})
</script>

<template>
  <div
    ref="root"
    class="notch gr-surface shrink-0 self-center"
    :class="{ 'notch--pop': popping }"
    :style="{ width: width ? `${width}px` : undefined }"
    @animationend.self="popping = false"
  >
    <div ref="face" class="notch-face notch-tabs" :class="expanded ? 'face-hidden' : 'face-shown'" :aria-hidden="expanded">
      <div ref="inner" class="relative flex p-1">
        <span class="tab-thumb gr-fill-soft" :style="thumbStyle" aria-hidden="true" />
        <RouterLink
          v-for="tab in TABS"
          :key="tab.name"
          :data-tab="tab.name"
          :to="{ name: tab.name }"
          :tabindex="expanded ? -1 : 0"
          :aria-current="active === tab.name ? 'page' : undefined"
          :title="tab.label"
          class="relative z-10 flex h-7 items-center gap-2 rounded-[10px] px-3 text-xs font-bold whitespace-nowrap transition-colors duration-300 sm:h-9 sm:rounded-xl sm:px-4 sm:text-sm"
          :class="active === tab.name ? 'text-white' : 'text-stone-400 hover:text-white'"
        >
          <AppIcon :name="tab.icon" :size="15" :stroke="2.2" />
          <span class="hidden sm:inline">{{ tab.label }}</span>
        </RouterLink>
      </div>
    </div>

    <div class="notch-face notch-alert w-full" :class="expanded ? 'face-shown' : 'face-hidden'" :aria-hidden="!expanded">
      <component
        :is="alert?.action ? 'button' : 'div'"
        class="flex w-full items-center gap-2.5 py-1.5 pr-3.5 pl-1.5 text-left"
        :class="{ 'cursor-pointer': alert?.action }"
        @click="alert?.action && onAlertClick()"
      >
        <span
          class="notch-orb grid size-8 shrink-0 place-items-center rounded-full"
          :class="alert?.tone === 'bad' ? 'bg-rose-500/90 text-white' : 'bg-go text-black'"
        >
          <AppIcon :name="alert?.icon ?? 'check'" :size="15" :stroke="2.5" />
        </span>
        <span class="min-w-0 flex-1">
          <span class="block truncate text-[13px] leading-tight font-black">{{ alert?.title }}</span>
          <span v-if="alert?.detail" class="mt-px block truncate text-[11px] leading-tight text-stone-400">
            {{ alert.detail }}
          </span>
        </span>
        <AppIcon v-if="alert?.action" name="chevron" :size="12" class="-rotate-90 text-stone-500" />
      </component>
    </div>
  </div>
</template>

<style scoped>
.notch {
  position: relative;
  /* Same height as every other control in the header: 36px narrow, 44px from sm. An announcement
     needs a little more for two lines when narrow. */
  height: 36px;
  border-radius: 13px;
  overflow: hidden;
  transition:
    width 420ms cubic-bezier(0.34, 1.3, 0.4, 1),
    height 320ms cubic-bezier(0.34, 1.3, 0.4, 1);
}
.notch:has(.notch-alert.face-shown) {
  height: 48px;
  border-radius: 16px;
}
@media (min-width: 640px) {
  .notch,
  .notch:has(.notch-alert.face-shown) {
    height: 44px;
    border-radius: 15px;
  }
}
.notch--pop {
  animation: notchPop 620ms cubic-bezier(0.34, 1.56, 0.64, 1);
}
@keyframes notchPop {
  22% {
    transform: scale(0.97, 1.1);
  }
  55% {
    transform: scale(1.03, 0.98);
  }
}
.tab-thumb {
  position: absolute;
  top: 0;
  left: 0;
  border-radius: 10px;
  pointer-events: none;
  will-change: transform, width;
}
.notch-face {
  position: absolute;
  top: 0;
  bottom: 0;
  left: 50%;
  display: flex;
  align-items: center;
  justify-content: center;
  transition:
    opacity 220ms ease,
    transform 360ms cubic-bezier(0.34, 1.4, 0.4, 1),
    filter 260ms ease;
}
/* The tab face sizes to its content so it can be measured independently of the capsule. */
.notch-tabs {
  width: max-content;
}
.face-shown {
  opacity: 1;
  transform: translateX(-50%) scale(1);
  filter: blur(0);
  pointer-events: auto;
  transition-delay: 190ms;
}
.face-hidden {
  opacity: 0;
  transform: translateX(-50%) scale(0.9);
  filter: blur(7px);
  pointer-events: none;
  transition-delay: 0ms;
}
.face-shown .notch-orb {
  animation: orbIn 520ms cubic-bezier(0.34, 1.7, 0.5, 1) 100ms backwards;
}
@keyframes orbIn {
  0% {
    transform: scale(0.2);
    opacity: 0;
  }
  60% {
    transform: scale(1.14);
    opacity: 1;
  }
}
@media (prefers-reduced-motion: reduce) {
  .tab-thumb,
  .notch,
  .notch-face {
    transition-duration: 0.01ms !important;
  }
  .notch--pop,
  .face-shown .notch-orb {
    animation: none;
  }
}
</style>
