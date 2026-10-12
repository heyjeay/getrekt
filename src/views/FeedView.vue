<script setup lang="ts">
import { computed, onMounted, onUnmounted, ref, watch } from 'vue'
import { useRoute, useRouter } from 'vue-router'
import AppIcon from '@/components/icons/AppIcon.vue'
import FeedItem from '@/components/FeedItem.vue'
import FeedShot from '@/components/FeedShot.vue'
import RepliesPanel from '@/components/RepliesPanel.vue'
import UserAvatar from '@/components/UserAvatar.vue'
import AddFriendDialog from '@/components/AddFriendDialog.vue'
import { useFeed } from '@/composables/useFeed'
import { useViewport } from '@/composables/useViewport'
import { useNotch } from '@/composables/useNotch'
import { useSharing } from '@/composables/useSharing'

const { posts: everyones, sources, loading, refresh } = useFeed()
const route = useRoute()
const router = useRouter()

/**
 * One person's clips, when the friends list sent you here. Kept in the address rather than in a
 * ref so that going back, or clicking another friend, lands where you'd expect.
 */
const only = computed(() => (typeof route.query.friend === 'string' ? route.query.friend : ''))
const onlyName = computed(() => sources.value.find((s) => s.id === only.value)?.name ?? 'them')
const posts = computed(() => (only.value ? everyones.value.filter((post) => post.host && postIsFrom(post, only.value)) : everyones.value))

/** A post belongs to whoever's PC it came from; the feed keys each one by that host's id. */
function postIsFrom(post: (typeof everyones.value)[number], id: string) {
  return post.key.startsWith(`${id}:`)
}

function showEveryone() {
  router.replace({ name: 'feed', query: {} })
}
const { isWide } = useViewport()
const { notify } = useNotch()
const { status: share } = useSharing()

const activeKey = ref<string>()
const repliesFor = ref<string>()
const addingFriend = ref(false)
const scroller = ref<HTMLElement>()

const repliesPost = computed(() => posts.value.find((p) => p.key === repliesFor.value))
const friends = computed(() => sources.value.filter((s) => !s.mine))

// One observer for the whole feed: whichever card is mostly on screen plays, the rest pause.
let observer: IntersectionObserver | undefined
const observed = new Map<string, Element>()

function observe(el: Element | null, key: string) {
  const previous = observed.get(key)
  if (previous === el) return
  // Observers hold strong refs, so unobserve cards that leave the feed.
  if (previous) observer?.unobserve(previous)
  if (!el) {
    observed.delete(key)
    return
  }
  ;(el as HTMLElement).dataset.postKey = key
  observed.set(key, el)
  observer?.observe(el)
}

watch(
  scroller,
  (root) => {
    observer?.disconnect()
    if (!root) return
    observer = new IntersectionObserver(
      (entries) => {
        for (const entry of entries) {
          if (entry.isIntersecting) activeKey.value = (entry.target as HTMLElement).dataset.postKey
        }
      },
      { root, threshold: 0.6 },
    )
    observed.forEach((el) => observer!.observe(el))
  },
  { flush: 'post' },
)

function onFriendAdded(name: string) {
  notify({ title: `Added ${name}`, detail: 'Their posted clips are in your Feed', icon: 'users' })
  refresh()
}

onMounted(refresh)

onUnmounted(() => {
  observer?.disconnect()
  observer = undefined
  observed.clear()
})
</script>

