<script setup lang="ts">
import { computed, onMounted, onUnmounted, ref } from 'vue'
import { useRouter } from 'vue-router'
import AppIcon from './icons/AppIcon.vue'
import UserAvatar from './UserAvatar.vue'
import AddFriendDialog from './AddFriendDialog.vue'
import { useFriends } from '@/composables/useFriends'
import { useFriendStatus, panelOpen as open, pretend, showPretendFriends, PANEL_WIDTH } from '@/composables/useFriendStatus'
import { useFriendRequests } from '@/composables/useFriendRequests'
import { useContextMenu } from '@/composables/useContextMenu'
import { useNotch } from '@/composables/useNotch'

/**
 * Who's about, along the right-hand edge. Collapsed it's a strip of faces; opened it says what
 * everyone is playing and gets you to their clips.
 */
const router = useRouter()
const { friends, remove } = useFriends()
const { status, checking, refresh, watch } = useFriendStatus()
const { open: openMenu } = useContextMenu()
const { notify } = useNotch()

const adding = ref(false)
let stopWatching: (() => void) | undefined
let collecting: number | undefined

/** Knocks waiting on an answer, in both directions. */
const requests = useFriendRequests()
const busyWith = ref('')

async function answer(id: string, yes: boolean) {
  busyWith.value = id
  try {
    await (yes ? requests.accept(id) : requests.decline(id))
    if (yes) await refresh()
  } catch (e) {
    notify({ title: "That didn't work", detail: String(e), tone: 'bad' })
  } finally {
    busyWith.value = ''
  }
}

/** Dev builds only: a panel full of made-up people, for seeing how it looks. */
const dev = import.meta.env.DEV
const showingPretend = ref(false)

function togglePretend() {
  showingPretend.value = !showingPretend.value
  showPretendFriends(showingPretend.value)
}

/** Online first, then whoever is in a game, then the rest by name. */
const ordered = computed(() =>
  [...friends.value, ...pretend.value].sort((a, b) => {
    const mine = status.value[a.id]
    const theirs = status.value[b.id]
    const rank = (s?: { state: string; playing?: string | null }) => (s?.state !== 'online' ? 2 : s.playing ? 0 : 1)
    return rank(mine) - rank(theirs) || a.name.localeCompare(b.name)
  }),
)

const onlineCount = computed(() => ordered.value.filter((f) => status.value[f.id]?.state === 'online').length)

function says(id: string) {
  const now = status.value[id]
  if (!now || now.state === 'unknown') return 'Checking…'
  if (now.state === 'unauthorized') return 'Their link was reset'
  if (now.state === 'offline') return 'Offline'
  if (now.recording && now.playing) return `Recording ${now.playing}`
  if (now.playing) return `Playing ${now.playing}`
  return now.recording ? 'Recording' : 'Online'
}

function dot(id: string) {
  const now = status.value[id]
  if (now?.state !== 'online') return 'bg-stone-600'
  return now.recording ? 'bg-rec' : 'bg-go'
}

/** Their clips, in the Feed, with everyone else's set aside. */
function browse(id: string) {
  router.push({ name: 'feed', query: { friend: id } })
}

function menu(event: MouseEvent, id: string, name: string) {
  openMenu(event, [
    { label: 'Browse their clips', icon: 'feed', action: () => browse(id) },
    { label: 'Check again', icon: 'refresh', action: () => refresh() },
    {
      label: `Remove ${name}`,
      icon: 'trash',
      danger: true,
      apart: true,
      action: () => remove(id).then(() => notify({ title: `${name} removed`, icon: 'check' })),
    },
  ])
}

function onKey(event: KeyboardEvent) {
  if (event.key === 'Escape' && open.value && !adding.value) open.value = false
}

onMounted(() => {
  stopWatching = watch()
  requests.watch()
  requests.loadHandle()
  // Whoever we've knocked on may have said yes while we weren't looking.
  const collectAnswers = async () => {
    if (await requests.collect()) await refresh()
  }
  collectAnswers()
  collecting = window.setInterval(collectAnswers, 45_000)
  window.addEventListener('keydown', onKey)
})
onUnmounted(() => {
  stopWatching?.()
  clearInterval(collecting)
  window.removeEventListener('keydown', onKey)
})
</script>

