<script setup lang="ts">
import { computed, effectScope, onUnmounted, ref, shallowRef, watch, type EffectScope } from 'vue'
import AppIcon from './icons/AppIcon.vue'
import WaveMark from './WaveMark.vue'
import UserAvatar from './UserAvatar.vue'
import { formatCount, useSocial } from '@/composables/useSocial'
import { useLibrary } from '@/composables/useLibrary'
import { useFeedMuted } from '@/composables/useFeedMuted'
import type { FeedPost } from '@/composables/useFeed'
import { clipThumbUrl, clipVideoUrl } from '@/p2p/host'

const props = defineProps<{ post: FeedPost; active: boolean; repliesOpen: boolean }>()
const emit = defineEmits<{ replies: [] }>()

// Only clip posts reach this card; FeedShot draws the screenshots.
const clip = computed(() => props.post.clip!)
const videoUrl = computed(() => clipVideoUrl(props.post.host, clip.value.id))
const thumbUrl = computed(() => clipThumbUrl(props.post.host, clip.value.id))

// One mute switch for the whole feed, like any short-video app: unmute once and every clip you
// scroll to plays with sound. Only the on-screen card plays, so clips never talk over each other.
const feedMuted = useFeedMuted()

const { reveal } = useLibrary()

// Stay off the owner's PC until the card is actually on screen: scrolling past shouldn't count as
// a view or hold a socket open. Once joined, keep it for this card's life so likes stay live.
const live = shallowRef<ReturnType<typeof useSocial> | null>(null)
let scope: EffectScope | undefined
watch(
  () => props.active,
  (active) => {
    if (!active || scope) return
    scope = effectScope()
    live.value = scope.run(() => useSocial(props.post.host, props.post.room, clip.value)) ?? null
  },
  { immediate: true },
)
const stats = computed(() => live.value?.stats.value ?? { likes: clip.value.likes, views: clip.value.views, liked: false })
const toggleLike = () => live.value?.toggleLike()

const video = ref<HTMLVideoElement>()
const progress = ref(0)
const paused = ref(true)
let frame = 0

function tick() {
  const v = video.value
  if (!v) return
  progress.value = v.duration ? (v.currentTime / v.duration) * 100 : 0
  if (!v.paused) frame = requestAnimationFrame(tick)
}

async function play() {
  const v = video.value
  if (!v) return
  v.muted = feedMuted.value
  try {
    await v.play()
  } catch (error) {
    // Autoplay with sound can be refused before the window has had a click; fall back to muted
    // rather than a frozen card, and let the speaker button bring the sound back.
    if ((error as DOMException).name !== 'NotAllowedError' || v.muted) return
    feedMuted.value = true
    v.muted = true
    await v.play().catch(() => {})
  }
}

// Only the on-screen card decodes; everything else stays paused at zero cost.
watch(
  () => props.active,
  (active) => {
    const v = video.value
    if (!v) return
    if (active) play()
    else v.pause()
  },
  { flush: 'post' },
)

watch(feedMuted, (muted) => {
  if (video.value) video.value.muted = muted
})

function onPlay() {
  paused.value = false
  cancelAnimationFrame(frame)
  frame = requestAnimationFrame(tick)
}

function onPause() {
  paused.value = true
  cancelAnimationFrame(frame)
}

const counts = computed(() => ({
  likes: formatCount(stats.value.likes),
  replies: formatCount(live.value?.replies.value.length ?? clip.value.replies),
  views: formatCount(stats.value.views),
}))

function togglePlay() {
  const v = video.value
  if (!v) return
  if (v.paused) play()
  else v.pause()
}

onUnmounted(() => {
  scope?.stop()
  cancelAnimationFrame(frame)
  if (video.value) {
    video.value.pause()
    video.value.removeAttribute('src')
    video.value.load()
  }
})
</script>

