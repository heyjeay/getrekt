<script setup lang="ts">
import { ref, type Ref } from 'vue'
import PlatformIcon from './icons/PlatformIcon.vue'
import { useNotch } from '@/composables/useNotch'
import type { PlatformId } from '@/social/presets'

/** A sign-in-with-the-platform account (YouTube, TikTok): connect, disconnect, and help when the browser misbehaves. */
export interface ConnectableAccount {
  status: Ref<{ available: boolean; connected: boolean } | null>
  connecting: Ref<boolean>
  signInUrl: Ref<string | null>
  connect: () => Promise<void>
  cancel: () => Promise<unknown>
  disconnect: () => Promise<void>
}

const props = defineProps<{
  platform: PlatformId
  title: string
  /** Shown when not connected. */
  blurb: string
  /** Shown when connected, e.g. "Posting to Jeay". */
  connectedAs: string
  account: ConnectableAccount
}>()

const { notify } = useNotch()
const error = ref('')

async function connect() {
  error.value = ''
  try {
    await props.account.connect()
    notify({ title: `${props.title} connected`, detail: props.connectedAs, icon: 'check' })
  } catch (e) {
    if (String(e) !== 'Sign-in cancelled') error.value = String(e)
  }
}

async function disconnect() {
  error.value = ''
  try {
    await props.account.disconnect()
  } catch (e) {
    error.value = String(e)
  }
}

async function copyLink() {
  const url = props.account.signInUrl.value
  if (!url) return
  await navigator.clipboard.writeText(url)
  notify({ title: 'Sign-in link copied', detail: 'Paste it into Chrome or Edge', icon: 'check' }, 2500)
}
</script>

<template>
  <div v-if="account.status.value?.available" class="mt-4 border-t border-white/[0.05] pt-4">
    <div class="flex items-center gap-3">
      <PlatformIcon :id="platform" :size="36" />
      <div class="min-w-0 flex-1">
        <p class="text-[15px] font-semibold">{{ title }}</p>
        <p class="truncate text-[13px] text-stone-500">
          <template v-if="account.status.value.connected">{{ connectedAs }}</template>
          <template v-else-if="account.connecting.value">Finish signing in in your browser…</template>
          <template v-else>{{ blurb }}</template>
        </p>
      </div>
      <button v-if="account.status.value.connected" type="button" class="text-xs font-bold text-stone-400 hover:text-white" @click="disconnect">
        Disconnect
      </button>
      <button
        v-else
        type="button"
        class="gr-fill-muted rounded-xl px-3 py-2 text-xs font-bold disabled:opacity-50"
        :disabled="account.connecting.value"
        @click="connect"
      >
        {{ account.connecting.value ? 'Waiting…' : 'Connect' }}
      </button>
    </div>
    <!-- Some browsers (strict blockers) show the account picker as a blank page. -->
    <div v-if="account.connecting.value" class="mt-2 flex flex-wrap items-center gap-x-3 gap-y-1 text-xs text-stone-400">
      <span>Blank page in your browser?</span>
      <button type="button" class="font-bold text-[rgb(var(--accent-tint-rgb))] disabled:opacity-50" :disabled="!account.signInUrl.value" @click="copyLink">
        Copy sign-in link
      </button>
      <span class="text-stone-600">and open it in Chrome or Edge ·</span>
      <button type="button" class="font-bold text-stone-400 hover:text-white" @click="account.cancel()">Cancel</button>
    </div>
    <p v-if="error" class="mt-2 text-xs text-rose-300">{{ error }}</p>
  </div>
</template>
