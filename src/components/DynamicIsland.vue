<script setup lang="ts">
import { computed } from 'vue'
import AppIcon from './icons/AppIcon.vue'

const props = defineProps<{
  phase: 'recording' | 'paused' | 'finished'
  clock: string
  failed?: boolean
  /** False when nothing was written, e.g. a hotkey start that couldn't find the game. */
  saved?: boolean
  /** Replaces the finished wording, e.g. "Recliped" after an instant replay save. */
  finishedLabel?: { saved: string; failed: string }
}>()
const emit = defineEmits<{ toggle: []; stop: []; open: [] }>()

const copy = computed(() => {
  if (props.phase === 'recording') return { label: 'Screen Recording', color: 'var(--color-rec)' }
  if (props.phase === 'paused') return { label: 'Recording Paused', color: 'var(--color-paused)' }
  if (props.failed) {
    return { label: props.finishedLabel?.failed ?? (props.saved ? 'Saved With Errors' : 'Recording Failed'), color: 'var(--color-rec)' }
  }
  return { label: props.finishedLabel?.saved ?? 'Recording Finished', color: 'var(--color-done)' }
})

const live = computed(() => props.phase !== 'finished')
/** The finished ring shows a check (click to open the clip) or an alert when something went wrong. */
const outcome = computed(() => (live.value ? null : props.failed ? 'failed' : 'saved'))

function onRing() {
  if (live.value) emit('toggle')
  else emit('open')
}
</script>

<template>
  <div
    class="group relative flex h-[58px] w-[262px] items-center rounded-full bg-black pr-[10px] pl-[22px] shadow-[0_8px_20px_rgba(0,0,0,0.38)]"
    :class="{ 'cursor-pointer': !live }"
    @click="!live && emit('open')"
  >
    <div class="min-w-0 flex-1">
      <div class="flex items-center gap-1.5 text-[13px] leading-[18px] font-medium tabular-nums" :style="{ color: copy.color }">
        <span class="size-2 rounded-full transition-colors duration-300" :style="{ background: copy.color }" />
        {{ clock }}
      </div>
      <Transition name="swap" mode="out-in">
        <div :key="copy.label" class="truncate text-[13px] leading-[18px] text-white">{{ copy.label }}</div>
      </Transition>
    </div>

    <button
      v-if="live"
      type="button"
      title="Stop and save"
      class="mr-2 grid size-7 place-items-center rounded-full bg-white/10 text-white opacity-0 transition hover:bg-white/20 focus-visible:opacity-100 group-hover:opacity-100"
      @click.stop="emit('stop')"
    >
      <AppIcon name="stop" :size="10" filled :stroke="1" />
    </button>

    <button
      type="button"
      :title="phase === 'recording' ? 'Pause' : phase === 'paused' ? 'Resume' : saved ? 'Open clip' : copy.label"
      class="ring-btn relative grid size-[38px] shrink-0 place-items-center rounded-full border-2 border-white active:scale-95"
      :class="{ 'ring-btn--done': outcome }"
      :style="{ '--outcome': copy.color }"
      @click.stop="onRing"
    >
      <span
        class="size-[20px] rounded-full bg-rec transition-transform duration-200 ease-out"
        :class="phase === 'recording' ? 'scale-100' : 'scale-0'"
      />

      <!-- Finished: the ring floods with colour, a ripple rolls out, then the mark draws itself in.
           Timed from --outcome-delay so it plays after the island has landed, not during the drop. -->
      <template v-if="outcome">
        <span class="burst absolute -inset-[2px] rounded-full" aria-hidden="true" />
        <span class="ripple absolute -inset-[2px] rounded-full" aria-hidden="true" />

        <template v-if="outcome === 'saved'">
          <svg class="mark check absolute size-[20px]" viewBox="0 0 24 24" aria-hidden="true">
            <path d="M5.5 12.5l4.2 4.2L18.5 8" pathLength="1" />
          </svg>
          <!-- Hover hint: clicking opens the clip. -->
          <AppIcon name="play" :size="14" filled :stroke="0" class="mark play absolute text-black" />
        </template>

        <svg v-else class="mark alert absolute size-[20px]" viewBox="0 0 24 24" aria-hidden="true">
          <path d="M12 6.5v7" pathLength="1" />
          <path d="M12 17.8h.01" />
        </svg>
      </template>
    </button>
  </div>
</template>

<style scoped>
.ring-btn {
  --d: var(--outcome-delay, 150ms);
  transition: border-color 200ms ease var(--d);
}
.ring-btn--done {
  border-color: var(--outcome);
}

/* Colour floods the ring with a springy overshoot. */
.burst {
  background: var(--outcome);
  transform: scale(0);
  animation: burst 420ms cubic-bezier(0.34, 1.6, 0.5, 1) var(--d) forwards;
}
@keyframes burst {
  to {
    transform: scale(1);
  }
}

/* One ring of light rolling outward as it lands. */
.ripple {
  border: 2px solid var(--outcome);
  opacity: 0;
  animation: ripple 700ms cubic-bezier(0.2, 0.7, 0.3, 1) calc(var(--d) + 140ms) forwards;
}
@keyframes ripple {
  0% {
    opacity: 0.9;
    transform: scale(1);
  }
  100% {
    opacity: 0;
    transform: scale(1.9);
  }
}

.mark {
  fill: none;
  stroke-linecap: round;
  stroke-linejoin: round;
  transition:
    opacity 160ms ease,
    transform 220ms cubic-bezier(0.34, 1.5, 0.5, 1);
}

/* The check draws itself on the colour, then gives a little nod when it's done. */
.check {
  stroke: #0b0b0b;
  stroke-width: 3.2;
  stroke-dasharray: 1;
  stroke-dashoffset: 1;
  animation:
    draw 380ms cubic-bezier(0.65, 0, 0.35, 1) calc(var(--d) + 220ms) forwards,
    nod 360ms cubic-bezier(0.34, 1.8, 0.5, 1) calc(var(--d) + 580ms) backwards;
}
.alert {
  stroke: #fff;
  stroke-width: 3.2;
  animation: nod 360ms cubic-bezier(0.34, 1.8, 0.5, 1) calc(var(--d) + 480ms) backwards;
}
.alert path:first-child {
  stroke-dasharray: 1;
  stroke-dashoffset: 1;
  animation: draw 260ms ease-out calc(var(--d) + 220ms) forwards;
}
.alert path:last-child {
  opacity: 0;
  animation: appear 1ms linear calc(var(--d) + 480ms) forwards;
}

.play {
  opacity: 0;
  transform: scale(0.5);
}
.group:hover .check {
  opacity: 0;
  transform: scale(0.5);
}
.group:hover .play {
  opacity: 1;
  transform: scale(1);
}

@keyframes draw {
  to {
    stroke-dashoffset: 0;
  }
}
@keyframes nod {
  0% {
    transform: scale(1);
  }
  45% {
    transform: scale(1.22);
  }
  100% {
    transform: scale(1);
  }
}
@keyframes appear {
  to {
    opacity: 1;
  }
}

@media (prefers-reduced-motion: reduce) {
  .burst,
  .ripple,
  .check,
  .alert,
  .alert path {
    animation: none;
  }
  .burst {
    transform: none;
  }
  .check,
  .alert path {
    stroke-dashoffset: 0;
    opacity: 1;
  }
}

.swap-enter-active,
.swap-leave-active {
  transition:
    opacity 140ms ease,
    transform 140ms ease;
}
.swap-enter-from {
  opacity: 0;
  transform: translateY(4px);
}
.swap-leave-to {
  opacity: 0;
  transform: translateY(-4px);
}
</style>
