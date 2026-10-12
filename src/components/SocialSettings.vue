<script setup lang="ts">
import { computed, onMounted, ref } from 'vue'
import { invoke } from '@tauri-apps/api/core'
import { useVoice } from '@/composables/useVoice'
import SelectMenu from './SelectMenu.vue'
import VoiceTraining from './VoiceTraining.vue'
import { useYouTube } from '@/composables/useYouTube'
import { useTikTok } from '@/composables/useTikTok'
import AccountRow from './AccountRow.vue'
import PlatformIcon from './icons/PlatformIcon.vue'
import { keycaps } from '@/composables/useSettings'
import AppIcon from './icons/AppIcon.vue'
import { useSettings } from '@/composables/useSettings'
import { useNotch } from '@/composables/useNotch'

const { settings, save } = useSettings()
const { notify } = useNotch()

/** The voice setup window. */
const teaching = ref(false)
const trainedOn = computed(() => {
  const at = settings.value.voiceProfile?.trainedAt
  return at ? new Date(at).toLocaleDateString(undefined, { day: 'numeric', month: 'short' }) : ''
})

async function forgetVoice() {
  await voice.resetProfile()
  notify({ title: 'Voice setup cleared', detail: 'Listening with the defaults again', icon: 'refresh' })
}

const adding = ref(false)
const url = ref('')
const name = ref('')
const checking = ref(false)
const error = ref('')

interface WebhookInfo {
  name: string
  channelId: string
  guildId: string | null
}

async function add() {
  error.value = ''
  const link = url.value.trim()
  if (settings.value.discordWebhooks.some((w) => w.url === link)) {
    error.value = 'That channel is already added.'
    return
  }
  checking.value = true
  try {
    // Checked with Discord first, so a typo is caught here rather than on the first post.
    const info = await invoke<WebhookInfo>('inspect_discord_webhook', { url: link })
    await save({ discordWebhooks: [...settings.value.discordWebhooks, { name: name.value.trim() || info.name, url: link }] })
    notify({ title: 'Discord channel added', detail: name.value.trim() || info.name, icon: 'check' })
    url.value = ''
    name.value = ''
    adding.value = false
  } catch (e) {
    error.value = String(e)
  } finally {
    checking.value = false
  }
}

async function remove(index: number) {
  const removed = settings.value.discordWebhooks[index]
  await save({
    discordWebhooks: settings.value.discordWebhooks.filter((_, i) => i !== index),
    voiceDestinations: settings.value.voiceDestinations.filter((url) => url !== removed?.url),
  })
}

// --- Accounts (sign in with the platform) ---------------------------------------------------

const youtube = useYouTube()
const tiktok = useTikTok()

/** Somewhere auto-post could send to, and how many are ticked. */
const hasDestinations = computed(
  () => settings.value.discordWebhooks.length > 0 || !!youtube.status.value?.connected || !!tiktok.status.value?.connected,
)
const destinationCount = computed(
  () =>
    settings.value.discordWebhooks.filter((w) => settings.value.voiceDestinations.includes(w.url)).length +
    (settings.value.autoPostYoutube && youtube.status.value?.connected ? 1 : 0) +
    (settings.value.autoPostTiktok && tiktok.status.value?.connected ? 1 : 0),
)

// --- Voice command ---------------------------------------------------------------------------

const voice = useVoice()
const voiceDownload = voice.downloading

interface AudioDevice {
  id: string
  name: string
  isDefault: boolean
  isVirtual: boolean
}

/** Microphones to choose from: Windows' default, then each one by name. */
const mics = ref<AudioDevice[]>([])
const micOptions = computed(() => [
  { value: '', label: 'Windows default', hint: mics.value.find((m) => m.isDefault)?.name },
  ...mics.value.map((m) => ({ value: m.id, label: m.name, hint: m.isVirtual ? 'Virtual' : undefined })),
])

async function loadMics() {
  mics.value = await invoke<AudioDevice[]>('list_audio_inputs').catch(() => [])
}

async function toggleDestination(url: string) {
  const list = settings.value.voiceDestinations
  await save({ voiceDestinations: list.includes(url) ? list.filter((u) => u !== url) : [...list, url] })
}

onMounted(() => {
  voice.load()
  loadMics()
  youtube.load()
  tiktok.load()
})
</script>

