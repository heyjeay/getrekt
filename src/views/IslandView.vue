<script setup lang="ts">
import { computed, onMounted, onUnmounted, ref, watch } from 'vue'
import { convertFileSrc, invoke } from '@tauri-apps/api/core'
import { listen, type UnlistenFn } from '@tauri-apps/api/event'
import DynamicIsland from '@/components/DynamicIsland.vue'
import { formatClock, useRecorder } from '@/composables/useRecorder'
import type { ReplaySaved } from '@/composables/useReplay'

const recorder = useRecorder()
const { status, clock } = recorder

/** A saved (or failed) instant replay borrows the island's finished look for one peek. */
const replay = ref<ReplaySaved | null>(null)
let clearReplay: number | undefined

const phase = computed(() => (replay.value ? 'finished' : status.value.phase === 'idle' ? null : status.value.phase))

/** A screenshot that was just taken, shown with the picture itself so you know it landed. */
interface ShotTaken {
  path: string
  app: string
  width: number
  height: number
  copied: boolean
  thumbPath: string
}
const shot = ref<ShotTaken | null>(null)
const shotProblem = ref('')
let clearShot: number | undefined

const shotCopy = computed(() => {
  if (shotProblem.value) return { top: 'Screenshot failed', bottom: shotProblem.value, color: '#f63d34', thumb: '' }
  const taken = shot.value
  if (!taken) return null
  return {
    top: 'Screenshot saved',
    bottom: `${taken.width}×${taken.height}${taken.copied ? ' · Copied' : ''}`,
    color: '#3ddc84',
    thumb: taken.thumbPath ? convertFileSrc(taken.thumbPath) : '',
  }
})

/**
 * The master switch moving. Worth showing here above all: it is pressed mid-game with the window
 * behind something, so the island is the only place anybody would see that it worked.
 */
const switched = ref<boolean | null>(null)
let clearSwitch: number | undefined

const switchCopy = computed(() => {
  if (switched.value === null) return null
  return switched.value
    ? { top: 'Recording back on', bottom: 'Hotkeys and Reclip are working again', color: '#3ddc84' }
    : { top: 'Recording off', bottom: 'Nothing is being captured', color: '#f6a93d' }
})

function flashSwitch(on: boolean) {
  clearTimeout(clearSwitch)
  const first = switched.value === null
  switched.value = on
  play(first && motion.value === 'rise' ? 'drop' : 'bump')
  clearSwitch = window.setTimeout(() => (switched.value = null), 4000)
}

/** Shows one for a moment, then lets the island go back to whatever it was saying. */
function flashShot(taken: ShotTaken | null, problem = '') {
  clearTimeout(clearShot)
  const first = !shot.value && !shotProblem.value
  shot.value = taken
  shotProblem.value = problem
  play(first && motion.value === 'rise' ? 'drop' : 'bump')
  clearShot = window.setTimeout(() => {
    shot.value = null
    shotProblem.value = ''
  }, 4000)
}

/** Clicking it opens the folder it went to. */
function showShot() {
  if (shot.value) invoke('reveal_screenshot', { path: shot.value.path })
}

/** A voice clip being posted: countdown, posting, then the result. Shown instead of the recorder. */
interface PostStatus {
  phase: 'countdown' | 'posting' | 'posted' | 'cancelled' | 'failed'
  secondsLeft: number
  destinations: string[]
  error: string | null
  cancelKey: string
}
const post = ref<PostStatus | null>(null)
let clearPost: number | undefined
const postCopy = computed(() => {
  const p = post.value
  if (!p) return null
  const where = p.destinations.length === 1 ? p.destinations[0] : `${p.destinations.length} channels`
  switch (p.phase) {
    case 'countdown':
      return { top: `Posting to ${where}`, bottom: `${p.cancelKey} to cancel`, color: '#ffb347' }
    case 'posting':
      return { top: 'Posting…', bottom: where, color: '#ffb347' }
    case 'posted':
      return { top: 'Posted', bottom: where, color: '#3ddc84' }
    case 'cancelled':
      return { top: 'Not posted', bottom: 'Cancelled', color: '#a8a29e' }
    default:
      return { top: 'Couldn’t post', bottom: p.error ?? where, color: '#f63d34' }
  }
})
const view = computed(() =>
  replay.value
    ? {
        clock: formatClock(replay.value.durationMs),
        failed: !!replay.value.error,
        saved: !!replay.value.recordingId,
        title: replay.value.error ?? replay.value.source ?? undefined,
        // An instant replay save is a "Reclip".
        label: { saved: 'Recliped', failed: 'Reclip Failed' },
        id: replay.value.recordingId,
      }
    : {
        clock: clock.value,
        failed: !!status.value.error,
        saved: !!status.value.recordingId,
        title: status.value.error ?? status.value.source ?? undefined,
        label: undefined,
        id: status.value.recordingId,
      },
)

