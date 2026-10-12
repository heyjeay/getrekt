<script setup lang="ts">
import { computed, onMounted, onUnmounted, ref } from 'vue'
import AppIcon from './icons/AppIcon.vue'
import { formatClock } from '@/composables/useRecorder'

const props = withDefaults(defineProps<{ src: string; poster?: string; posted?: boolean; canPost?: boolean }>(), {
  poster: undefined,
  canPost: true,
})
const emit = defineEmits<{ share: []; time: [ms: number]; duration: [ms: number] }>()

const video = ref<HTMLVideoElement>()
const playing = ref(false)
const current = ref(0)
const duration = ref(0)
const volume = ref(0.8)
const muted = ref(false)
const rate = ref(1)
const showSpeed = ref(false)
const idle = ref(false)
const scrubbing = ref(false)
const hoverRatio = ref<number | null>(null)

const progress = computed(() => (duration.value ? (current.value / duration.value) * 100 : 0))
const controlsHidden = computed(() => playing.value && idle.value && !showSpeed.value && !scrubbing.value)
const timecode = computed(() => {
  const forceHours = duration.value >= 3600
  return `${formatClock(current.value * 1000, forceHours)} / ${formatClock(duration.value * 1000, forceHours)}`
})

let frame = 0
let idleTimer: number | undefined

// rAF only runs while playing so a paused clip costs nothing.
function tick() {
  if (!video.value) return
  current.value = video.value.currentTime
  emit('time', current.value * 1000)
  if (playing.value) frame = requestAnimationFrame(tick)
}

function onPlay() {
  playing.value = true
  cancelAnimationFrame(frame)
  frame = requestAnimationFrame(tick)
  poke()
}

function onPause() {
  playing.value = false
  cancelAnimationFrame(frame)
  tick()
}

function onMetadata() {
  duration.value = video.value?.duration ?? 0
  emit('duration', duration.value * 1000)
}

function toggle() {
  const v = video.value
  if (!v) return
  if (v.paused || v.ended) v.play()
  else v.pause()
}

function seekBy(seconds: number) {
  const v = video.value
  if (!v) return
  v.currentTime = Math.min(Math.max(v.currentTime + seconds, 0), duration.value)
  tick()
}

function poke() {
  idle.value = false
  clearTimeout(idleTimer)
  idleTimer = window.setTimeout(() => (idle.value = true), 2500)
}

/** Shared pointer-drag helper for the seek bar and volume slider. */
function drag(event: PointerEvent, apply: (ratio: number) => void, onEnd?: () => void) {
  const el = event.currentTarget as HTMLElement
  el.setPointerCapture(event.pointerId)
  const rect = el.getBoundingClientRect()
  const update = (e: PointerEvent) => apply(Math.min(Math.max((e.clientX - rect.left) / rect.width, 0), 1))
  update(event)
  const stop = () => {
    el.removeEventListener('pointermove', update)
    el.removeEventListener('pointerup', stop)
    el.removeEventListener('pointercancel', stop)
    onEnd?.()
  }
  el.addEventListener('pointermove', update)
  el.addEventListener('pointerup', stop)
  el.addEventListener('pointercancel', stop)
}

function seekTo(ratio: number) {
  if (!video.value || !duration.value) return
  video.value.currentTime = ratio * duration.value
  tick()
}

function startScrub(event: PointerEvent) {
  scrubbing.value = true
  drag(event, seekTo, () => (scrubbing.value = false))
}

function onSeekHover(event: PointerEvent) {
  const rect = (event.currentTarget as HTMLElement).getBoundingClientRect()
  hoverRatio.value = Math.min(Math.max((event.clientX - rect.left) / rect.width, 0), 1)
}

function setVolume(ratio: number) {
  if (!video.value) return
  volume.value = ratio
  video.value.volume = ratio
  muted.value = ratio === 0
  video.value.muted = muted.value
}

function toggleMute() {
  if (!video.value) return
  muted.value = !muted.value
  video.value.muted = muted.value
}

function setRate(value: number) {
  rate.value = value
  if (video.value) video.value.playbackRate = value
  showSpeed.value = false
}

