<script setup lang="ts">
import { computed, ref } from 'vue'
import { useRouter } from 'vue-router'
import ClipCard from '@/components/ClipCard.vue'
import AppIcon, { type IconName } from '@/components/icons/AppIcon.vue'
import { useLibrary, type Recording } from '@/composables/useLibrary'
import { keycaps, useSettings } from '@/composables/useSettings'
import { formatClock } from '@/composables/useRecorder'

const router = useRouter()
const { recordings, loaded, remove, reveal } = useLibrary()
const { settings } = useSettings()

type Filter = 'all' | 'games' | 'desktop' | 'posted'
const filter = ref<Filter>('all')

const tests: Record<Filter, (r: Recording) => boolean> = {
  all: () => true,
  games: (r) => r.isGame,
  desktop: (r) => !r.isGame,
  posted: (r) => r.posted,
}

const filters = computed(() =>
  (
    [
      { id: 'all', label: 'All', icon: 'clips' },
      { id: 'games', label: 'Games', icon: 'gamepad' },
      { id: 'desktop', label: 'Desktop', icon: 'monitor' },
      { id: 'posted', label: 'Posted', icon: 'upload' },
    ] as { id: Filter; label: string; icon: IconName }[]
  ).map((f) => ({ ...f, count: recordings.value.filter(tests[f.id]).length })),
)

const visible = computed(() => recordings.value.filter(tests[filter.value]))
const totalTime = computed(() => formatClock(recordings.value.reduce((sum, r) => sum + r.durationMs, 0), true))
</script>

<template>
  <section class="h-full overflow-y-auto px-3 py-4 sm:px-6 sm:py-6 lg:px-8 lg:py-7">
    <template v-if="recordings.length">
      <header class="mb-4 flex flex-wrap items-end justify-between gap-3 px-1 sm:mb-6">
        <div>
          <p class="gr-label mb-1">Library</p>
          <h1 class="flex items-baseline gap-3 text-2xl font-black tracking-tight sm:text-3xl">
            Clips
            <span class="text-sm font-bold tracking-normal text-stone-500">{{ recordings.length }} · {{ totalTime }}</span>
          </h1>
        </div>

        <div role="tablist" aria-label="Filter clips" class="flex gap-1 rounded-2xl border border-white/[0.06] bg-black/25 p-1">
          <button
            v-for="f in filters"
            :key="f.id"
            type="button"
            role="tab"
            :aria-selected="filter === f.id"
            :title="f.label"
            class="flex items-center gap-1.5 rounded-xl px-2.5 py-1.5 text-xs font-bold transition-all sm:px-3"
            :class="filter === f.id ? 'gr-fill-soft text-white' : 'text-stone-400 hover:text-white'"
            @click="filter = f.id"
          >
            <AppIcon :name="f.icon" :size="13" :stroke="2.2" />
            <span class="hidden sm:inline">{{ f.label }}</span>
            <span class="text-[10px] opacity-60">{{ f.count }}</span>
          </button>
        </div>
      </header>

      <TransitionGroup
        v-if="visible.length"
        tag="div"
        name="grid"
        class="relative grid grid-cols-[repeat(auto-fill,minmax(min(100%,270px),1fr))] gap-3 sm:gap-5 lg:gap-6"
      >
        <ClipCard
          v-for="clip in visible"
          :key="clip.id"
          :clip="clip"
          @open="router.push({ name: 'clip', params: { id: clip.id } })"
          @reveal="reveal(clip.id)"
          @delete="remove(clip.id)"
        />
      </TransitionGroup>

      <p v-else class="py-16 text-center text-sm text-stone-500">Nothing here yet.</p>
    </template>

    <div v-else-if="loaded" class="grid h-full place-items-center">
      <div class="gr-surface mx-3 max-w-sm rounded-3xl px-8 py-9 text-center">
        <div class="gr-fill-soft gr-shine mx-auto mb-5 grid size-16 place-items-center rounded-full">
          <span class="size-6 rounded-full bg-rec shadow-[0_0_20px_rgba(246,61,52,0.6)]" />
        </div>
        <h1 class="mb-2 text-2xl font-black tracking-tight">No clips yet</h1>
        <p class="text-sm text-stone-400">
          Hit <strong class="text-white">Record</strong> or press
          <template v-for="(cap, i) in keycaps(settings.hotkeys.record)" :key="i">
            <span v-if="i" class="text-stone-500">+</span>
            <kbd class="mx-0.5 rounded-md border border-white/10 border-b-white/20 bg-black/40 px-1.5 py-0.5 text-xs font-bold text-white">
              {{ cap }}
            </kbd>
          </template>
          from anywhere, even mid-game.
        </p>
      </div>
    </div>
  </section>
</template>

<style scoped>
.grid-enter-active,
.grid-leave-active {
  transition:
    opacity 220ms ease,
    transform 260ms cubic-bezier(0.22, 1, 0.36, 1);
}
.grid-enter-from,
.grid-leave-to {
  opacity: 0;
  transform: scale(0.96);
}
.grid-move {
  transition: transform 300ms cubic-bezier(0.22, 1, 0.36, 1);
}
</style>
