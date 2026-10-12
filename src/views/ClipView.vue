<script setup lang="ts">
import { computed, onMounted, ref } from 'vue'
import { useRouter } from 'vue-router'
import AppIcon from '@/components/icons/AppIcon.vue'
import AdvancedStats from '@/components/AdvancedStats.vue'
import ShareDialog from '@/components/ShareDialog.vue'
import VideoPlayer from '@/components/VideoPlayer.vue'
import RepliesPanel from '@/components/RepliesPanel.vue'
import WaveMark from '@/components/WaveMark.vue'
import { formatClock } from '@/composables/useRecorder'
import { useLibrary, thumbSrc, videoSrc, type Recording } from '@/composables/useLibrary'
import { useNotch } from '@/composables/useNotch'
import { useQuickShare } from '@/composables/useQuickShare'
import { useViewport } from '@/composables/useViewport'
import { useSharing } from '@/composables/useSharing'
import { log } from '@/config'

const props = defineProps<{ id: string }>()
const router = useRouter()
const library = useLibrary()
const { notify } = useNotch()
const { shareClip } = useQuickShare()
const { isWide } = useViewport()
const { status: share, localHost } = useSharing()

const clip = ref<Recording>()
const missing = ref(false)
// Docked open on wide windows; on narrow ones it's a drawer you pull out when you want it.
const repliesOpen = ref(isWide.value)
/** Video quality, smoothness and live capture numbers under the player. */
const advancedOpen = ref(false)
const shareOpen = ref(false)
const title = ref('')
const caption = ref('')
const durationMs = ref(0)

const meta = computed(() => {
  const c = clip.value
  if (!c) return []
  const length = durationMs.value || c.durationMs
  return [
    { icon: c.isGame ? 'gamepad' : 'monitor', text: c.source || 'Recording', accent: c.isGame },
    { icon: 'clock', text: formatClock(length, length >= 3_600_000) },
    c.height ? { icon: 'window', text: `${c.height}p` } : null,
    { icon: 'calendar', text: new Date(c.createdAt).toLocaleDateString([], { day: 'numeric', month: 'short', year: 'numeric' }) },
  ].filter((m): m is { icon: 'gamepad' | 'monitor' | 'clock' | 'window' | 'calendar'; text: string; accent?: boolean } => !!m)
})

async function saveField(field: 'title' | 'caption') {
  if (!clip.value) return
  const value = field === 'title' ? title.value : caption.value
  if (value.trim() === clip.value[field]) return
  if (field === 'title' && !value.trim()) {
    title.value = clip.value.title
    return
  }
  clip.value = await library.update(props.id, { [field]: value })
}

async function post() {
  if (!clip.value) return
  clip.value = await library.update(props.id, { posted: !clip.value.posted })
  const sharing = share.value?.sharing
  notify({
    title: clip.value.posted ? 'Posted to your feed' : 'Removed from your feed',
    // Posting marks the clip shareable; friends only reach it while this PC is sharing.
    detail: clip.value.posted && !sharing ? 'Turn on sharing in Settings so friends can watch' : clip.value.title,
    icon: clip.value.posted ? 'upload' : 'check',
    action: clip.value.posted
      ? () => router.push(sharing ? { name: 'feed' } : { name: 'settings', hash: '#sharing' })
      : undefined,
  })
}

onMounted(async () => {
  try {
    clip.value = await library.get(props.id)
    title.value = clip.value.title
    caption.value = clip.value.caption
  } catch (error) {
    log('clip not found', props.id, error)
    missing.value = true
  }
})
</script>

