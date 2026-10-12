<script setup lang="ts">
import { computed } from 'vue'
import { useRouter } from 'vue-router'
import ClipCard from '@/components/ClipCard.vue'
import AppIcon from '@/components/icons/AppIcon.vue'
import { clipThumbUrl } from '@/p2p/host'
import { useWatchHost } from '../useWatchHost'

const router = useRouter()
const { host, info } = useWatchHost()

const clips = computed(() => [...(info.value?.clips ?? [])].sort((a, b) => b.createdAt - a.createdAt))
</script>

<template>
  <section class="mx-auto w-full max-w-6xl px-3 py-5 sm:px-6 sm:py-8">
    <header class="mb-5 px-1">
      <p class="gr-label mb-1">Shared clips</p>
      <h1 class="text-2xl font-black tracking-tight sm:text-3xl">{{ info?.name }}'s clips</h1>
    </header>

    <div v-if="clips.length" class="grid grid-cols-[repeat(auto-fill,minmax(min(100%,270px),1fr))] gap-3 sm:gap-5">
      <ClipCard
        v-for="clip in clips"
        :key="clip.id"
        :clip="clip"
        :thumb-url="clipThumbUrl(host, clip.id)"
        :actions="false"
        @open="router.push({ name: 'clip', params: { id: clip.id } })"
      />
    </div>

    <div v-else class="gr-surface mx-auto mt-10 max-w-sm rounded-3xl px-8 py-8 text-center">
      <div class="gr-fill-muted mx-auto mb-4 grid size-14 place-items-center rounded-2xl text-[rgb(var(--accent-tint-rgb))]">
        <AppIcon name="clips" :size="24" />
      </div>
      <h2 class="mb-1 text-lg font-black">Nothing posted yet</h2>
      <p class="text-sm text-stone-400">{{ info?.name }} hasn't posted any clips. Check back later.</p>
    </div>
  </section>
</template>
