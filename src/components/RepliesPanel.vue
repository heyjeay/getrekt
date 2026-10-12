<script setup lang="ts">
import { nextTick, onMounted, ref, watch } from 'vue'
import AppIcon from './icons/AppIcon.vue'
import ChatMessage from './ChatMessage.vue'
import UserAvatar from './UserAvatar.vue'
import { useSocial } from '@/composables/useSocial'
import type { HostRef } from '@/p2p/host'

// `host` is the PC that owns the clip: this one for your own clips, a friend's for theirs.
const props = defineProps<{ clipId: string; host: HostRef | null }>()

const { replies, participants, typing, state, loaded, error, send, notifyTyping } = useSocial(props.host, props.clipId)

const tabs = ['replies', 'participants'] as const
const tab = ref<(typeof tabs)[number]>('replies')
const draft = ref('')
const list = ref<HTMLElement>()

async function scrollToEnd() {
  await nextTick()
  list.value?.scrollTo({ top: list.value.scrollHeight, behavior: 'smooth' })
}

async function submit() {
  const text = draft.value
  if (!text.trim()) return
  draft.value = ''
  await send(text)
}

watch(() => [replies.value.length, typing.value], scrollToEnd)
watch(tab, (t) => t === 'replies' && scrollToEnd())

onMounted(scrollToEnd)
</script>

