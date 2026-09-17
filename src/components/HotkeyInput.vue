<script setup lang="ts">
import { onUnmounted, ref } from 'vue'
import { invoke } from '@tauri-apps/api/core'
import { keycaps } from '@/composables/useSettings'

const props = defineProps<{ modelValue: string; label: string }>()
const emit = defineEmits<{ 'update:modelValue': [value: string] }>()

const listening = ref(false)
const MODIFIER_CODES = new Set(['ControlLeft', 'ControlRight', 'ShiftLeft', 'ShiftRight', 'AltLeft', 'AltRight', 'MetaLeft', 'MetaRight'])

function onKeydown(event: KeyboardEvent) {
  event.preventDefault()
  event.stopPropagation()
  if (event.code === 'Escape') return stop()
  // Wait for the actual key; a lone modifier isn't a hotkey.
  if (MODIFIER_CODES.has(event.code)) return

  const parts = [event.ctrlKey && 'Ctrl', event.altKey && 'Alt', event.shiftKey && 'Shift', event.metaKey && 'Super']
  const combo = [...parts.filter(Boolean), event.code].join('+')
  stop()
  if (combo !== props.modelValue) emit('update:modelValue', combo)
}

async function start() {
  if (listening.value) return
  listening.value = true
  // Registered hotkeys are swallowed by Windows before the webview sees them.
  await invoke('set_hotkeys_suspended', { suspended: true }).catch(() => {})
  window.addEventListener('keydown', onKeydown, true)
}

function stop() {
  if (!listening.value) return
  listening.value = false
  window.removeEventListener('keydown', onKeydown, true)
  invoke('set_hotkeys_suspended', { suspended: false }).catch(() => {})
}

onUnmounted(stop)
</script>

<template>
  <button
    type="button"
    :aria-label="`${label}: ${modelValue}. Click to change`"
    class="flex h-10 min-w-[150px] shrink-0 items-center justify-center gap-1.5 rounded-xl border px-3 transition-all"
    :class="
      listening
        ? 'animate-pulse border-[rgb(var(--accent-rgb)/0.6)] bg-[rgb(var(--accent-rgb)/0.12)]'
        : 'gr-fill-muted'
    "
    @click="start"
    @blur="stop"
  >
    <span v-if="listening" class="text-xs font-bold text-[rgb(var(--accent-tint-rgb))]">Press a key… (Esc to cancel)</span>
    <template v-else>
      <template v-for="(cap, i) in keycaps(modelValue)" :key="i">
        <span v-if="i" class="text-xs text-stone-500">+</span>
        <kbd class="min-w-7 rounded-md border border-white/10 border-b-white/20 bg-black/40 px-2 py-1 text-xs font-bold">{{ cap }}</kbd>
      </template>
    </template>
  </button>
</template>