/** Which rubber-band animation is playing. The window is hidden between peeks, not unmounted,
 *  so each peek restarts the keyframes by bumping `run`. */
const motion = ref<'drop' | 'rise' | 'bump'>('drop')
const run = ref(0)

function play(next: 'drop' | 'rise' | 'bump') {
  motion.value = next
  run.value++
}

// Recording ⇄ paused ⇄ finished while on screen: a small squash so the change registers.
watch(
  () => status.value.phase,
  (next, previous) => {
    // Any recorder change takes the island back from a replay flash.
    replay.value = null
    if (previous && previous !== 'idle' && next !== previous && motion.value !== 'rise') play('bump')
  },
)

let offShot: UnlistenFn[] = []
let offShown: UnlistenFn | undefined
let offHide: UnlistenFn | undefined
let offReplay: UnlistenFn | undefined
let offPostEvents: UnlistenFn | undefined
let disposed = false

function open() {
  if (view.value.id) invoke('open_recording', { id: view.value.id })
}

onMounted(async () => {
  recorder.attach()
  const offPost = await listen<PostStatus>('autopost://status', (event) => {
    clearTimeout(clearPost)
    const first = !post.value
    post.value = event.payload
    if (first) play(motion.value === 'rise' ? 'drop' : 'bump')
    if (['posted', 'cancelled', 'failed'].includes(event.payload.phase)) {
      clearPost = window.setTimeout(() => (post.value = null), 5000)
    }
  })
  offShot = await Promise.all([
    listen<boolean>('recording://switch', (event) => flashSwitch(event.payload)),
    listen<ShotTaken>('shot://saved', (event) => flashShot(event.payload)),
    listen<string>('shot://failed', (event) => flashShot(null, event.payload || 'Something went wrong')),
  ])
  const [shown, hide, saved] = await Promise.all([
    listen('island://shown', () => play('drop')),
    listen('island://hide', () => {
      play('rise')
      // Once it has risen out of view, the next peek is about the recorder again.
      clearTimeout(clearReplay)
      clearReplay = window.setTimeout(() => (replay.value = null), 600)
    }),
    listen<ReplaySaved>('replay://saved', (event) => {
      clearTimeout(clearReplay)
      replay.value = event.payload
      play(motion.value === 'rise' ? 'drop' : 'bump')
    }),
  ])
  if (disposed) {
    offShot.forEach((off) => off())
    offPost()
    shown()
    hide()
    saved()
    return
  }
  offPostEvents = offPost
  offShown = shown
  offHide = hide
  offReplay = saved
})

onUnmounted(() => {
  disposed = true
  recorder.detach()
  offShot.forEach((off) => off())
  offShown?.()
  offHide?.()
  offReplay?.()
  offPostEvents?.()
  clearTimeout(clearReplay)
  clearTimeout(clearPost)
  clearTimeout(clearShot)
})
</script>

