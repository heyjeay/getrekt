<script setup lang="ts">
import { computed, onUnmounted, ref, watchPostEffect } from 'vue'
import { getCurrentWindow } from '@tauri-apps/api/window'
import AppIcon from './icons/AppIcon.vue'
import { useRecorder } from '@/composables/useRecorder'
import { keycaps, useSettings } from '@/composables/useSettings'
import { useSlowPulse } from '@/composables/useSlowPulse'
import { useRecordingSwitch } from '@/composables/useRecordingSwitch'
import { keepRippling } from '@/ripple'

const { status, clock, isActive, busy, start, stop } = useRecorder()
const { settings } = useSettings()

const { allowed, keyLabel } = useRecordingSwitch()
/** Nothing to stop and nothing it could start, so the button says so rather than failing on click. */
const off = computed(() => !allowed.value && !isActive.value)

const dot = computed(() => (status.value.phase === 'paused' ? 'bg-paused' : 'bg-rec'))
const hotkey = computed(() => keycaps(settings.value.hotkeys.record).join('+'))
/** Recordings run for minutes; a timer-driven pulse keeps the header from repainting every refresh. */
const dotOpacity = useSlowPulse(computed(() => status.value.phase === 'recording'), { periodMs: 2000, min: 0.35 })

/**
 * The one button whose water runs on its own, so the thing you reach for first is never quite
 * still. It stops while a recording is live: that is the moment every frame belongs to the
 * capture, and the button has a running clock on it to watch instead.
 */
const el = ref<HTMLButtonElement | null>(null)
watchPostEffect(() => keepRippling(el.value, !off.value && !isActive.value))
onUnmounted(() => keepRippling(el.value, false))

async function onClick() {
  if (isActive.value) return stop()
  // Get out of the way so the recording shows what you're actually doing.
  if ((await start()) && settings.value.minimizeOnRecord) await getCurrentWindow().minimize()
}
</script>

<template>
  <button
    ref="el"
    type="button"
    :disabled="busy || off"
    :title="
      off
        ? `Recording is switched off — turn it back on with ${keyLabel} or in the Record menu`
        : isActive
          ? `Stop recording ${status.source ?? ''} (${hotkey})`
          : `Start recording (${hotkey})`
    "
    :aria-label="isActive ? 'Stop recording' : 'Start recording'"
    class="gr-fill-soft gr-shine flex h-9 min-w-9 items-center justify-center gap-2.5 rounded-xl px-3 text-[11px] font-black tracking-widest uppercase shadow-[inset_0_1px_0_0_rgba(255,255,255,0.1)]! transition-all active:scale-95 disabled:opacity-60 sm:h-11 sm:min-w-11 sm:rounded-[14px] sm:px-4"
    @click="onClick"
  >
    <!-- Dot and clock change constantly while recording: own layers, so the blurred header isn't redrawn. -->
    <span class="size-2.5 rounded-full will-change-transform" :class="off ? 'bg-stone-600' : dot" :style="{ opacity: dotOpacity }" />
    <span v-if="isActive" class="hidden text-xs tracking-normal tabular-nums will-change-transform sm:inline">{{ clock }}</span>
    <span v-else class="hidden sm:inline">{{ off ? 'Off' : 'Record' }}</span>
    <AppIcon v-if="isActive" name="stop" :size="11" filled :stroke="1" />
    <kbd v-else class="hidden rounded-md bg-black/30 px-1.5 py-0.5 text-[10px] font-bold tracking-normal text-white/70 xl:inline">
      {{ hotkey }}
    </kbd>
  </button>
</template>
