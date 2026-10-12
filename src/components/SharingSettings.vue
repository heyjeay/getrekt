<script setup lang="ts">
import { computed, onUnmounted, ref } from 'vue'
import AppIcon from './icons/AppIcon.vue'
import ToggleSwitch from './ToggleSwitch.vue'
import UserAvatar from './UserAvatar.vue'
import AddFriendDialog from './AddFriendDialog.vue'
import { useSharing } from '@/composables/useSharing'
import { useSettings } from '@/composables/useSettings'
import { useFriends } from '@/composables/useFriends'
import { useNotch } from '@/composables/useNotch'

const { status, publicInvite, lanInvite, bestInvite, setSharing, retry, resetKey } = useSharing()
const { settings, save } = useSettings()
const { friends, remove } = useFriends()
const { notify } = useNotch()

const name = ref(settings.value.displayName)
const busy = ref(false)
const copied = ref<string | null>(null)
const addingFriend = ref(false)
const confirmReset = ref(false)
let copiedTimer: number | undefined
let resetTimer: number | undefined

const upnp = computed(() => status.value?.upnp ?? { state: 'off' as const })
const tunnel = computed(() => status.value?.tunnel ?? { state: 'off' as const })

/** The whole reachability story in one line, with no networking words in it. */
const reach = computed(() => {
  if (publicInvite.value) {
    const durable = status.value?.durableUrl
      ? ' The link keeps working after you restart GetRekt, so you only have to send it once.'
      : ''
    return tunnel.value.state === 'open'
      ? {
          tone: 'good' as const,
          title: 'Anyone can watch this link',
          hint: `It comes in through a secure Cloudflare connection, so it works from anywhere, your own Wi-Fi included. Your clips still play from this PC.${durable}`,
        }
      : {
          tone: 'good' as const,
          title: 'Friends outside your home can watch this link',
          hint: `Your router lets them connect straight to this PC. Many routers won’t open it from your own Wi-Fi, so test it from your phone on mobile data.${durable}`,
        }
  }
  if (tunnel.value.state === 'fetching')
    return { tone: 'busy' as const, title: 'Getting your link ready', hint: 'Setting up the connection friends come in through. This happens once.' }
  if (tunnel.value.state === 'starting' || upnp.value.state === 'working')
    return { tone: 'busy' as const, title: 'Getting your link ready', hint: 'A few seconds. The link below already works for anyone in your house.' }
  return {
    tone: 'bad' as const,
    title: 'Only people on your Wi-Fi can watch',
    hint: settings.value.tunnelEnabled
      ? 'Couldn’t find a way in from outside your home network. Try again, or use the link below with someone on your Wi-Fi.'
      : 'Turn on “Reach friends anywhere” below and GetRekt will find a way around your router.',
  }
})

async function tryAgain() {
  busy.value = true
  try {
    await retry()
  } finally {
    busy.value = false
  }
}

async function toggle(enabled: boolean) {
  busy.value = true
  try {
    await setSharing(enabled)
  } catch (error) {
    notify({ title: "Couldn't change sharing", detail: String(error), tone: 'bad', icon: 'close' })
  } finally {
    busy.value = false
  }
}

async function setTunnel(enabled: boolean) {
  await save({ tunnelEnabled: enabled })
  await retry()
}

async function saveName() {
  const next = name.value.trim()
  if (!next || next === settings.value.displayName) {
    name.value = settings.value.displayName
    return
  }
  await save({ displayName: next })
}

async function copy(which: 'best' | 'lan', link: string | null) {
  if (!link) return
  await navigator.clipboard.writeText(link)
  copied.value = which
  clearTimeout(copiedTimer)
  copiedTimer = window.setTimeout(() => (copied.value = null), 1600)
}

// Two clicks, since every link already handed out stops working.
async function reset() {
  if (!confirmReset.value) {
    confirmReset.value = true
    resetTimer = window.setTimeout(() => (confirmReset.value = false), 3500)
    return
  }
  clearTimeout(resetTimer)
  confirmReset.value = false
  await resetKey()
  notify({ title: 'Invite link reset', detail: 'Old links no longer work', icon: 'refresh' })
}

onUnmounted(() => {
  clearTimeout(copiedTimer)
  clearTimeout(resetTimer)
})
</script>

