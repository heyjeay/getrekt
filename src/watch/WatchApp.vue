<script setup lang="ts">
import { onMounted, ref } from 'vue'
import appIcon from '@/assets/brand/app-icon.png'
import AppIcon from '@/components/icons/AppIcon.vue'
import UserAvatar from '@/components/UserAvatar.vue'
import { useWatchHost } from './useWatchHost'

const { info, identity, problem, loading, load, rename } = useWatchHost()

const editing = ref(false)
const draft = ref('')

function startRename() {
  draft.value = identity.value.name
  editing.value = true
}

function finishRename() {
  rename(draft.value)
  editing.value = false
}

const problems = {
  'missing-key': { title: 'This link is incomplete', detail: 'Ask your friend to copy their invite link from GetRekt again.' },
  unauthorized: { title: 'This link was reset', detail: 'Your friend reset their invite link. Ask them for the new one.' },
  offline: { title: 'Their PC is offline', detail: 'Clips stream straight from their computer, so GetRekt needs to be running.' },
  'bad-response': { title: 'Something went wrong', detail: 'Their PC answered, but not the way GetRekt expected. Try again.' },
}

onMounted(load)
</script>

<template>
  <div class="relative flex min-h-full flex-col">
    <div class="gr-flare gr-flare-1" aria-hidden="true" />
    <div class="gr-flare gr-flare-2" aria-hidden="true" />

    <header class="nav-grad sticky top-0 z-40 flex h-16 shrink-0 items-center gap-3 border-b border-white/[0.05] px-3 backdrop-blur-xl sm:px-6">
      <RouterLink to="/" class="flex items-center gap-2.5 rounded-xl active:scale-95">
        <img :src="appIcon" alt="" class="size-9 rounded-[12px]" />
        <span class="hidden text-lg font-black tracking-tight sm:block">GET<span class="wordmark-red">REKT</span></span>
      </RouterLink>

      <div v-if="info" class="flex min-w-0 flex-1 items-center justify-center gap-2 text-sm">
        <UserAvatar :name="info.name" :size="26" />
        <span class="truncate font-bold">{{ info.name }}'s clips</span>
      </div>
      <div v-else class="flex-1" />

      <div class="flex items-center gap-2">
        <form v-if="editing" class="flex items-center" @submit.prevent="finishRename">
          <input
            v-model="draft"
            maxlength="40"
            aria-label="Your name"
            class="gr-fill-muted h-9 w-36 rounded-xl px-3 text-xs font-bold outline-none"
            autofocus
            @blur="finishRename"
          />
        </form>
        <button
          v-else
          type="button"
          class="gr-fill-muted flex h-9 items-center gap-2 rounded-xl pr-3 pl-1.5 text-xs font-bold"
          title="Change the name shown on your replies"
          @click="startRename"
        >
          <UserAvatar :name="identity.name" :size="24" />
          <span class="hidden max-w-[120px] truncate sm:inline">{{ identity.name }}</span>
          <AppIcon name="sliders" :size="12" class="text-stone-500" />
        </button>
      </div>
    </header>

    <main class="relative z-10 flex min-h-0 flex-1 flex-col">
      <div v-if="problem" class="grid flex-1 place-items-center p-6 text-center">
        <div class="gr-surface max-w-sm rounded-3xl px-8 py-8">
          <div class="gr-fill-muted mx-auto mb-4 grid size-14 place-items-center rounded-2xl text-[rgb(var(--accent-tint-rgb))]">
            <AppIcon :name="problem === 'offline' ? 'monitor' : 'close'" :size="24" />
          </div>
          <h1 class="mb-2 text-xl font-black tracking-tight">{{ problems[problem].title }}</h1>
          <p class="mb-5 text-sm text-stone-400">{{ problems[problem].detail }}</p>
          <button
            v-if="problem !== 'missing-key'"
            type="button"
            class="gr-fill-soft gr-shine inline-flex items-center gap-2 rounded-xl px-5 py-2.5 text-sm font-bold"
            @click="load"
          >
            <AppIcon name="refresh" :size="14" :class="{ 'animate-spin': loading }" />
            Try again
          </button>
        </div>
      </div>

      <RouterView v-else-if="info" v-slot="{ Component, route }">
        <Transition name="page" mode="out-in">
          <component :is="Component" :key="route.fullPath" />
        </Transition>
      </RouterView>

      <div v-else class="grid flex-1 place-items-center">
        <AppIcon name="refresh" :size="22" class="animate-spin text-stone-500" />
      </div>
    </main>

    <footer class="relative z-10 py-4 text-center text-[11px] text-stone-600">
      Streamed straight from {{ info?.name ?? 'their' }}'s PC with GetRekt. Nothing here is hosted online.
    </footer>
  </div>
</template>

<style scoped>
.nav-grad {
  background: linear-gradient(180deg, rgb(var(--surface-2-rgb) / 0.92) 0%, rgb(var(--surface-1-rgb) / 0.75) 100%);
}
</style>
