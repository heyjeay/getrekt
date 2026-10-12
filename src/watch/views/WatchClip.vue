<script setup lang="ts">
import { computed, ref } from 'vue'
import { useRouter } from 'vue-router'
import AppIcon from '@/components/icons/AppIcon.vue'
import VideoPlayer from '@/components/VideoPlayer.vue'
import RepliesPanel from '@/components/RepliesPanel.vue'
import WaveMark from '@/components/WaveMark.vue'
import { formatClock } from '@/composables/useRecorder'
import { useViewport } from '@/composables/useViewport'
import { clipThumbUrl, clipVideoUrl } from '@/p2p/host'
import { useWatchHost } from '../useWatchHost'

const props = defineProps<{ id: string }>()
const router = useRouter()
const { host, info, loading } = useWatchHost()
const { isWide } = useViewport()

const clip = computed(() => info.value?.clips.find((c) => c.id === props.id))
/**
 * A link somebody was sent opens straight on this page, before the host has answered. Until it
 * has, "not found" would be a lie — and the first thing the person sees.
 */
const stillLooking = computed(() => !info.value || loading.value)
const repliesOpen = ref(isWide.value)
</script>

<template>
  <div v-if="clip" class="relative mx-auto flex w-full max-w-[1500px] flex-1 gap-5 p-3 sm:p-5 lg:h-[calc(100vh-64px-44px)] lg:gap-6 lg:p-6">
    <section class="flex min-w-0 flex-1 flex-col gap-3 sm:gap-4">
      <header class="flex items-start gap-3">
        <button
          type="button"
          aria-label="Back"
          class="gr-fill-muted mt-0.5 grid size-9 shrink-0 place-items-center rounded-xl active:scale-95 sm:size-10"
          @click="router.push({ name: 'home' })"
        >
          <AppIcon name="back" :size="17" :stroke="2.5" />
        </button>
        <div class="min-w-0 flex-1">
          <h1 class="truncate text-lg font-black tracking-tight sm:text-2xl">{{ clip.title }}</h1>
          <ul class="mt-1.5 flex flex-wrap items-center gap-1.5 text-[11px] font-bold">
            <li
              class="flex items-center gap-1.5 rounded-full border border-white/[0.06] px-2.5 py-1"
              :class="clip.isGame ? 'bg-[rgb(var(--accent-rgb)/0.14)] text-[rgb(var(--accent-tint-rgb))]' : 'bg-white/[0.04] text-stone-300'"
            >
              <AppIcon :name="clip.isGame ? 'gamepad' : 'monitor'" :size="12" :stroke="2.2" />
              {{ clip.source || 'Recording' }}
            </li>
            <li class="flex items-center gap-1.5 rounded-full border border-white/[0.06] bg-white/[0.04] px-2.5 py-1 text-stone-300">
              <AppIcon name="clock" :size="12" :stroke="2.2" />
              {{ formatClock(clip.durationMs) }}
            </li>
            <li class="flex items-center gap-1.5 rounded-full border border-white/[0.06] bg-white/[0.04] px-2.5 py-1 text-stone-300">
              <AppIcon name="users" :size="12" :stroke="2.2" />
              {{ clip.views }} views
            </li>
          </ul>
        </div>
        <button
          type="button"
          class="flex h-9 shrink-0 items-center gap-2 rounded-xl px-3 text-xs font-bold active:scale-95 sm:h-10"
          :class="repliesOpen ? 'gr-fill-soft text-white' : 'gr-fill-muted text-stone-200'"
          :aria-expanded="repliesOpen"
          @click="repliesOpen = !repliesOpen"
        >
          <AppIcon name="comment" :size="15" :stroke="2.2" />
          <span class="hidden md:inline">Replies</span>
        </button>
      </header>

      <VideoPlayer
        :src="clipVideoUrl(host, clip.id)"
        :poster="clipThumbUrl(host, clip.id)"
        :can-post="false"
        class="aspect-video min-h-0 lg:aspect-auto lg:flex-1"
      />

      <div v-if="clip.caption" class="gr-card flex items-center gap-4 rounded-2xl px-4 py-2.5 sm:px-5 sm:py-3">
        <WaveMark class="hidden h-8 w-10 shrink-0 text-[rgb(var(--accent-tint-rgb))] sm:block" />
        <div class="min-w-0 flex-1">
          <p class="gr-label mb-0.5">Caption</p>
          <p class="text-sm sm:text-[15px]">{{ clip.caption }}</p>
        </div>
      </div>
    </section>

    <Transition name="fade">
      <div v-if="repliesOpen && !isWide" class="fixed inset-0 z-40 bg-black/50 backdrop-blur-[2px]" @click="repliesOpen = false" />
    </Transition>
    <Transition name="panel">
      <RepliesPanel
        v-if="repliesOpen"
        :clip-id="clip.id"
        :host="host"
        class="shrink-0"
        :class="isWide ? 'w-[clamp(340px,30vw,420px)]' : 'fixed inset-y-3 right-3 z-50 h-auto w-[min(400px,calc(100%-24px))]'"
      />
    </Transition>
  </div>

  <div v-else-if="stillLooking" class="grid flex-1 place-items-center p-6 text-center">
    <div class="gr-surface max-w-sm rounded-3xl px-8 py-7">
      <AppIcon name="refresh" :size="22" class="mx-auto mb-3 animate-spin text-stone-400" />
      <p class="mb-1 font-black">Fetching the clip…</p>
      <p class="text-sm text-stone-400">Straight from the PC that recorded it.</p>
    </div>
  </div>

  <div v-else class="grid flex-1 place-items-center p-6 text-center">
    <div class="gr-surface max-w-sm rounded-3xl px-8 py-7">
      <p class="mb-1 font-black">Clip not found</p>
      <p class="mb-5 text-sm text-stone-400">It may have been unposted.</p>
      <RouterLink :to="{ name: 'home' }" class="gr-fill-soft gr-shine inline-block rounded-xl px-5 py-2.5 text-sm font-bold">All clips</RouterLink>
    </div>
  </div>
</template>

<style scoped>
.panel-enter-active,
.panel-leave-active {
  transition:
    opacity 200ms ease,
    transform 300ms cubic-bezier(0.22, 1, 0.36, 1);
}
.panel-enter-from,
.panel-leave-to {
  opacity: 0;
  transform: translateX(32px);
}
.fade-enter-active,
.fade-leave-active {
  transition: opacity 200ms ease;
}
.fade-enter-from,
.fade-leave-to {
  opacity: 0;
}
</style>