<template>
  <section class="gr-card rounded-3xl p-4 sm:p-6">
    <h2 class="section-title"><AppIcon name="users" :size="15" /> Sharing</h2>
    <p class="mb-2 text-xs text-stone-500">
      Your PC is the server. Posted clips, replies and likes stream straight from here to friends. Nothing is uploaded anywhere.
    </p>

    <div class="row">
      <div class="row-text">
        <p class="row-title">Share posted clips from this PC</p>
        <p class="row-hint">Friends with your link can watch in GetRekt or any browser while GetRekt is running.</p>
      </div>
      <ToggleSwitch label="Share posted clips" :model-value="!!status?.sharing" :class="{ 'opacity-60': busy }" @update:model-value="toggle" />
    </div>

    <div class="row">
      <div class="row-text">
        <p class="row-title">Your name</p>
        <p class="row-hint">Shown on your replies and to friends who add you.</p>
      </div>
      <input
        v-model="name"
        maxlength="40"
        aria-label="Your name"
        class="gr-fill-muted h-10 w-full rounded-xl px-3 text-sm font-bold outline-none sm:w-56"
        @blur="saveName"
        @keydown.enter="($event.target as HTMLInputElement).blur()"
      />
    </div>

    <template v-if="status?.sharing">
      <!-- One link to hand out. Which route it takes is our problem, not the user's. -->
      <div class="mt-1 rounded-2xl bg-white/[0.03] p-4">
        <p class="flex items-center gap-2 text-sm font-bold">
          <span
            class="size-2 shrink-0 rounded-full"
            :class="{ 'bg-go': reach.tone === 'good', 'animate-pulse bg-paused': reach.tone === 'busy', 'bg-rose-400': reach.tone === 'bad' }"
          />
          {{ reach.title }}
        </p>
        <p class="mt-1 text-xs leading-5 text-stone-400">{{ reach.hint }}</p>

        <div class="mt-3 flex flex-col gap-2 sm:flex-row sm:items-center">
          <p class="min-w-0 flex-1 truncate rounded-xl bg-black/30 px-3 py-2.5 font-mono text-[11px] text-stone-400 select-text" :title="bestInvite ?? ''">
            {{ bestInvite ?? 'No network connection' }}
          </p>
          <button type="button" class="btn gr-fill-soft gr-shine shrink-0" :disabled="!bestInvite" @click="copy('best', bestInvite)">
            <AppIcon :name="copied === 'best' ? 'check' : 'upload'" :size="13" />
            {{ copied === 'best' ? 'Copied' : 'Copy invite link' }}
          </button>
          <button v-if="reach.tone === 'bad'" type="button" class="btn gr-fill-muted shrink-0" :disabled="busy" @click="tryAgain">
            <AppIcon name="refresh" :size="13" />
            Try again
          </button>
        </div>

        <p v-if="publicInvite && lanInvite" class="mt-2 truncate text-[11px] text-stone-500">
          On your own Wi-Fi this one is quicker:
          <button type="button" class="font-mono underline decoration-dotted hover:text-stone-300" @click="copy('lan', lanInvite)">
            {{ copied === 'lan' ? 'Copied' : lanInvite }}
          </button>
        </p>
      </div>

      <div class="row">
        <div class="row-text">
          <p class="row-title">Reach friends anywhere</p>
          <p class="row-hint">
            Links go through a secure Cloudflare connection and work from anywhere. Off: no Cloudflare, and friends outside your Wi-Fi can only
            watch if your router allows direct connections (UPnP).
          </p>
        </div>
        <ToggleSwitch label="Reach friends anywhere" :model-value="settings.tunnelEnabled" @update:model-value="setTunnel" />
      </div>

      <div class="row">
        <div class="row-text">
          <p class="row-title">Reset invite link</p>
          <p class="row-hint">Everyone you've shared a link with loses access until you send a new one.</p>
        </div>
        <button type="button" class="btn" :class="confirmReset ? 'bg-rose-500/90 text-white' : 'gr-fill-muted'" @click="reset">
          <AppIcon name="refresh" :size="13" />
          {{ confirmReset ? 'Click to confirm' : 'Reset link' }}
        </button>
      </div>

      <p v-if="status.error" role="alert" class="mt-2 rounded-xl bg-rose-500/10 px-4 py-2.5 text-sm text-rose-300">{{ status.error }}</p>
      <p class="mt-2 text-[11px] text-stone-500">
        Windows may ask to allow GetRekt through the firewall the first time. Treat the link like a password: anyone who has it can watch your
        posted clips.
      </p>
    </template>

    <!-- Friends -->
    <div class="mt-4 border-t border-white/[0.05] pt-4">
      <div class="mb-3 flex items-center justify-between">
        <p class="row-title">Friends</p>
        <button type="button" class="btn gr-fill-soft gr-shine" @click="addingFriend = true">
          <AppIcon name="plus" :size="13" :stroke="2.5" />
          Add friend
        </button>
      </div>
      <p v-if="!friends.length" class="text-xs text-stone-500">No friends yet. Ask for their invite link and paste it here.</p>
      <ul class="flex flex-col gap-2">
        <li v-for="friend in friends" :key="friend.id" class="flex items-center gap-3 rounded-2xl bg-white/[0.03] p-2.5">
          <UserAvatar :name="friend.name" :size="36" />
          <div class="min-w-0 flex-1">
            <p class="truncate text-sm font-bold">{{ friend.name }}</p>
            <p class="truncate font-mono text-[11px] text-stone-500">{{ friend.baseUrl }}</p>
          </div>
          <button
            type="button"
            :aria-label="`Remove ${friend.name}`"
            title="Remove"
            class="grid size-8 place-items-center rounded-xl text-stone-400 transition hover:bg-rose-500/15 hover:text-rose-300"
            @click="remove(friend.id)"
          >
            <AppIcon name="trash" :size="14" />
          </button>
        </li>
      </ul>
    </div>

    <AddFriendDialog v-if="addingFriend" @close="addingFriend = false" @added="(n) => notify({ title: `Added ${n}`, icon: 'users' })" />
  </section>
</template>

<style scoped>
@reference '../style.css';

.section-title {
  @apply mb-1 flex items-center gap-2 text-sm font-black tracking-wide text-[rgb(var(--accent-tint-rgb))] uppercase;
}
.row {
  @apply flex flex-col items-stretch gap-3 border-t border-white/[0.05] py-4 first-of-type:border-t-0 sm:flex-row sm:items-center sm:justify-between sm:gap-6;
}
.row > :deep(button[role='switch']) {
  @apply self-end sm:self-auto;
}
.row-text {
  @apply min-w-0 flex-1;
}
.row-title {
  @apply text-[15px] font-semibold;
}
.row-hint {
  @apply mt-0.5 text-xs text-stone-400;
}
.btn {
  @apply flex h-9 shrink-0 items-center justify-center gap-1.5 rounded-xl px-3.5 text-xs font-bold transition-all active:scale-95 disabled:opacity-40;
}
</style>