<template>
  <!-- The window is flush with the top of the screen; this padding is the resting gap. -->
  <div class="grid h-screen place-items-start justify-center pt-3">
    <!-- Finish effects wait for the drop to land; after a bump they can start almost at once. -->
    <div
      v-if="phase || postCopy || shotCopy || switchCopy"
      :key="run"
      class="island"
      :class="`island--${motion}`"
      :style="{ '--outcome-delay': motion === 'drop' ? '520ms' : '120ms' }"
    >
      <!-- A voice clip on its way to social: same pill, its own content. -->
      <div
        v-if="postCopy && post"
        class="flex h-[58px] w-[262px] items-center rounded-full bg-black pr-[10px] pl-[22px] shadow-[0_8px_20px_rgba(0,0,0,0.38)]"
      >
        <div class="min-w-0 flex-1">
          <div class="flex items-center gap-1.5 truncate text-[13px] leading-[18px] font-medium" :style="{ color: postCopy.color }">
            <span class="size-2 shrink-0 rounded-full" :style="{ background: postCopy.color }" />
            {{ postCopy.top }}
          </div>
          <div class="truncate text-[13px] leading-[18px] text-white">{{ postCopy.bottom }}</div>
        </div>
        <div class="relative grid size-[38px] shrink-0 place-items-center">
          <svg v-if="post.phase === 'countdown'" class="absolute inset-0 -rotate-90" viewBox="0 0 38 38" aria-hidden="true">
            <circle cx="19" cy="19" r="16" fill="none" stroke="rgba(255,255,255,0.15)" stroke-width="3" />
            <circle
              cx="19"
              cy="19"
              r="16"
              fill="none"
              :stroke="postCopy.color"
              stroke-width="3"
              stroke-linecap="round"
              :stroke-dasharray="100.5"
              :stroke-dashoffset="100.5 * (1 - post.secondsLeft / 5)"
              style="transition: stroke-dashoffset 900ms linear"
            />
          </svg>
          <span v-if="post.phase === 'countdown'" class="text-[15px] font-bold text-white tabular-nums">{{ post.secondsLeft }}</span>
          <span v-else-if="post.phase === 'posting'" class="size-5 animate-spin rounded-full border-2 border-white/20 border-t-white" />
          <span v-else class="grid size-[34px] place-items-center rounded-full" :style="{ background: postCopy.color }">
            <svg viewBox="0 0 24 24" class="size-4" fill="none" stroke="#000" stroke-width="3" stroke-linecap="round" stroke-linejoin="round">
              <path v-if="post.phase === 'posted'" d="M5 12.5l4.5 4.5L19 7.5" />
              <path v-else d="M7 7l10 10M17 7L7 17" />
            </svg>
          </span>
        </div>
      </div>
      <!-- The master switch moving, said plainly because it changes what everything else does. -->
      <div
        v-else-if="switchCopy"
        class="flex h-[58px] w-[262px] items-center gap-3 rounded-full bg-black pr-[18px] pl-[10px] text-left shadow-[0_8px_20px_rgba(0,0,0,0.38)]"
      >
        <span class="grid size-[38px] shrink-0 place-items-center rounded-xl bg-white/10">
          <svg viewBox="0 0 24 24" class="size-4" fill="none" :stroke="switchCopy.color" stroke-width="2.4" stroke-linecap="round">
            <circle v-if="switched" cx="12" cy="12" r="8" />
            <rect v-else x="6" y="6" width="12" height="12" rx="1.5" />
          </svg>
        </span>
        <span class="min-w-0 flex-1">
          <span class="flex items-center gap-1.5 truncate text-[13px] leading-[18px] font-medium" :style="{ color: switchCopy.color }">
            <span class="size-2 shrink-0 rounded-full" :style="{ background: switchCopy.color }" />
            {{ switchCopy.top }}
          </span>
          <span class="block truncate text-[13px] leading-[18px] text-white">{{ switchCopy.bottom }}</span>
        </span>
      </div>

      <!-- A screenshot: the picture it took, what size, and whether it's on the clipboard. -->
      <component
        :is="shot ? 'button' : 'div'"
        v-else-if="shotCopy"
        :type="shot ? 'button' : undefined"
        :title="shot ? 'Show in folder' : undefined"
        class="flex h-[58px] w-[262px] items-center gap-3 rounded-full bg-black pr-[18px] pl-[10px] text-left shadow-[0_8px_20px_rgba(0,0,0,0.38)]"
        :class="shot ? 'cursor-pointer' : ''"
        @click="showShot"
      >
        <span class="grid size-[38px] shrink-0 place-items-center overflow-hidden rounded-xl bg-white/10">
          <img v-if="shotCopy.thumb" :src="shotCopy.thumb" alt="" class="size-full object-cover" />
          <svg v-else viewBox="0 0 24 24" class="size-4" fill="none" stroke="#f63d34" stroke-width="3" stroke-linecap="round">
            <path d="M7 7l10 10M17 7L7 17" />
          </svg>
        </span>
        <span class="min-w-0 flex-1">
          <span class="flex items-center gap-1.5 truncate text-[13px] leading-[18px] font-medium" :style="{ color: shotCopy.color }">
            <span class="size-2 shrink-0 rounded-full" :style="{ background: shotCopy.color }" />
            {{ shotCopy.top }}
          </span>
          <span class="block truncate text-[13px] leading-[18px] text-white">{{ shotCopy.bottom }}</span>
        </span>
      </component>

      <DynamicIsland
        v-else-if="phase"
        :phase="phase"
        :clock="view.clock"
        :failed="view.failed"
        :saved="view.saved"
        :finished-label="view.label"
        :title="view.title"
        @toggle="recorder.togglePause"
        @stop="recorder.stop"
        @open="open"
      />
    </div>
  </div>
