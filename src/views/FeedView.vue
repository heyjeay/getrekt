<script setup lang="ts">
import { computed, onUnmounted, ref, watch } from 'vue'
import AppIcon from '@/components/icons/AppIcon.vue'
import FeedItem from '@/components/FeedItem.vue'
import RepliesPanel from '@/components/RepliesPanel.vue'
import { useLibrary } from '@/composables/useLibrary'
import { useViewport } from '@/composables/useViewport'

const { recordings, loaded } = useLibrary()
const { isWide } = useViewport()

const posts = computed(() => recordings.value.filter((r) => r.posted))
const activeId = ref<string>()
const repliesFor = ref<string>()
const scroller = ref<HTMLElement>()

// One observer for the whole feed: whichever card is mostly on screen plays, the rest pause.
let observer: IntersectionObserver | undefined
const observed = new Map<string, Element>()

function observe(el: Element | null, id: string) {
  const previous = observed.get(id)
  if (previous === el) return
  // Observers hold strong refs, so unobserve cards that leave the feed.
  if (previous) observer?.unobserve(previous)
  if (!el) {
    observed.delete(id)
    return
  }
  ;(el as HTMLElement).dataset.clipId = id
  observed.set(id, el)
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
          if (entry.isIntersecting) activeId.value = (entry.target as HTMLElement).dataset.clipId
        }
      },
      { root, threshold: 0.6 },
    )
    observed.forEach((el) => observer!.observe(el))
  },
  { flush: 'post' },
)

onUnmounted(() => {
  observer?.disconnect()
  observer = undefined
  observed.clear()
})
</script>

<template>
  <div class="relative flex h-full">
    <div v-if="posts.length" ref="scroller" class="h-full flex-1 snap-y snap-mandatory overflow-y-auto">
      <section
        v-for="post in posts"
        :key="post.id"
        :ref="(el) => observe(el as Element | null, post.id)"
        class="flex h-full snap-start justify-center px-3 py-3 sm:px-8 sm:py-5"
      >
        <FeedItem
          :clip="post"
          :active="activeId === post.id"
          :replies-open="repliesFor === post.id"
          @replies="repliesFor = repliesFor === post.id ? undefined : post.id"
        />
      </section>
    </div>

    <div v-else-if="loaded" class="grid flex-1 place-items-center text-center">
      <div class="max-w-sm">
        <div class="gr-fill-muted mx-auto mb-5 grid size-16 place-items-center rounded-2xl text-[rgb(var(--accent-tint-rgb))]">
          <AppIcon name="upload" :size="26" />
        </div>
        <h1 class="mb-2 text-xl font-black tracking-tight">Your feed is empty</h1>
        <p class="mb-6 px-6 text-sm text-stone-400">Open a clip and hit the post button to share it here.</p>
        <RouterLink :to="{ name: 'library' }" class="gr-fill-soft gr-shine rounded-xl px-5 py-2.5 text-sm font-bold">Go to clips</RouterLink>
      </div>
    </div>

    <!-- Wide: docked beside the feed. Narrow: a drawer over it. -->
    <Transition name="fade">
      <div
        v-if="repliesFor && !isWide"
        class="absolute inset-0 z-20 bg-black/50 backdrop-blur-[2px]"
        aria-hidden="true"
        @click="repliesFor = undefined"
      />
    </Transition>
    <Transition name="panel">
      <div
        v-if="repliesFor"
        class="shrink-0"
        :class="isWide ? 'w-[clamp(340px,30vw,440px)] py-6 pr-6' : 'absolute inset-y-3 right-3 z-30 w-[min(400px,calc(100%-24px))]'"
      >
        <RepliesPanel :key="repliesFor" :clip-id="repliesFor" />
      </div>
    </Transition>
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