<template>
  <!-- Sits over the page rather than squeezing it, so nothing reflows when it opens. -->
  <aside
    class="pointer-events-none fixed top-16 right-0 bottom-0 z-40 flex transition-transform duration-[260ms] ease-[cubic-bezier(0.22,1,0.36,1)] lg:top-[72px]"
    :style="{ transform: open ? 'translateX(0)' : `translateX(${PANEL_WIDTH})` }"
    :aria-label="`Friends, ${onlineCount} online`"
  >
    <div
      class="pointer-events-auto flex flex-col border-l border-white/[0.08] bg-[rgb(var(--surface-rgb))]/95 backdrop-blur-xl"
      :style="{ width: PANEL_WIDTH }"
      :inert="!open"
      :aria-hidden="!open"
    >
        <header class="flex items-center gap-2 border-b border-white/[0.05] px-4 py-3">
        <AppIcon name="users" :size="15" class="text-[rgb(var(--accent-tint-rgb))]" />
        <h2 class="flex-1 text-sm font-black">
          Friends
          <span class="ml-1 text-[11px] font-bold text-stone-500">{{ onlineCount }} of {{ ordered.length }} on</span>
        </h2>
        <button
          type="button"
          class="grid size-8 place-items-center rounded-xl text-stone-400 transition hover:bg-white/10 hover:text-white"
          :class="checking ? 'animate-spin' : ''"
          title="Check again"
          aria-label="Check again"
          @click="refresh"
        >
          <AppIcon name="refresh" :size="14" />
        </button>
        <button
          type="button"
          class="grid size-8 place-items-center rounded-xl text-stone-400 transition hover:bg-white/10 hover:text-white"
          title="Close (Esc)"
          aria-label="Close friends"
          @click="open = false"
        >
          <AppIcon name="close" :size="14" />
        </button>
      </header>

      <div class="min-h-0 flex-1 overflow-y-auto px-2 py-2">
        <!-- People asking to be friends. Nothing happens to them until somebody says so. -->
        <section v-if="requests.waiting.value.length" class="mb-2">
          <p class="px-2 pb-1 text-[10px] font-black tracking-[0.14em] text-[rgb(var(--accent-tint-rgb))] uppercase">
            Wants to be friends
          </p>
          <div
            v-for="ask in requests.waiting.value"
            :key="ask.id"
            class="mb-1 flex items-center gap-2.5 rounded-2xl bg-white/[0.04] px-2 py-2"
          >
            <UserAvatar :name="ask.name || ask.handle" :size="30" />
            <span class="min-w-0 flex-1">
              <span class="block truncate text-[13px] font-bold">{{ ask.name || ask.handle }}</span>
              <span class="block truncate text-[11px] text-stone-500">{{ ask.handle }}</span>
            </span>
            <button
              type="button"
              class="gr-fill-soft h-7 rounded-lg px-2.5 text-[11px] font-bold"
              :disabled="busyWith === ask.id"
              @click="answer(ask.id, true)"
            >
              Accept
            </button>
            <button
              type="button"
              class="grid size-7 place-items-center rounded-lg text-stone-500 transition hover:bg-white/10 hover:text-white"
              :title="`Turn down ${ask.handle}`"
              :aria-label="`Turn down ${ask.handle}`"
              :disabled="busyWith === ask.id"
              @click="answer(ask.id, false)"
            >
              <AppIcon name="close" :size="13" />
            </button>
          </div>
        </section>

        <!-- Ones we've sent, so it's clear they're in flight rather than forgotten. -->
        <section v-if="requests.sent.value.length" class="mb-2">
          <p class="px-2 pb-1 text-[10px] font-black tracking-[0.14em] text-stone-600 uppercase">Waiting on them</p>
          <div v-for="out in requests.sent.value" :key="out.id" class="flex items-center gap-2.5 px-2 py-1.5">
            <UserAvatar :name="out.handle" :size="26" class="opacity-50" />
            <span class="min-w-0 flex-1 truncate text-[12px] text-stone-500">{{ out.handle }}</span>
            <span class="text-[10px] text-stone-600">Asked</span>
          </div>
        </section>
        <p v-if="!ordered.length" class="px-2 py-6 text-center text-xs leading-5 text-stone-500">
          Nobody yet. Add a friend and their clips show up in your Feed, streamed from their PC.
        </p>

        <button
          v-for="friend in ordered"
          :key="friend.id"
          type="button"
          class="group flex w-full items-center gap-3 rounded-2xl px-2 py-2 text-left transition hover:bg-white/[0.06]"
          @click="browse(friend.id)"
          @contextmenu="menu($event, friend.id, status[friend.id]?.name ?? friend.name)"
        >
          <span class="relative shrink-0">
            <UserAvatar :name="status[friend.id]?.name ?? friend.name" :size="34" />
            <span
              class="absolute -right-0.5 -bottom-0.5 size-3 rounded-full border-2 border-[rgb(var(--surface-rgb))]"
              :class="dot(friend.id)"
            />
          </span>
          <span class="min-w-0 flex-1">
            <span class="block truncate text-[13px] font-bold">{{ status[friend.id]?.name ?? friend.name }}</span>
            <span
              class="block truncate text-[11px]"
              :class="status[friend.id]?.state === 'online' ? 'text-stone-400' : 'text-stone-600'"
            >
              {{ says(friend.id) }}
            </span>
          </span>
          <AppIcon name="back" :size="12" class="shrink-0 rotate-180 text-stone-600 transition group-hover:text-stone-300" />
        </button>
      </div>

      <footer class="border-t border-white/[0.05] p-3">
        <div v-if="requests.myHandle.value" class="mb-2 flex items-center gap-2 rounded-xl bg-white/[0.04] px-2.5 py-1.5">
          <span class="text-[10px] text-stone-500">You're</span>
          <span class="flex-1 truncate text-[12px] font-bold">{{ requests.myHandle.value }}</span>
        </div>
        <button type="button" class="gr-fill-soft gr-shine h-9 w-full rounded-xl text-xs font-bold" @click="adding = true">
          <AppIcon name="plus" :size="13" class="mr-1 inline" />
          Add a friend
        </button>
        <!-- Dev builds only, for looking at the panel with something in it. -->
        <button
          v-if="dev"
          type="button"
          class="mt-2 h-7 w-full rounded-lg text-[11px] font-bold text-stone-500 transition hover:bg-white/5 hover:text-stone-300"
          @click="togglePretend"
        >
          {{ showingPretend ? 'Hide' : 'Show' }} test friends
        </button>
      </footer>
    </div>
  </aside>

  <AddFriendDialog v-if="adding" @close="adding = false" @added="refresh" />
</template>

<style scoped>
/* Someone who asked Windows for less movement gets the panel without the slide. */
@media (prefers-reduced-motion: reduce) {
  aside {
    transition: none;
  }
}
</style>