<template>
  <div class="relative flex h-full">
    <div class="flex min-w-0 flex-1 flex-col">
      <!-- Who's in the feed, and whether their PCs are reachable right now. -->
      <div class="flex h-14 shrink-0 items-center gap-2 px-3 sm:px-6">
        <div class="flex min-w-0 flex-1 items-center gap-1.5 overflow-x-auto py-1">
          <span
            v-for="friend in friends"
            :key="friend.id"
            class="flex shrink-0 items-center gap-2 rounded-full border border-white/[0.06] bg-white/[0.03] py-1 pr-3 pl-1 text-xs font-bold"
            :title="friend.state === 'online' ? `${friend.name}'s PC is online` : friend.state === 'unauthorized' ? `${friend.name} reset their link` : `${friend.name}'s PC is offline`"
          >
            <span class="relative">
              <UserAvatar :name="friend.name" :size="24" />
              <span
                class="absolute -right-0.5 -bottom-0.5 size-2.5 rounded-full ring-2 ring-[rgb(var(--surface-0-rgb))]"
                :class="{
                  'bg-done': friend.state === 'online',
                  'animate-pulse bg-paused': friend.state === 'loading',
                  'bg-stone-600': friend.state === 'offline',
                  'bg-rec': friend.state === 'unauthorized',
                }"
              />
            </span>
            <span :class="friend.state === 'online' ? 'text-stone-200' : 'text-stone-500'">{{ friend.name }}</span>
          </span>
          <span v-if="!friends.length" class="text-xs text-stone-500">Add friends to see clips from their PCs.</span>
          <button
            v-if="only"
            type="button"
            class="flex items-center gap-1.5 rounded-xl bg-[rgb(var(--accent-rgb)/0.18)] px-2.5 py-1 text-xs font-bold text-white transition hover:bg-[rgb(var(--accent-rgb)/0.3)]"
            title="Show everyone again"
            @click="showEveryone"
          >
            Only {{ onlyName }}
            <AppIcon name="close" :size="11" />
          </button>
        </div>
        <button
          type="button"
          title="Refresh"
          aria-label="Refresh feed"
          class="gr-fill-muted grid size-9 shrink-0 place-items-center rounded-xl transition-all active:scale-95"
          @click="refresh"
        >
          <AppIcon name="refresh" :size="15" :class="{ 'animate-spin': loading }" />
        </button>
        <button
          type="button"
          class="gr-fill-soft gr-shine flex h-9 shrink-0 items-center gap-2 rounded-xl px-3 text-xs font-bold transition-all active:scale-95"
          @click="addingFriend = true"
        >
          <AppIcon name="plus" :size="14" :stroke="2.5" />
          <span class="hidden sm:inline">Add friend</span>
        </button>
      </div>

      <div v-if="posts.length" ref="scroller" class="min-h-0 flex-1 snap-y snap-mandatory overflow-y-auto">
        <section
          v-for="post in posts"
          :key="post.key"
          :ref="(el) => observe(el as Element | null, post.key)"
          class="flex h-full snap-start justify-center px-3 pb-3 sm:px-8 sm:pb-5"
        >
          <FeedShot
            v-if="post.kind === 'shot'"
            :post="post"
            :active="activeKey === post.key"
            :replies-open="repliesFor === post.key"
            @replies="repliesFor = repliesFor === post.key ? undefined : post.key"
          />
          <FeedItem
            v-else
            :post="post"
            :active="activeKey === post.key"
            :replies-open="repliesFor === post.key"
            @replies="repliesFor = repliesFor === post.key ? undefined : post.key"
          />
        </section>
      </div>

      <div v-else-if="!loading" class="grid flex-1 place-items-center p-4 text-center">
        <div class="gr-surface max-w-sm rounded-3xl px-8 py-8">
          <div class="gr-fill-muted mx-auto mb-5 grid size-16 place-items-center rounded-2xl text-[rgb(var(--accent-tint-rgb))]">
            <AppIcon name="stack" :size="26" />
          </div>
          <h1 class="mb-2 text-xl font-black tracking-tight">Your feed is empty</h1>
          <p class="mb-6 text-sm text-stone-400">
            Post a clip or a screenshot, or add a friend to watch theirs straight from their PC. Nothing is uploaded anywhere.
          </p>
          <div class="flex flex-wrap justify-center gap-2">
            <RouterLink :to="{ name: 'library' }" class="gr-fill-muted rounded-xl px-4 py-2.5 text-sm font-bold">Go to clips</RouterLink>
            <button type="button" class="gr-fill-soft gr-shine rounded-xl px-4 py-2.5 text-sm font-bold" @click="addingFriend = true">
              Add friend
            </button>
          </div>
          <p v-if="!share?.sharing" class="mt-5 text-[11px] text-stone-500">
            Sharing is off, so friends can't see your clips yet.
            <RouterLink :to="{ name: 'settings', hash: '#sharing' }" class="font-bold text-[rgb(var(--accent-tint-rgb))] hover:underline">
              Turn it on
            </RouterLink>
          </p>
        </div>
      </div>
    </div>

    <!-- Wide: docked beside the feed. Narrow: a drawer over it. -->
    <Transition name="fade">
      <div
        v-if="repliesPost && !isWide"
        class="absolute inset-0 z-20 bg-black/50 backdrop-blur-[2px]"
        aria-hidden="true"
        @click="repliesFor = undefined"
      />
    </Transition>
    <Transition name="panel">
      <div
        v-if="repliesPost"
        class="shrink-0"
        :class="isWide ? 'w-[clamp(340px,30vw,440px)] py-6 pr-6' : 'absolute inset-y-3 right-3 z-30 w-[min(400px,calc(100%-24px))]'"
      >
        <RepliesPanel :key="repliesPost.key" :clip-id="repliesPost.room" :host="repliesPost.host" />
      </div>
    </Transition>

    <AddFriendDialog v-if="addingFriend" @close="addingFriend = false" @added="onFriendAdded" />
  </div>
</template>

<style scoped>
.panel-enter-active,
.panel-leave-active {
  transition:
    opacity 200ms ease,
    transform 260ms cubic-bezier(0.2, 0.8, 0.2, 1);
}
.panel-enter-from,
.panel-leave-to {
  opacity: 0;
  transform: translateX(24px);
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