<template>
  <div class="flex h-full max-w-full items-end gap-2.5 sm:gap-4">
    <div class="flex h-full flex-col">
      <div class="mb-2 flex items-center gap-3 sm:mb-3">
        <UserAvatar :name="post.mine ? 'You' : post.author" :size="32" class="shrink-0" />
        <div class="w-0 min-w-0 flex-1">
          <h2 class="truncate text-base leading-tight font-black tracking-tight sm:text-lg">{{ clip.title }}</h2>
          <p class="truncate text-[11px] text-stone-500">
            {{ post.mine ? 'Your clip' : `From ${post.author}'s PC` }} · {{ clip.source || 'Recording' }}
          </p>
        </div>
        <button
          type="button"
          class="flex shrink-0 items-center gap-2 rounded-xl px-2 py-1 text-xs font-bold transition hover:bg-white/5"
          :class="repliesOpen ? 'text-[rgb(var(--accent-tint-rgb))]' : 'text-stone-300'"
          :aria-expanded="repliesOpen"
          @click="emit('replies')"
        >
          <AppIcon name="comment" :size="15" :stroke="2.2" />
          <span class="hidden md:inline">{{ repliesOpen ? 'Hide replies' : 'Replies' }}</span>
        </button>
      </div>

      <div class="relative aspect-[9/16] min-h-0 flex-1 overflow-hidden rounded-2xl border border-white/[0.06] bg-black">
        <video
          ref="video"
          :src="videoUrl"
          :poster="thumbUrl"
          preload="metadata"
          loop
          playsinline
          class="size-full object-cover"
          @click="togglePlay"
          @play="onPlay"
          @pause="onPause"
        />

        <button
          type="button"
          :aria-label="feedMuted ? 'Unmute feed' : 'Mute feed'"
          :title="feedMuted ? 'Unmute' : 'Mute'"
          class="absolute top-3 right-3 grid size-9 place-items-center rounded-xl bg-black/55 text-white backdrop-blur-md transition hover:bg-black/75 active:scale-90"
          @click="feedMuted = !feedMuted"
        >
          <AppIcon :name="feedMuted ? 'mute' : 'volume'" :size="17" />
        </button>

        <Transition name="orb">
          <span
            v-if="active && paused"
            class="gr-fill-soft pointer-events-none absolute top-1/2 left-1/2 grid size-16 -translate-x-1/2 -translate-y-1/2 place-items-center rounded-full"
            aria-hidden="true"
          >
            <AppIcon name="play" :size="26" filled :stroke="0" />
          </span>
        </Transition>

        <div class="pointer-events-none absolute inset-x-0 bottom-0 flex items-center gap-4 bg-gradient-to-t from-black/70 to-transparent px-4 pt-16 pb-9">
          <WaveMark class="hidden shrink-0 text-[rgb(var(--accent-tint-rgb))] sm:block" />
          <div class="min-w-0">
            <p class="text-[10px] text-white/85">{{ new Date(clip.createdAt).toLocaleDateString() }}</p>
            <p class="line-clamp-2 text-[15px] leading-5">{{ clip.caption || clip.title }}</p>
          </div>
        </div>

        <div class="absolute inset-x-3 bottom-3 h-[5px] overflow-hidden rounded-full bg-white/15">
          <div class="h-full rounded-full bg-[rgb(var(--accent-rgb))]" :style="{ width: `${progress}%` }" />
        </div>
      </div>
    </div>

    <div class="flex shrink-0 flex-col items-center gap-1.5 pb-1 text-[11px] font-bold text-stone-300">
      <button
        type="button"
        :title="stats.liked ? 'Unlike' : 'Like'"
        class="grid size-11 place-items-center rounded-2xl transition-all active:scale-90 sm:size-12"
        :class="stats.liked ? 'gr-fill-soft text-[rgb(var(--accent-tint-rgb))]' : 'gr-fill-muted text-white'"
        @click="toggleLike"
      >
        <AppIcon name="heart" :size="21" filled :stroke="0" />
      </button>
      <span class="mb-2">{{ counts.likes }}</span>
      <button type="button" title="Replies" class="gr-fill-muted grid size-11 place-items-center rounded-2xl transition-all active:scale-90 sm:size-12" @click="emit('replies')">
        <AppIcon name="comment" :size="19" filled :stroke="0" />
      </button>
      <span class="mb-2">{{ counts.replies }}</span>
      <div class="gr-fill-muted grid size-11 place-items-center rounded-2xl sm:size-12" title="Views">
        <AppIcon name="users" :size="18" />
      </div>
      <span :class="{ 'mb-2': post.mine }">{{ counts.views }}</span>
      <button
        v-if="post.mine"
        type="button"
        title="Show in folder"
        class="gr-fill-muted grid size-11 place-items-center rounded-2xl transition-all active:scale-90 sm:size-12"
        @click="reveal(clip.id)"
      >
        <AppIcon name="folder" :size="18" />
      </button>
    </div>
  </div>
</template>

<style scoped>
.orb-enter-active,
.orb-leave-active {
  transition:
    opacity 160ms ease,
    transform 200ms cubic-bezier(0.34, 1.4, 0.4, 1);
}
.orb-enter-from,
.orb-leave-to {
  opacity: 0;
  transform: translate(-50%, -50%) scale(0.8);
}
</style>