<template>
  <section class="gr-card rounded-3xl p-4 sm:p-6">
    <h2 class="section-title"><AppIcon name="send" :size="15" /> Social</h2>
    <p class="mb-3 text-xs text-stone-500">Where clips can be posted straight from GetRekt. Every clip also has a Share button with ready-made exports for TikTok, Shorts, Reels, YouTube and X.</p>

    <div class="flex items-center gap-3 py-2">
      <PlatformIcon id="discord" :size="36" />
      <div class="min-w-0 flex-1">
        <p class="text-[15px] font-semibold">Discord channels</p>
        <p class="text-[13px] text-stone-500">Posts go through the channel’s webhook: no bot, no sign-in.</p>
      </div>
      <button v-if="!adding" type="button" class="gr-fill-muted rounded-xl px-3 py-2 text-xs font-bold" @click="adding = true">Add</button>
    </div>

    <ul v-if="settings.discordWebhooks.length" class="mt-1 space-y-1.5">
      <li v-for="(w, i) in settings.discordWebhooks" :key="w.url" class="flex items-center gap-3 rounded-xl bg-white/[0.03] px-3 py-2">
        <span class="min-w-0 flex-1 truncate text-sm font-bold">{{ w.name }}</span>
        <button type="button" class="text-xs font-bold text-stone-400 hover:text-white" @click="remove(i)">Remove</button>
      </li>
    </ul>

    <form v-if="adding" class="mt-3 space-y-2 rounded-2xl border border-white/[0.06] bg-white/[0.02] p-3" @submit.prevent="add">
      <p class="text-[11px] leading-relaxed text-stone-400">
        In Discord: channel settings → Integrations → Webhooks → New Webhook → Copy Webhook URL. Anyone with the link can post
        in that channel, so keep it to yourself.
      </p>
      <input v-model="url" placeholder="https://discord.com/api/webhooks/…" class="field" autocomplete="off" spellcheck="false" />
      <input v-model="name" placeholder="Name it, e.g. #clips on Kudos (optional)" class="field" maxlength="60" />
      <p v-if="error" class="text-xs text-rose-300">{{ error }}</p>
      <div class="flex justify-end gap-2">
        <button type="button" class="rounded-xl px-3 py-2 text-xs font-bold text-stone-400 hover:text-white" @click="adding = false; error = ''">Cancel</button>
        <button type="submit" class="gr-fill-soft rounded-xl px-4 py-2 text-xs font-bold disabled:opacity-50" :disabled="checking || !url.trim()">
          {{ checking ? 'Checking…' : 'Add channel' }}
        </button>
      </div>
    </form>

    <!-- Accounts: each only in builds with GetRekt's client for that platform -->
    <AccountRow
      platform="youtube"
      title="YouTube"
      blurb="Post clips and Shorts straight to your channel. You sign in on Google’s own page."
      :connected-as="`Posting to ${youtube.status.value?.channel ?? 'your channel'}`"
      :account="youtube"
    />
    <AccountRow
      platform="tiktok"
      title="TikTok"
      blurb="Send clips to your TikTok drafts or post them directly. You sign in on TikTok’s own page."
      :connected-as="`Posting as ${tiktok.status.value?.name ?? 'your account'}`"
      :account="tiktok"
    />

    <!-- Voice command -->
    <div class="mt-4 border-t border-white/[0.05] pt-4">
      <div class="flex items-center gap-3">
        <span class="grid size-9 shrink-0 place-items-center rounded-xl bg-white/[0.06]"><AppIcon name="mic" :size="16" /></span>
        <div class="min-w-0 flex-1">
          <p class="text-[15px] font-semibold">Say “clip that”</p>
          <p class="text-[13px] text-stone-500">
            Reclips the moment hands-free. Your mic is only heard on this PC, and nothing happens unless it hears the phrase.
          </p>
        </div>
        <label class="relative inline-flex cursor-pointer items-center">
          <input
            type="checkbox"
            class="peer sr-only"
            :checked="settings.voiceClip"
            :disabled="voiceDownload !== null"
            @change="voice.setEnabled(!settings.voiceClip)"
          />
          <span class="h-6 w-11 rounded-full bg-white/10 transition peer-checked:bg-[rgb(var(--accent-rgb))]" />
          <span class="absolute left-0.5 size-5 rounded-full bg-white transition peer-checked:translate-x-5" />
        </label>
      </div>

      <p v-if="voiceDownload !== null" class="mt-2 text-xs text-stone-400">Getting the voice model · {{ voiceDownload }}%</p>
      <p v-if="voice.error.value || voice.status.value?.error" class="mt-2 text-xs text-rose-300">{{ voice.error.value || voice.status.value?.error }}</p>

      <div v-if="settings.voiceClip" class="mt-3 rounded-2xl bg-white/[0.02] p-3">
        <div class="flex flex-wrap items-center gap-3">
          <div class="min-w-0 flex-1">
            <p class="text-xs font-bold">Listen on</p>
            <p class="text-[11px] text-stone-500">Pick your headset or mic if the default is a virtual device like SteelSeries Sonar or Voicemeeter.</p>
          </div>
          <SelectMenu
            class="w-full sm:w-64"
            label="Microphone for the voice command"
            :model-value="settings.voiceMic ?? ''"
            :options="micOptions"
            @update:model-value="save({ voiceMic: $event || null })"
          />
        </div>

        <div class="mt-3 flex flex-wrap items-center gap-3 border-t border-white/[0.05] pt-3">
          <div class="min-w-0 flex-1">
            <p class="text-xs font-bold">Teach it your voice</p>
            <p v-if="settings.voiceProfile" class="text-[11px] text-stone-500">
              Set up {{ trainedOn
              }}{{ settings.voiceProfile.phrases.length ? ` · also hears ${settings.voiceProfile.phrases.map((p) => `“${p}”`).join(', ')}` : '' }}.
              Redo it after changing mic.
            </p>
            <p v-else class="text-[11px] text-stone-500">
              Missing you when you’re away from the mic? Say “clip that” from a few distances and it learns how you sound.
            </p>
          </div>
          <button
            v-if="settings.voiceProfile"
            type="button"
            class="text-[11px] font-bold text-stone-500 transition hover:text-white"
            @click="forgetVoice"
          >
            Reset
          </button>
          <button type="button" class="gr-fill-soft gr-shine h-9 rounded-xl px-4 text-xs font-bold transition active:scale-95" @click="teaching = true">
            {{ settings.voiceProfile ? 'Redo' : 'Set up' }}
          </button>
        </div>
      </div>
      <VoiceTraining v-if="teaching" @close="teaching = false" />
      <p v-if="settings.voiceClip && voice.status.value?.listening" class="mt-2 flex items-center gap-2 text-[11px] text-stone-400">
        <span class="size-1.5 rounded-full bg-[#3ddc84]" />
        Listening{{ voice.status.value.lastHeard ? ` · last heard “${voice.status.value.lastHeard}”` : '' }}
        <template v-if="!settings.autoPost"> · it Reclips; turn on Auto-post below to post too</template>
      </p>
    </div>

    <!-- Auto-post -->
    <div class="mt-4 border-t border-white/[0.05] pt-4">
      <div class="flex items-center gap-3">
        <span class="grid size-9 shrink-0 place-items-center rounded-xl bg-white/[0.06]"><AppIcon name="send" :size="16" /></span>
        <div class="min-w-0 flex-1">
          <p class="text-[15px] font-semibold">Auto-post Reclips</p>
          <p class="text-[13px] text-stone-500">
            Every Reclip ({{ keycaps(settings.hotkeys.replay).join('+') }} or “clip that”) posts itself after a 5-second countdown on
            the island. Press {{ keycaps(settings.hotkeys.replay).join('+') }} again to cancel.
          </p>
        </div>
        <label class="relative inline-flex cursor-pointer items-center">
          <input type="checkbox" class="peer sr-only" :checked="settings.autoPost" @change="save({ autoPost: !settings.autoPost })" />
          <span class="h-6 w-11 rounded-full bg-white/10 transition peer-checked:bg-[rgb(var(--accent-rgb))]" />
          <span class="absolute left-0.5 size-5 rounded-full bg-white transition peer-checked:translate-x-5" />
        </label>
      </div>

      <div v-if="settings.autoPost" class="mt-3 space-y-2 rounded-2xl bg-white/[0.02] p-3">
        <p class="text-xs font-bold">Post to</p>
        <label v-for="w in settings.discordWebhooks" :key="w.url" class="flex items-center gap-2 text-sm">
          <input
            type="checkbox"
            class="size-4 accent-[rgb(var(--accent-tint-rgb))]"
            :checked="settings.voiceDestinations.includes(w.url)"
            @change="toggleDestination(w.url)"
          />
          <PlatformIcon id="discord" :size="18" /> {{ w.name }}
        </label>
        <label v-if="youtube.status.value?.connected" class="flex items-center gap-2 text-sm">
          <input
            type="checkbox"
            class="size-4 accent-[rgb(var(--accent-tint-rgb))]"
            :checked="settings.autoPostYoutube"
            @change="save({ autoPostYoutube: !settings.autoPostYoutube })"
          />
          <PlatformIcon id="youtube" :size="18" /> YouTube <span class="text-stone-500">· as a Short, public</span>
        </label>
        <label v-if="tiktok.status.value?.connected" class="flex items-center gap-2 text-sm">
          <input
            type="checkbox"
            class="size-4 accent-[rgb(var(--accent-tint-rgb))]"
            :checked="settings.autoPostTiktok"
            @change="save({ autoPostTiktok: !settings.autoPostTiktok })"
          />
          <PlatformIcon id="tiktok" :size="18" /> TikTok <span class="text-stone-500">· to your drafts, finish in the app</span>
        </label>
        <p v-if="!hasDestinations" class="text-[11px] text-amber-300/90">
          Nothing to post to yet: add a Discord channel or connect YouTube or TikTok above. Until then Reclips are just saved.
        </p>
        <p v-else-if="!destinationCount" class="text-[11px] text-amber-300/90">Tick at least one place to post to.</p>
      </div>
    </div>

  </section>
</template>

<style scoped>
@reference '../style.css';

.section-title {
  @apply mb-2 flex items-center gap-2 text-sm font-black tracking-wide text-[rgb(var(--accent-tint-rgb))] uppercase;
}
.field {
  @apply w-full rounded-xl border border-white/[0.08] bg-black/30 px-3 py-2 text-sm outline-none focus:border-white/20;
}
</style>
