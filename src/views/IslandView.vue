<script setup lang="ts">
import { computed, onMounted, onUnmounted, ref, watch } from 'vue'
import { invoke } from '@tauri-apps/api/core'
import { listen, type UnlistenFn } from '@tauri-apps/api/event'
import DynamicIsland from '@/components/DynamicIsland.vue'
import { useRecorder } from '@/composables/useRecorder'

const recorder = useRecorder()
const { status, clock } = recorder

const phase = computed(() => (status.value.phase === 'idle' ? null : status.value.phase))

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
    if (previous && previous !== 'idle' && next !== previous && motion.value !== 'rise') play('bump')
  },
)

let offShown: UnlistenFn | undefined
let offHide: UnlistenFn | undefined
let disposed = false

function open() {
  if (status.value.recordingId) invoke('open_recording', { id: status.value.recordingId })
}

onMounted(async () => {
  recorder.attach()
  const [shown, hide] = await Promise.all([
    listen('island://shown', () => play('drop')),
    listen('island://hide', () => play('rise')),
  ])
  if (disposed) {
    shown()
    hide()
    return
  }
  offShown = shown
  offHide = hide
})

onUnmounted(() => {
  disposed = true
  recorder.detach()
  offShown?.()
  offHide?.()
})
</script>

<template>
  <!-- The window is flush with the top of the screen; this padding is the resting gap. -->
  <div class="grid h-screen place-items-start justify-center pt-3">
    <!-- Finish effects wait for the drop to land; after a bump they can start almost at once. -->
    <div
      v-if="phase"
      :key="run"
      class="island"
      :class="`island--${motion}`"
      :style="{ '--outcome-delay': motion === 'drop' ? '520ms' : '120ms' }"
    >
      <DynamicIsland
        :phase="phase"
        :clock="clock"
        :failed="!!status.error"
        :saved="!!status.recordingId"
        :title="status.error ?? status.source ?? undefined"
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