function onKey(event: KeyboardEvent) {
  const target = event.target as HTMLElement
  if (target.closest('input, textarea, select, [contenteditable]')) return
  if (event.code === 'Space' || event.key === 'k') toggle()
  else if (event.key === 'ArrowLeft' || event.key === 'j') seekBy(-5)
  else if (event.key === 'ArrowRight' || event.key === 'l') seekBy(5)
  else if (event.key === 'm') toggleMute()
  else return
  event.preventDefault()
  poke()
}

onMounted(() => {
  window.addEventListener('keydown', onKey)
  if (video.value) video.value.volume = volume.value
})

onUnmounted(() => {
  window.removeEventListener('keydown', onKey)
  cancelAnimationFrame(frame)
  clearTimeout(idleTimer)
  // Release the decoder and file handle immediately rather than waiting for GC.
  if (video.value) {
    video.value.pause()
    video.value.removeAttribute('src')
    video.value.load()
  }
})

defineExpose({ toggle })
</script>

<template>
  <!-- Glass frame around a black stage, like every other panel in the app. -->
  <div class="gr-surface rounded-3xl p-1.5" :class="{ 'cursor-none': controlsHidden }" @pointermove="poke">
    <div class="relative size-full overflow-hidden rounded-[20px] bg-black">
      <video
        ref="video"
        :src="props.src"
        :poster="props.poster"
        preload="metadata"
        class="size-full object-contain"
        @click="toggle"
        @dblclick.prevent
        @play="onPlay"
        @pause="onPause"
        @ended="onPause"
        @loadedmetadata="onMetadata"
      />

      <!-- Big play orb while paused -->
      <Transition name="orb">
        <button
          v-if="!playing"
          type="button"
          aria-label="Play"
          class="gr-fill-soft gr-shine absolute top-1/2 left-1/2 grid size-16 -translate-x-1/2 -translate-y-1/2 place-items-center rounded-full shadow-[0_12px_40px_rgba(0,0,0,0.55)] transition-transform hover:scale-105 active:scale-95 sm:size-20"
          @click="toggle"
        >
          <AppIcon name="play" :size="30" filled :stroke="0" />
        </button>
      </Transition>

      <!-- Control bar -->
      <div
        class="absolute inset-x-2 bottom-2 transition-all duration-300 sm:inset-x-3 sm:bottom-3"
        :class="controlsHidden ? 'pointer-events-none translate-y-2 opacity-0' : 'opacity-100'"
      >
        <div class="gr-surface rounded-2xl !bg-[rgb(var(--surface-1-rgb)/0.72)] px-2 pt-1 pb-1.5 sm:px-3">
          <!-- Seek -->
          <div
            class="group/seek relative flex h-5 cursor-pointer items-center"
            role="slider"
            aria-label="Seek"
            :aria-valuenow="Math.round(current)"
            :aria-valuemax="Math.round(duration)"
            @pointerdown="startScrub"
            @pointermove="onSeekHover"
            @pointerleave="hoverRatio = null"
          >
            <div class="relative h-1 w-full rounded-full bg-white/15 transition-[height] group-hover/seek:h-1.5">
              <div
                v-if="hoverRatio !== null"
                class="absolute inset-y-0 left-0 rounded-full bg-white/15"
                :style="{ width: `${hoverRatio * 100}%` }"
              />
              <div
                class="absolute inset-y-0 left-0 rounded-full bg-gradient-to-r from-[rgb(var(--accent-deep-rgb))] to-[rgb(var(--accent-tint-rgb))]"
                :style="{ width: `${progress}%` }"
              />
              <span
                class="absolute top-1/2 size-3 -translate-x-1/2 -translate-y-1/2 rounded-full bg-white shadow transition-transform"
                :class="scrubbing ? 'scale-110' : 'scale-0 group-hover/seek:scale-100'"
                :style="{ left: `${progress}%` }"
              />
            </div>
            <span
              v-if="hoverRatio !== null && duration"
              class="pointer-events-none absolute -top-7 -translate-x-1/2 rounded-md bg-black/85 px-1.5 py-0.5 text-[10px] font-bold tabular-nums"
              :style="{ left: `${hoverRatio * 100}%` }"
            >
              {{ formatClock(hoverRatio * duration * 1000) }}
            </span>
          </div>

          <div class="flex items-center gap-1 sm:gap-2">
            <button type="button" class="ctl" :aria-label="playing ? 'Pause (Space)' : 'Play (Space)'" @click="toggle">
              <AppIcon v-if="playing" name="pause" :size="16" :stroke="3" />
              <AppIcon v-else name="play" :size="16" filled :stroke="0" />
            </button>
            <button type="button" class="ctl hidden sm:grid" aria-label="Back 5 seconds (←)" @click="seekBy(-5)">
              <AppIcon name="rewind" :size="17" />
            </button>
            <button type="button" class="ctl hidden sm:grid" aria-label="Forward 5 seconds (→)" @click="seekBy(5)">
              <AppIcon name="forward" :size="17" />
            </button>

            <span class="ml-1 text-[11px] font-bold whitespace-nowrap text-stone-300 tabular-nums sm:text-xs">{{ timecode }}</span>

            <div class="flex-1" />

            <div class="group/vol flex items-center">
              <button type="button" class="ctl" :aria-label="muted ? 'Unmute (M)' : 'Mute (M)'" @click="toggleMute">
                <AppIcon :name="muted || volume === 0 ? 'mute' : 'volume'" :size="17" />
              </button>
              <div
                class="relative hidden h-5 w-0 cursor-pointer items-center overflow-hidden transition-all duration-200 group-hover/vol:w-20 group-focus-within/vol:w-20 md:flex"
                role="slider"
                aria-label="Volume"
                :aria-valuenow="Math.round((muted ? 0 : volume) * 100)"
                @pointerdown="drag($event, setVolume)"
              >
                <div class="relative mx-1 h-1 w-full rounded-full bg-white/15">
                  <div class="absolute inset-y-0 left-0 rounded-full bg-white" :style="{ width: `${(muted ? 0 : volume) * 100}%` }" />
                </div>
              </div>
            </div>

            <div class="relative">
              <button
                type="button"
                class="ctl !w-auto px-2 text-[11px] font-black tabular-nums"
                aria-label="Playback speed"
                :aria-expanded="showSpeed"
                @click="showSpeed = !showSpeed"
              >
                {{ rate }}x
              </button>
              <Transition name="pop">
                <div
                  v-if="showSpeed"
                  class="gr-surface absolute right-0 bottom-11 w-24 rounded-2xl !bg-[rgb(var(--surface-2-rgb))] p-1 text-xs"
                >
                  <button
                    v-for="r in [0.5, 1, 1.5, 2]"
                    :key="r"
                    type="button"
                    class="flex w-full items-center justify-between rounded-xl px-2.5 py-1.5 font-bold hover:bg-white/10"
                    :class="{ 'text-[rgb(var(--accent-tint-rgb))]': rate === r }"
                    @click="setRate(r)"
                  >
                    {{ r }}x
                    <AppIcon v-if="rate === r" name="check" :size="13" />
                  </button>
                </div>
              </Transition>
            </div>

            <button
              v-if="props.canPost"
              type="button"
              class="flex h-8 items-center gap-1.5 rounded-xl px-2.5 text-[11px] font-black tracking-wider uppercase transition-all active:scale-95"
              :class="props.posted ? 'bg-go/15 text-go' : 'gr-fill-soft gr-shine'"
              :aria-label="props.posted ? 'Remove from feed' : 'Post to feed'"
              @click="emit('share')"
            >
              <AppIcon :name="props.posted ? 'check' : 'upload'" :size="14" :stroke="2.4" />
              <span class="hidden sm:inline">{{ props.posted ? 'Posted' : 'Post' }}</span>
            </button>
          </div>
        </div>
      </div>
    </div>
  </div>
</template>

<style scoped>
@reference '../style.css';

.ctl {
  @apply grid h-8 w-8 place-items-center rounded-xl text-stone-200 transition-all hover:bg-white/10 hover:text-white active:scale-90;
}

.orb-enter-active,
.orb-leave-active {
  transition:
    opacity 180ms ease,
    transform 220ms cubic-bezier(0.34, 1.4, 0.4, 1);
}
.orb-enter-from,
.orb-leave-to {
  opacity: 0;
  transform: translate(-50%, -50%) scale(0.8);
}

.pop-enter-active,
.pop-leave-active {
  transition:
    opacity 140ms ease,
    transform 160ms ease;
}
.pop-enter-from,
.pop-leave-to {
  opacity: 0;
  transform: translateY(6px);
}
</style>
