<script setup lang="ts">
import { onMounted, onUnmounted, watch } from 'vue'
import { useRouter } from 'vue-router'
import { invoke } from '@tauri-apps/api/core'
import { listen, type UnlistenFn } from '@tauri-apps/api/event'
import AppHeader from '@/components/AppHeader.vue'
import { formatClock, useRecorder } from '@/composables/useRecorder'
import { useLibrary } from '@/composables/useLibrary'
import { useSettings } from '@/composables/useSettings'
import { useNotch } from '@/composables/useNotch'
import { log } from '@/config'

const router = useRouter()
const recorder = useRecorder()
const library = useLibrary()
const { load: loadSettings } = useSettings()
const { notify } = useNotch()

let unlistenOpen: UnlistenFn | undefined
let disposed = false

function openClip(id: string) {
  router.push({ name: 'clip', params: { id } })
}

// Recorder outcomes surface in the header capsule rather than as banners over the page.
watch(
  () => recorder.status.value,
  (status, previous) => {
    if (status.phase !== 'finished' || previous?.phase === 'finished') return
    const id = status.recordingId
    if (id) {
      library.refresh()
      notify({
        title: status.error ? 'Clip saved with errors' : 'Clip saved',
        detail: `${status.source ?? 'Recording'} · ${formatClock(status.elapsedMs)}`,
        tone: status.error ? 'bad' : 'good',
        icon: status.error ? 'close' : 'check',
        action: () => openClip(id),
      })
    } else {
      notify({ title: 'Recording failed', detail: status.error ?? undefined, tone: 'bad', icon: 'close' }, 7000)
    }
  },
)

watch(recorder.lastError, (error) => {
  if (error) notify({ title: "Couldn't start recording", detail: error, tone: 'bad', icon: 'close' }, 7000)
})

onMounted(async () => {
  recorder.attach()
  const unlisten = await listen<string>('app://open-recording', async (event) => {
    await library.refresh()
    openClip(event.payload)
  })
  // Unmounted while awaiting: drop the listener instead of leaking it.
  if (disposed) unlisten()
  else unlistenOpen = unlisten

  // First paint needs clips and settings; the backend holds the splash for its minimum time.
  await Promise.allSettled([library.refresh(), loadSettings()])
  log('main ready')
  invoke('app_ready')
})

onUnmounted(() => {
  disposed = true
  recorder.detach()
  unlistenOpen?.()
})
</script>

<template>
  <div class="relative flex h-full flex-col overflow-hidden">
    <!-- Ambient light: fixed, blurred, behind everything. -->
    <div class="gr-flare gr-flare-1" aria-hidden="true" />
    <div class="gr-flare gr-flare-2" aria-hidden="true" />
    <div class="gr-flare gr-flare-3" aria-hidden="true" />

    <AppHeader />

    <main class="relative z-10 min-h-0 flex-1 overflow-hidden">
      <RouterView v-slot="{ Component, route }">
        <Transition name="page" mode="out-in">
          <component :is="Component" :key="route.fullPath" />
        </Transition>
      </RouterView>
    </main>
  </div>
</template>
