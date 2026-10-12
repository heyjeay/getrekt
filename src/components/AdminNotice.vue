<script setup lang="ts">
import { onMounted, onUnmounted, ref } from 'vue'
import { invoke } from '@tauri-apps/api/core'
import AppIcon from './icons/AppIcon.vue'
import { log } from '@/config'

/**
 * Games that run as administrator — most of the ones with anticheat — swallow GetRekt's keys
 * whole: Windows won't pass input to a program with fewer privileges than the one in front, by any
 * route. This says so when it's happening, instead of leaving a dead key looking like a bug.
 */
interface State {
  elevated: boolean
  blockedBy: string | null
  startupTask: boolean
}

const state = ref<State>({ elevated: true, blockedBy: null, startupTask: false })
const busy = ref(false)
const error = ref('')

async function look() {
  state.value = await invoke<State>('elevation_state').catch((e) => {
    log('elevation check failed', e)
    return { elevated: true, blockedBy: null, startupTask: false }
  })
}

async function restart() {
  busy.value = true
  error.value = ''
  try {
    await invoke('restart_as_admin')
  } catch (e) {
    error.value = String(e)
  } finally {
    busy.value = false
  }
}

// Games come and go while Settings is open, so this looks again on the way back to the window.
onMounted(() => {
  look()
  window.addEventListener('focus', look)
})
onUnmounted(() => window.removeEventListener('focus', look))
</script>

<template>
  <div v-if="!state.elevated && state.blockedBy" class="mb-3 flex flex-wrap items-center gap-3 rounded-2xl bg-paused/10 p-3">
    <AppIcon name="keyboard" :size="16" class="shrink-0 text-paused" />
    <p class="min-w-0 flex-1 text-xs leading-5 text-stone-300">
      <strong class="font-bold text-white">{{ state.blockedBy }}</strong> is running as administrator. Windows won't let GetRekt see
      your keys while you're in it, so Print Screen and the hotkeys do nothing there until GetRekt runs as administrator too.
    </p>
    <button type="button" class="gr-fill-soft gr-shine h-9 shrink-0 rounded-xl px-4 text-xs font-bold" :disabled="busy" @click="restart">
      Restart as administrator
    </button>
    <p v-if="error" role="alert" class="w-full text-xs text-rose-300">{{ error }}</p>
  </div>

  <p v-else-if="state.elevated" class="mb-3 flex items-center gap-2 text-[11px] text-stone-500">
    <AppIcon name="check" :size="12" class="shrink-0 text-go" />
    Running as administrator, so your keys work in games that do too.
    <template v-if="state.startupTask">Windows starts it this way at sign-in.</template>
  </p>
</template>