<template>
  <aside class="gr-surface flex h-full flex-col rounded-3xl p-5">
    <!-- Same sliding-pill switch as the header tabs. -->
    <div role="tablist" class="relative grid grid-cols-2 rounded-2xl border border-white/[0.06] bg-black/25 p-1.5">
      <span
        class="gr-fill-soft pointer-events-none absolute inset-y-1.5 left-1.5 w-[calc(50%-6px)] rounded-xl transition-transform duration-[420ms] ease-[cubic-bezier(0.34,1.35,0.38,1)]"
        :class="{ 'translate-x-full': tab === 'participants' }"
        aria-hidden="true"
      />
      <button
        v-for="t in tabs"
        :key="t"
        type="button"
        role="tab"
        :aria-selected="tab === t"
        class="relative z-10 flex h-10 items-center justify-center gap-2 rounded-xl text-sm font-bold transition-colors duration-300"
        :class="tab === t ? 'text-white' : 'text-stone-400 hover:text-white'"
        @click="tab = t"
      >
        <AppIcon :name="t === 'replies' ? 'comment' : 'users'" :size="15" :stroke="2.2" />
        {{ t === 'replies' ? 'Replies' : 'Participants' }}
        <span
          class="min-w-5 rounded-full px-1.5 py-px text-[10px] leading-4 font-black"
          :class="tab === t ? 'bg-black/30 text-white' : 'bg-white/[0.06] text-stone-400'"
        >
          {{ t === 'replies' ? replies.length : participants.length }}
        </span>
      </button>
    </div>

    <div class="my-5 flex items-center gap-3">
      <span class="h-px flex-1 bg-white/[0.07]" />
      <span class="gr-label flex items-center gap-1.5">
        <span
          class="size-1.5 rounded-full"
          :class="state === 'open' ? 'bg-done' : state === 'connecting' ? 'animate-pulse bg-paused' : 'bg-stone-600'"
        />
        {{ state === 'open' ? 'Live' : state === 'connecting' ? 'Connecting' : 'Offline' }}
      </span>
      <span class="h-px flex-1 bg-white/[0.07]" />
    </div>

    <div v-if="tab === 'replies'" ref="list" class="scroll-fade -mr-3 flex min-h-0 flex-1 flex-col gap-5 overflow-y-auto pr-3 pb-2">
      <ChatMessage v-for="reply in replies" :key="reply.id" :reply="reply" />
      <div v-if="!replies.length && (state === 'offline' || error)" class="m-auto max-w-[240px] text-center">
        <div class="gr-fill-muted mx-auto mb-3 grid size-12 place-items-center rounded-2xl text-stone-400">
          <AppIcon name="close" :size="20" />
        </div>
        <p class="text-sm font-bold">{{ error ? "Can't open replies" : 'Their PC is offline' }}</p>
        <p class="text-xs text-stone-500">{{ error ?? 'Replies live on the PC that shared this clip. Retrying…' }}</p>
      </div>
      <div v-else-if="!replies.length && loaded" class="m-auto text-center">
        <div class="gr-fill-muted mx-auto mb-3 grid size-12 place-items-center rounded-2xl text-[rgb(var(--accent-tint-rgb))]">
          <AppIcon name="comment" :size="20" />
        </div>
        <p class="text-sm font-bold">No replies yet</p>
        <p class="text-xs text-stone-500">Start the conversation.</p>
      </div>
    </div>

    <ul v-else class="-mr-3 flex min-h-0 flex-1 flex-col gap-2 overflow-y-auto pr-3">
      <li v-if="!participants.length" class="m-auto text-center text-sm text-stone-500">
        {{ state === 'open' ? 'Nobody else is watching right now.' : 'Not connected.' }}
      </li>
      <li v-for="p in participants" :key="p.clientId" class="gr-card flex items-center gap-3 rounded-2xl p-3">
        <div class="relative">
          <UserAvatar :name="p.name" :size="40" />
          <span class="absolute -right-0.5 -bottom-0.5 size-3 rounded-full bg-done ring-[3px] ring-[rgb(var(--surface-2-rgb))]" />
        </div>
        <div class="min-w-0 flex-1">
          <p class="truncate text-sm font-bold">{{ p.name }}</p>
          <p class="text-[11px] text-stone-500">Watching now</p>
        </div>
        <span
          v-if="p.isHost"
          class="rounded-full bg-[rgb(var(--accent-rgb)/0.15)] px-2 py-0.5 text-[10px] font-black tracking-wider text-[rgb(var(--accent-tint-rgb))] uppercase"
        >
          Creator
        </span>
      </li>
    </ul>

    <div class="flex h-7 items-center gap-2.5 pl-1 text-xs text-stone-400" aria-live="polite">
      <Transition name="typing">
        <span v-if="typing" class="flex items-center gap-2.5">
          <span class="flex items-center gap-[3px] rounded-full bg-white/[0.06] px-2 py-1.5">
            <span
              v-for="i in 3"
              :key="i"
              class="typing-dot size-1 rounded-full bg-[rgb(var(--accent-tint-rgb))]"
              :style="{ animationDelay: `${i * 120}ms` }"
            />
          </span>
          <span><span class="font-bold text-stone-300">{{ typing }}</span> is typing…</span>
        </span>
      </Transition>
    </div>

    <form
      class="composer gr-fill-muted mt-2 flex h-14 items-center gap-1 rounded-2xl pr-2 pl-1.5 transition-colors"
      @submit.prevent="submit"
    >
      <button
        type="button"
        title="Attach image"
        class="grid size-10 shrink-0 place-items-center rounded-xl text-stone-400 transition hover:bg-white/[0.06] hover:text-white"
      >
        <AppIcon name="image" :size="19" :stroke="1.8" />
      </button>
      <input
        v-model="draft"
        type="text"
        maxlength="500"
        :placeholder="state === 'open' ? 'Write a reply…' : 'Waiting for their PC…'"
        :disabled="state !== 'open'"
        aria-label="Write a reply"
        class="min-w-0 flex-1 bg-transparent px-1 text-sm outline-none placeholder:text-stone-500 disabled:cursor-not-allowed"
        @input="notifyTyping"
      />
      <button
        type="submit"
        title="Send"
        :disabled="!draft.trim() || state !== 'open'"
        class="grid size-10 shrink-0 place-items-center rounded-xl transition-all active:scale-90 disabled:opacity-40"
        :class="draft.trim() ? 'gr-fill-soft gr-shine text-white' : 'bg-white/[0.04] text-stone-500'"
      >
        <AppIcon name="send" :size="17" filled :stroke="1.5" />
      </button>
    </form>
  </aside>
</template>

<style scoped>
.composer:focus-within {
  border-color: rgb(var(--accent-rgb) / 0.4);
}

/* Messages dissolve under the tabs instead of being cut off by a hard edge. */
.scroll-fade {
  mask-image: linear-gradient(to bottom, transparent 0, black 16px, black calc(100% - 8px), transparent 100%);
}

.typing-dot {
  animation: bounce 900ms ease-in-out infinite;
}
@keyframes bounce {
  30% {
    transform: translateY(-3px);
  }
  60% {
    transform: none;
  }
}

.typing-enter-active,
.typing-leave-active {
  transition:
    opacity 180ms ease,
    transform 180ms ease;
}
.typing-enter-from,
.typing-leave-to {
  opacity: 0;
  transform: translateY(4px);
}

@media (prefers-reduced-motion: reduce) {
  .typing-dot {
    animation: none;
  }
}
</style>
