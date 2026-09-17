<script setup lang="ts">
import { computed } from 'vue'
import { getCurrentWindow } from '@tauri-apps/api/window'
import AppIcon from './icons/AppIcon.vue'
import { useRecorder } from '@/composables/useRecorder'
import { keycaps, useSettings } from '@/composables/useSettings'

const { status, clock, isActive, busy, start, stop } = useRecorder()
const { settings } = useSettings()

const dot = computed(() => (status.value.phase === 'paused' ? 'bg-paused' : 'bg-rec'))
const hotkey = computed(() => keycaps(settings.value.hotkeys.record).join('+'))

async function onClick() {
  if (isActive.value) return stop()
  // Get out of the way so the recording shows what you're actually doing.
  if ((await start()) && settings.value.minimizeOnRecord) await getCurrentWindow().minimize()
}
</script>

<template>
  <button
    type="button"
    :disabled="busy"
    :title="isActive ? `Stop recording ${status.source ?? ''} (${hotkey})` : `Start recording (${hotkey})`"
    :aria-label="isActive ? 'Stop recording' : 'Start recording'"
    class="gr-fill-soft gr-shine flex h-9 min-w-9 items-center justify-center gap-2.5 rounded-xl px-3 text-[11px] font-black tracking-widest uppercase transition-all hover:scale-[1.03] active:scale-95 disabled:opacity-60 sm:h-11 sm:min-w-11 sm:rounded-[14px] sm:px-4"
    @click="onClick"
  >
    <span class="size-2.5 rounded-full" :class="[dot, { 'animate-pulse': status.phase === 'recording' }]" />
    <span v-if="isActive" class="hidden text-xs tracking-normal tabular-nums sm:inline">{{ clock }}</span>
    <span v-else class="hidden sm:inline">Record</span>
    <AppIcon v-if="isActive" name="stop" :size="11" filled :stroke="1" />
    <kbd v-else class="hidden rounded-md bg-black/30 px-1.5 py-0.5 text-[10px] font-bold tracking-normal text-white/70 xl:inline">
      {{ hotkey }}
    </kbd>
  </button>
</template>
