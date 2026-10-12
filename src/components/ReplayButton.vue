<script setup lang="ts">
import { computed, onMounted } from 'vue'
import ReclipIcon from './icons/ReclipIcon.vue'
import { formatSeconds, useReplay } from '@/composables/useReplay'
import { keycaps, useSettings } from '@/composables/useSettings'

const { status, ready, load, save } = useReplay()
const { settings } = useSettings()

const hotkey = computed(() => keycaps(settings.value.hotkeys.replay).join('+'))
const state = computed(() => {
  const s = status.value
  if (!s?.enabled) return 'off'
  if (s.saving) return 'saving'
  if (s.error && !s.running) return 'error'
  return s.running ? 'on' : 'starting'
})
const title = computed(() => {
  switch (state.value) {
    case 'off':
      return 'Reclip is off. Turn it on in Settings.'
    case 'saving':
      return 'Saving reclip…'
    case 'error':
      return `Reclip stopped: ${status.value?.error}`
    case 'starting':
      return 'Reclip is starting'
    default:
      return `Reclip the last ${formatSeconds(settings.value.replaySeconds)} of ${status.value?.source ?? 'gameplay'} (${hotkey.value})`
  }
})

onMounted(load)
</script>

<template>
  <button
    type="button"
    :disabled="!ready"
    :title="title"
    :aria-label="title"
    class="group gr-fill-muted flex h-9 w-9 items-center justify-center gap-2 rounded-xl text-[11px] font-black tracking-wider uppercase transition-all outline-none focus-visible:ring-2 focus-visible:ring-[rgb(var(--accent-tint-rgb)/0.6)] active:scale-95 disabled:cursor-default sm:h-11 sm:w-11 sm:rounded-[14px] lg:w-auto lg:px-3"
    :class="{ 'opacity-60': state === 'off' }"
    @click="save"
  >
    <span class="relative grid size-5 place-items-center text-white/85">
      <!-- While the buffer is running the red button breathes; that is the "recording" cue. -->
      <ReclipIcon :size="20" :spinning="state === 'saving'" :breathing="state === 'on'" />
      <span
        v-if="state === 'starting' || state === 'error'"
        class="absolute -top-0.5 -right-1 size-1.5 rounded-full"
        :class="state === 'error' ? 'bg-stone-500' : 'bg-paused'"
      />
    </span>
    <span v-if="state === 'off'" class="hidden lg:inline">Reclip off</span>
    <!-- The length slides in on hover; the resting button is just "Reclip" and its key. -->
    <span v-else class="hidden lg:inline-flex">Reclip<span class="length">&nbsp;{{ formatSeconds(settings.replaySeconds) }}</span></span>
    <kbd v-if="state === 'on'" class="hidden rounded-md bg-black/30 px-1.5 py-0.5 text-[10px] font-bold tracking-normal text-white/70 xl:inline">
      {{ hotkey }}
    </kbd>
  </button>
</template>

<style scoped>
.length {
  display: inline-block;
  max-width: 0;
  overflow: hidden;
  white-space: nowrap;
  opacity: 0;
  transition:
    max-width 200ms ease-out,
    opacity 200ms ease-out;
}
.group:hover .length,
.group:focus-visible .length {
  max-width: 3.5rem;
  opacity: 1;
}
</style>