</template>

<style scoped>
.island {
  /* Stretch and squash around the top edge, as if it hangs from the screen. */
  transform-origin: 50% 0%;
  will-change: transform, opacity;
}

/* Falls from behind the screen edge, overshoots, bounces back up with a squash, settles. */
.island--drop {
  animation: drop 760ms linear both;
}
@keyframes drop {
  0% {
    opacity: 0;
    transform: translateY(-120%) scale(0.9, 1.12);
    animation-timing-function: cubic-bezier(0.5, 0, 0.9, 0.6);
  }
  12% {
    opacity: 1;
  }
  38% {
    transform: translateY(14px) scale(1.06, 0.9);
    animation-timing-function: cubic-bezier(0.2, 0.6, 0.4, 1);
  }
  56% {
    transform: translateY(-6px) scale(0.97, 1.04);
    animation-timing-function: cubic-bezier(0.4, 0, 0.6, 1);
  }
  72% {
    transform: translateY(3px) scale(1.015, 0.985);
  }
  86% {
    transform: translateY(-1px) scale(1);
  }
  100% {
    opacity: 1;
    transform: translateY(0) scale(1);
  }
}

/* A little dip to wind up, then it snaps back up out of view, stretching as it goes. */
.island--rise {
  animation: rise 500ms linear both;
}
@keyframes rise {
  0% {
    transform: translateY(0) scale(1);
    animation-timing-function: cubic-bezier(0.3, 0, 0.5, 1);
  }
  30% {
    transform: translateY(9px) scale(1.05, 0.92);
    animation-timing-function: cubic-bezier(0.6, 0, 0.9, 0.4);
  }
  80% {
    opacity: 1;
  }
  100% {
    opacity: 0;
    transform: translateY(-125%) scale(0.9, 1.14);
  }
}

/* State change while visible. */
.island--bump {
  animation: bump 440ms linear both;
}
@keyframes bump {
  0% {
    transform: scale(1);
    animation-timing-function: cubic-bezier(0.3, 0, 0.5, 1);
  }
  30% {
    transform: translateY(4px) scale(1.05, 0.92);
    animation-timing-function: cubic-bezier(0.3, 0.6, 0.5, 1);
  }
  60% {
    transform: translateY(-2px) scale(0.98, 1.03);
  }
  100% {
    transform: none;
  }
}

@media (prefers-reduced-motion: reduce) {
  .island--drop,
  .island--bump {
    animation: fade-in 160ms ease both;
  }
  .island--rise {
    animation: fade-out 160ms ease both;
  }
  @keyframes fade-in {
    from {
      opacity: 0;
    }
  }
  @keyframes fade-out {
    to {
      opacity: 0;
    }
  }
}
</style>
