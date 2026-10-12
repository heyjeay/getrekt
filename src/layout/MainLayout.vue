<script setup lang="ts">
import { onMounted, onUnmounted, watch } from 'vue'
import { useRouter } from 'vue-router'
import { invoke } from '@tauri-apps/api/core'
import { listen, type UnlistenFn } from '@tauri-apps/api/event'
import AppHeader from '@/components/AppHeader.vue'
import ContextMenu from '@/components/ContextMenu.vue'
import FriendsSidebar from '@/components/FriendsSidebar.vue'
import { panelOpen, PANEL_WIDTH } from '@/composables/useFriendStatus'
import LockPrompt from '@/components/LockPrompt.vue'
import { useLock } from '@/composables/useLock'
import OnboardingTour from '@/components/OnboardingTour.vue'
import { formatClock, useRecorder } from '@/composables/useRecorder'
import { useLibrary } from '@/composables/useLibrary'
import { useSettings } from '@/composables/useSettings'
import { useSharing } from '@/composables/useSharing'
import { useReplay, type ReplaySaved } from '@/composables/useReplay'
import { useNotch } from '@/composables/useNotch'
import { useUpdates } from '@/composables/useUpdates'
import { log } from '@/config'

const router = useRouter()
const recorder = useRecorder()
const library = useLibrary()
const { settings, loaded: settingsLoaded, load: loadSettings } = useSettings()
const { load: loadSharing } = useSharing()
const { load: loadReplay, lastError: replayError } = useReplay()
const { notify } = useNotch()

let unlistenOpen: UnlistenFn | undefined
let unlistenReplay: UnlistenFn | undefined
let unlistenHighlights: UnlistenFn | undefined
let unlistenShot: (() => void) | undefined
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

function onReplaySaved(saved: ReplaySaved) {
  const id = saved.recordingId
  if (!id) {
    notify({ title: 'Reclip failed', detail: saved.error ?? undefined, tone: 'bad', icon: 'close' }, 7000)
    return
  }
  library.refresh()
  notify({
    title: 'Recliped',
    detail: `${saved.source ?? 'Reclip'} · ${formatClock(saved.durationMs)}`,
    icon: 'rewind',
    action: () => openClip(id),
  })
}

watch(replayError, (error) => {
  if (error) notify({ title: 'Reclip failed', detail: error, tone: 'bad', icon: 'close' }, 7000)
})

const lock = useLock()

watch(recorder.lastError, (error) => {
  if (error) notify({ title: "Couldn't start recording", detail: error, tone: 'bad', icon: 'close' }, 7000)
})

onMounted(async () => {
  lock.refresh()
  recorder.attach()
  const unlisten = await listen<string>('app://open-recording', async (event) => {
    await library.refresh()
    openClip(event.payload)
  })
  const offReplay = await listen<ReplaySaved>('replay://saved', (event) => onReplaySaved(event.payload))
  const offShot = await listen<{ source: string; width: number; height: number; copied: boolean }>('shot://saved', (event) => {
    const { source, width, height, copied } = event.payload
    notify({
      title: 'Screenshot saved',
      detail: `${source} · ${width}×${height}${copied ? ' · copied' : ''}`,
      icon: 'image',
      action: () => invoke('open_screenshot_folder').catch(() => {}),
    })
  })
  const offShotFailed = await listen<string>('shot://failed', (event) => {
    notify({ title: "Couldn't take a screenshot", detail: event.payload, tone: 'bad', icon: 'close' }, 7000)
  })
  // A long recording's highlights, found in the background after it was saved.
  const offHighlights = await listen<{ id: string; count: number }>('highlights://found', async (event) => {
    await library.refresh()
    const { id, count } = event.payload
    if (!count || router.currentRoute.value.name === 'edit') return
    const clip = library.recordings.value.find((r) => r.id === id)
    notify({
      title: `Found ${count} highlight${count === 1 ? '' : 's'}`,
      detail: clip?.title ?? 'In your recording',
      icon: 'sparkle',
      action: () => router.push({ name: 'edit', params: { id }, query: { tab: 'highlights' } }),
    })
  })
  // Unmounted while awaiting: drop the listeners instead of leaking them.
  if (disposed) {
    unlisten()
    offReplay()
    offHighlights()
    offShot()
    offShotFailed()
  } else {
    unlistenOpen = unlisten
    unlistenReplay = offReplay
    unlistenHighlights = offHighlights
    unlistenShot = () => {
      offShot()
      offShotFailed()
    }
  }

  // First paint needs clips and settings; the backend holds the splash for its minimum time.
  await Promise.allSettled([library.refresh(), loadSettings(), loadSharing(), loadReplay()])
  log('main ready')
  invoke('app_ready')
  useUpdates().start()
})

onUnmounted(() => {
  disposed = true
  recorder.detach()
  unlistenOpen?.()
  unlistenReplay?.()
  unlistenHighlights?.()
  unlistenShot?.()
})
</script>

<template>
  <div class="relative flex h-full flex-col overflow-hidden">
    <!-- Ambient light: fixed, blurred, behind everything. -->
    <div class="gr-flare gr-flare-1" aria-hidden="true" />
    <div class="gr-flare gr-flare-2" aria-hidden="true" />
    <div class="gr-flare gr-flare-3" aria-hidden="true" />

    <AppHeader />

    <!-- Who's about, along the right-hand edge of every page. -->
    <FriendsSidebar />

    <!-- One of each for the whole app: the right-click menu, and the prompt for the folder code. -->
    <ContextMenu />
    <LockPrompt />

    <!-- First run only; Settings → Support shows it again. -->
    <OnboardingTour v-if="settingsLoaded && !settings.onboardingSeen" />

    <!-- The page gives up its right-hand edge to the friends panel rather than being covered. -->
    <main
      class="relative z-10 min-h-0 flex-1 overflow-hidden transition-[padding] duration-[260ms] ease-[cubic-bezier(0.22,1,0.36,1)]"
      :style="{ paddingRight: panelOpen ? PANEL_WIDTH : '0' }"
    >
      <RouterView v-slot="{ Component, route }">
        <Transition name="page" mode="out-in">
          <!-- Keyed by path: a #section or ?tab change stays inside the page instead of reloading it. -->
          <component :is="Component" :key="route.path" />
        </Transition>
      </RouterView>
    </main>
  </div>
</template>