<template>
  <div v-if="clip" class="relative flex h-full gap-5 p-3 sm:p-5 lg:gap-6 lg:p-6">
    <section class="flex min-w-0 flex-1 flex-col gap-3 sm:gap-4">
      <!-- Title bar -->
      <header class="flex items-start gap-3">
        <button
          type="button"
          aria-label="Back"
          class="gr-fill-muted mt-0.5 grid size-9 shrink-0 place-items-center rounded-xl transition-all active:scale-95 sm:size-10"
          @click="router.back()"
        >
          <AppIcon name="back" :size="17" :stroke="2.5" />
        </button>

        <div class="min-w-0 flex-1">
          <input
            v-model="title"
            maxlength="120"
            aria-label="Clip title"
            class="-mx-1.5 w-[calc(100%+12px)] truncate rounded-lg bg-transparent px-1.5 py-0.5 text-lg font-black tracking-tight outline-none hover:bg-white/[0.03] focus:bg-white/5 sm:text-2xl"
            @blur="saveField('title')"
            @keydown.enter="($event.target as HTMLInputElement).blur()"
          />
          <ul class="mt-1.5 flex flex-wrap items-center gap-1.5">
            <li
              v-for="item in meta"
              :key="item.icon"
              class="flex items-center gap-1.5 rounded-full border border-white/[0.06] px-2.5 py-1 text-[11px] font-bold"
              :class="item.accent ? 'bg-[rgb(var(--accent-rgb)/0.14)] text-[rgb(var(--accent-tint-rgb))]' : 'bg-white/[0.04] text-stone-300'"
            >
              <AppIcon :name="item.icon" :size="12" :stroke="2.2" />
              {{ item.text }}
            </li>
          </ul>
        </div>

        <div class="flex shrink-0 items-center gap-1.5">
          <button
            type="button"
            aria-label="Show in folder"
            title="Show in folder"
            class="gr-fill-muted hidden size-10 place-items-center rounded-xl transition-all active:scale-95 sm:grid"
            @click="library.reveal(clip.id)"
          >
            <AppIcon name="folder" :size="16" />
          </button>
          <button
            type="button"
            class="gr-fill-muted flex h-9 items-center gap-2 rounded-xl px-3 text-xs font-bold text-stone-200 transition-all active:scale-95 sm:h-10"
            title="TikTok, Shorts, Reels, YouTube, Discord, X"
            @click="shareOpen = true"
          >
            <AppIcon name="send" :size="15" :stroke="2.2" />
            <span class="hidden md:inline">Share</span>
          </button>
          <button
            type="button"
            class="gr-fill-muted flex h-9 items-center gap-2 rounded-xl px-3 text-xs font-bold text-stone-200 transition-all active:scale-95 sm:h-10"
            aria-label="Copy a share link"
            title="Copy a link anyone can watch it on, streamed from this PC"
            @click="shareClip(clip.id)"
          >
            <AppIcon name="send" :size="15" :stroke="2.2" />
            <span class="hidden md:inline">Share</span>
          </button>
          <RouterLink
            :to="{ name: 'edit', params: { id: clip.id } }"
            class="gr-fill-soft gr-shine flex h-9 items-center gap-2 rounded-xl px-3 text-xs font-bold text-white transition-all active:scale-95 sm:h-10"
            title="Trim, filters, crop and more"
          >
            <AppIcon name="sliders" :size="15" :stroke="2.2" />
            <span class="hidden md:inline">Edit</span>
          </RouterLink>
          <button
            type="button"
            class="flex h-9 items-center gap-2 rounded-xl px-3 text-xs font-bold transition-all active:scale-95 sm:h-10"
            :class="advancedOpen ? 'gr-fill-soft text-white' : 'gr-fill-muted text-stone-200'"
            :aria-expanded="advancedOpen"
            aria-label="Advanced"
            title="Video quality and smoothness"
            @click="advancedOpen = !advancedOpen"
          >
            <AppIcon name="activity" :size="15" :stroke="2.2" />
            <span class="hidden md:inline">Advanced</span>
          </button>
          <button
            type="button"
            class="flex h-9 items-center gap-2 rounded-xl px-3 text-xs font-bold transition-all active:scale-95 sm:h-10"
            :class="repliesOpen ? 'gr-fill-soft text-white' : 'gr-fill-muted text-stone-200'"
            :aria-expanded="repliesOpen"
            aria-label="Replies"
            @click="repliesOpen = !repliesOpen"
          >
            <AppIcon name="comment" :size="15" :stroke="2.2" />
            <span class="hidden md:inline">Replies</span>
          </button>
        </div>
      </header>

      <VideoPlayer
        :src="videoSrc(clip)"
        :poster="thumbSrc(clip) || undefined"
        :posted="clip.posted"
        class="min-h-0 flex-1"
        @share="post"
        @duration="durationMs = $event"
      />

      <Transition name="fade">
        <AdvancedStats v-if="advancedOpen" :clip-id="clip.id" :source-fps="clip.sourceFps" :open="advancedOpen" class="max-h-[45%] shrink-0 overflow-y-auto" />
      </Transition>

      <!-- Caption -->
      <div class="gr-card flex items-center gap-4 rounded-2xl px-4 py-2.5 sm:px-5 sm:py-3">
        <WaveMark class="hidden h-8 w-10 shrink-0 text-[rgb(var(--accent-tint-rgb))] sm:block" />
        <div class="min-w-0 flex-1">
          <p class="gr-label mb-0.5">Caption</p>
          <input
            v-model="caption"
            maxlength="500"
            placeholder="Say something about this clip…"
            aria-label="Caption"
            class="-mx-1 w-[calc(100%+8px)] rounded-lg bg-transparent px-1 py-0.5 text-sm outline-none placeholder:text-stone-500 focus:bg-white/5 sm:text-[15px]"
            @blur="saveField('caption')"
            @keydown.enter="($event.target as HTMLInputElement).blur()"
          />
        </div>
      </div>
    </section>

    <ShareDialog v-if="shareOpen" :clip="clip" @close="shareOpen = false" />

    <!-- Wide: docked beside the player. Narrow: a drawer over it, dismissed by the scrim. -->
    <Transition name="fade">
      <div
        v-if="repliesOpen && !isWide"
        class="absolute inset-0 z-20 bg-black/50 backdrop-blur-[2px]"
        aria-hidden="true"
        @click="repliesOpen = false"
      />
    </Transition>
    <Transition name="panel">
      <RepliesPanel
        v-if="repliesOpen"
        :key="localHost?.baseUrl ?? 'offline'"
        :clip-id="clip.id"
        :host="localHost"
        class="shrink-0"
        :class="
          isWide
            ? 'w-[clamp(340px,30vw,420px)]'
            : 'absolute inset-y-3 right-3 z-30 w-[min(400px,calc(100%-24px))] shadow-[0_20px_60px_rgba(0,0,0,0.6)]'
        "
      />
    </Transition>
  </div>

  <div v-else-if="missing" class="grid h-full place-items-center p-6 text-center">
    <div class="gr-surface max-w-sm rounded-3xl px-8 py-7">
      <div class="gr-fill-muted mx-auto mb-4 grid size-12 place-items-center rounded-2xl text-[rgb(var(--accent-tint-rgb))]">
        <AppIcon name="clips" :size="22" />
      </div>
      <p class="mb-1 font-black">Clip not found</p>
      <p class="mb-5 text-sm text-stone-400">It may have been deleted or moved.</p>
      <RouterLink :to="{ name: 'library' }" class="gr-fill-soft gr-shine inline-block rounded-xl px-5 py-2.5 text-sm font-bold">
        Back to clips
      </RouterLink>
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
