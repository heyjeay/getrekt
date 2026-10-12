<script setup lang="ts">
import { computed, effectScope, onMounted, onUnmounted, ref, shallowRef, watch, type EffectScope } from 'vue'
import AppIcon from './icons/AppIcon.vue'
import WaveMark from './WaveMark.vue'
import UserAvatar from './UserAvatar.vue'
import { formatCount, useSocial } from '@/composables/useSocial'
import { useShots } from '@/composables/useShots'
import type { FeedPost } from '@/composables/useFeed'
import { shotImageUrl, shotThumbUrl } from '@/p2p/host'

const props = defineProps<{ post: FeedPost; active: boolean; repliesOpen: boolean }>()
const emit = defineEmits<{ replies: [] }>()

const shot = computed(() => props.post.shot!)
/** What they called it, or the game it came from when they didn't. */
const title = computed(() => shot.value.title || shot.value.app || 'Screenshot')
const thumbUrl = computed(() => shotThumbUrl(props.post.host, shot.value.id))
const fullUrl = computed(() => shotImageUrl(props.post.host, shot.value.id))

/**
 * Likes and replies, live from the PC that has the picture, exactly as a clip's are. Joining waits
 * until the card is on screen: scrolling past shouldn't count as a view or hold a socket open.
 */
const live = shallowRef<ReturnType<typeof useSocial> | null>(null)
let scope: EffectScope | undefined
watch(
  () => props.active,
  (active) => {
    if (!active || scope) return
    scope = effectScope()
    live.value = scope.run(() => useSocial(props.post.host, props.post.room, shot.value)) ?? null
  },
  { immediate: true },
)
const stats = computed(() => live.value?.stats.value ?? { likes: shot.value.likes, views: shot.value.views, liked: false })
const counts = computed(() => ({
  likes: formatCount(stats.value.likes),
  replies: formatCount(live.value?.replies.value.length ?? shot.value.replies),
  views: formatCount(stats.value.views),
}))
const toggleLike = () => live.value?.toggleLike()

/**
 * The thumbnail blown up behind, then the real picture over it once that has decoded. Friends' PCs
 * are on home connections, so a 4K screenshot takes a moment; this way the card is never empty.
 * Unlike a clip, a picture is one fetch and then done, so it doesn't wait for the card to be the
 * active one — the browser's own lazy loading keeps it to what's near the window.
 */
const ready = ref(false)
const broken = ref(false)

// Screenshots keep their own shape rather than being cropped to a clip's 9:16.
const shape = computed(() => ({ aspectRatio: `${shot.value.width} / ${shot.value.height}` }))

const { shots, loaded, refresh, reveal, post: setPosted } = useShots()
/** Your own copy of this one, so Show in folder and Take out of feed have a path to work with. */
const file = computed(() => (props.post.mine ? shots.value.find((s) => s.shareId === shot.value.id) : undefined))

// The feed can be the first page opened, before Media has read the folder. Only your own posts
// need the file behind them, so only those ask for the list.
onMounted(() => {
  if (props.post.mine && !loaded.value) refresh()
})

onUnmounted(() => scope?.stop())
</script>

<template>
  <!--
    A screenshot is whatever shape it was taken at, not a clip's 9:16, so it can't fill the height.
    The picture, its header and the buttons are therefore sized as one block and centred together:
    `items-end` on that block keeps the buttons level with the bottom of the picture instead of
    with the bottom of the page.
  -->
  <div class="flex h-full max-w-full items-center justify-center">
    <div class="flex max-h-full min-w-0 items-end gap-2.5 sm:gap-4">
      <div class="flex min-h-0 min-w-0 flex-col">
        <div class="mb-2 flex items-center gap-3 sm:mb-3">
          <UserAvatar :name="post.mine ? 'You' : post.author" :size="32" class="shrink-0" />
          <div class="w-0 min-w-0 flex-1">
            <h2 class="truncate text-base leading-tight font-black tracking-tight sm:text-lg">{{ title }}</h2>
            <p class="truncate text-[11px] text-stone-500">
              {{ post.mine ? 'Your screenshot' : `From ${post.author}'s PC` }} &middot; {{ shot.width }}&times;{{ shot.height }}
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

        <!-- The thumb is what sizes the frame: it shrinks to fit whichever runs out first, the
             height left over under the header or the width of the column. -->
        <div class="relative flex min-h-0 overflow-hidden rounded-2xl border border-white/[0.06] bg-black">
          <img
            :src="thumbUrl"
            alt=""
            aria-hidden="true"
            class="block max-h-full max-w-full object-cover transition-[filter] duration-300"
            :class="ready || broken ? 'blur-none' : 'blur-xl'"
            :style="shape"
          />
          <img
            v-if="!broken"
            :src="fullUrl"
            :alt="`Screenshot of ${shot.app || 'a game'}`"
            loading="lazy"
            decoding="async"
            class="absolute inset-0 size-full object-contain transition-opacity duration-200"
            :class="ready ? 'opacity-100' : 'opacity-0'"
            @load="ready = true"
            @error="broken = true"
          />

          <div v-if="broken" class="absolute inset-0 grid place-items-center bg-black/80 p-6 text-center text-xs text-stone-500">
            <div>
              <AppIcon name="image" :size="22" class="mx-auto mb-2" />
              <p>Their PC went offline before this one finished loading.</p>
            </div>
          </div>

          <div
            v-else
            class="pointer-events-none absolute inset-x-0 bottom-0 flex items-center gap-4 bg-gradient-to-t from-black/70 to-transparent px-4 pt-16 pb-4"
          >
            <WaveMark class="hidden shrink-0 text-[rgb(var(--accent-tint-rgb))] sm:block" />
            <div class="min-w-0">
              <p class="text-[10px] text-white/85">{{ new Date(shot.createdAt).toLocaleDateString() }}</p>
              <p class="line-clamp-2 text-[15px] leading-5">{{ shot.caption || title }}</p>
            </div>
          </div>

          <!-- Says which of the two this is, the same badge the Media grid uses. -->
          <span
            class="absolute top-3 right-3 grid size-9 place-items-center rounded-xl bg-black/55 text-white backdrop-blur-md"
            title="Screenshot"
            aria-hidden="true"
          >
            <AppIcon name="image" :size="16" />
          </span>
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
        <button
          type="button"
          title="Replies"
          class="gr-fill-muted grid size-11 place-items-center rounded-2xl transition-all active:scale-90 sm:size-12"
          @click="emit('replies')"
        >
          <AppIcon name="comment" :size="19" filled :stroke="0" />
        </button>
        <span class="mb-2">{{ counts.replies }}</span>
        <div class="gr-fill-muted grid size-11 place-items-center rounded-2xl sm:size-12" title="Views">
          <AppIcon name="users" :size="18" />
        </div>
        <span :class="{ 'mb-2': !!file }">{{ counts.views }}</span>
        <template v-if="file">
          <button
            type="button"
            title="Show in folder"
            class="gr-fill-muted grid size-11 place-items-center rounded-2xl transition-all active:scale-90 sm:size-12"
            @click="reveal(file)"
          >
            <AppIcon name="folder" :size="18" />
          </button>
          <button
            type="button"
            title="Take out of your feed"
            class="gr-fill-muted mt-2 grid size-11 place-items-center rounded-2xl transition-all active:scale-90 sm:size-12"
            @click="setPosted(file, false)"
          >
            <AppIcon name="close" :size="18" />
          </button>
        </template>
      </div>
    </div>
  </div>
</template>
