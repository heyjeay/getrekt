<script setup lang="ts">
import { computed, onMounted, onUnmounted, ref, watch } from 'vue'
import { useRouter } from 'vue-router'
import { invoke } from '@tauri-apps/api/core'
import { listen, type UnlistenFn } from '@tauri-apps/api/event'
import AppIcon from './icons/AppIcon.vue'
import SelectMenu from './SelectMenu.vue'
import PlatformIcon from './icons/PlatformIcon.vue'
import { useYouTube, type YouTubePosted, type YouTubePrivacy } from '@/composables/useYouTube'
import { privacyLabels, useTikTok, type TikTokCreator, type TikTokPosted } from '@/composables/useTikTok'
import type { Recording } from '@/composables/useLibrary'
import { useSettings } from '@/composables/useSettings'
import { useNotch } from '@/composables/useNotch'
import { formatSize } from '@/composables/useStorage'
import { buildCues, defaultCaptionSettings, renderOverlays, type Transcript } from '@/editor/captions'
import {
  bitrateForLimit,
  finalTitle,
  makeCaption,
  makeTags,
  makeTitle,
  platforms,
  type Platform,
  type PlatformId,
  type ShareContext,
} from '@/social/presets'
import { log } from '@/config'

const props = defineProps<{ clip: Recording }>()
const emit = defineEmits<{ close: [] }>()
const router = useRouter()
const { settings } = useSettings()
const { notify } = useNotch()

const platformId = ref<PlatformId>('tiktok')
const platform = computed<Platform>(() => platforms.find((p) => p.id === platformId.value)!)
const transcript = ref<Transcript | null>(null)
const reasons = ref<string[]>([])
const ctx = computed<ShareContext>(() => ({ source: props.clip.source, reasons: reasons.value, transcript: transcript.value }))

const variant = ref(0)
const title = ref('')
const tags = ref<string[]>([])
const tagDraft = ref('')
const caption = ref('')
const burnCaptions = ref(true)
const webhook = ref(0)

const exporting = ref(false)
const progress = ref(0)
const exported = ref<{ platform: PlatformId; path: string; bytes: number; width: number; height: number } | null>(null)
const posting = ref(false)
let offProgress: UnlistenFn | undefined

// --- YouTube (Shorts and regular) ---
const youtube = useYouTube()
const isYouTube = computed(() => platformId.value === 'youtube' || platformId.value === 'shorts')
const canPostYouTube = computed(() => isYouTube.value && !!youtube.status.value?.connected)
const ytPrivacy = ref<YouTubePrivacy>('public')
const ytPrivacyOptions: { value: YouTubePrivacy; label: string }[] = [
  { value: 'public', label: 'Public' },
  { value: 'unlisted', label: 'Unlisted' },
  { value: 'private', label: 'Private' },
]
/** Upload progress 0-100 while sending to YouTube. */
const ytProgress = ref<number | null>(null)
const ytPosted = ref<YouTubePosted | null>(null)
let offYouTube: UnlistenFn | undefined

// --- TikTok: drafts (finish in the app) or Direct Post (TikTok's required posting screen) ---
const tiktok = useTikTok()
const canPostTikTok = computed(() => platformId.value === 'tiktok' && !!tiktok.status.value?.connected)
const ttMode = ref<'draft' | 'direct'>('draft')
const ttCreator = ref<TikTokCreator | null>(null)
const ttCreatorError = ref('')
// TikTok's guidelines: no preset privacy and every interaction off until the creator turns it on.
const ttPrivacy = ref('')
const ttComments = ref(false)
const ttDuet = ref(false)
const ttStitch = ref(false)
const ttDisclose = ref(false)
const ttOwnBrand = ref(false)
const ttBranded = ref(false)
const ttProgress = ref<number | null>(null)
const ttPosted = ref<TikTokPosted | null>(null)
let offTikTok: UnlistenFn | undefined

const ttPrivacyOptions = computed(() =>
  (ttCreator.value?.privacyOptions ?? []).map((value) => ({
    value,
    label: privacyLabels[value] ?? value,
    // Branded content can't be private.
    hint: ttBranded.value && value === 'SELF_ONLY' ? 'Not with branded content' : undefined,
  })),
)
const ttTooLong = computed(() => !!ttCreator.value?.maxDurationSec && props.clip.durationMs / 1000 > ttCreator.value.maxDurationSec)
/** Why "Post to TikTok" is disabled, if it is. */
const ttBlocked = computed(() => {
  if (ttMode.value === 'draft') return ''
  if (!ttCreator.value) return ttCreatorError.value || 'Loading your TikTok settings…'
  if (ttTooLong.value) return `Your account can post up to ${Math.floor(ttCreator.value.maxDurationSec / 60)} min.`
  if (!ttPrivacy.value) return 'Choose who can see this post.'
  if (ttDisclose.value && !ttOwnBrand.value && !ttBranded.value) return 'Say whether it promotes your brand or is branded content.'
  if (ttBranded.value && ttPrivacy.value === 'SELF_ONLY') return 'Branded content can’t be private.'
  return ''
})

async function loadCreator() {
  ttCreatorError.value = ''
  try {
    ttCreator.value = await invoke<TikTokCreator>('tiktok_creator_info')
  } catch (error) {
    ttCreatorError.value = String(error)
  }
}
watch([ttMode, canPostTikTok], () => {
  if (ttMode.value === 'direct' && canPostTikTok.value && !ttCreator.value) loadCreator()
})
watch(ttDisclose, (on) => {
  if (!on) ttOwnBrand.value = ttBranded.value = false
})

async function postToTikTok() {
  if (posting.value || !canPostTikTok.value || ttBlocked.value) return
  posting.value = true
  ttPosted.value = null
  try {
    const file = exported.value?.platform === 'tiktok' ? exported.value : await exportClip()
    if (!file) return
    // A draft can't carry text: copy the caption so it's ready to paste in the TikTok app.
    if (ttMode.value === 'draft') await copy(caption.value, 'Caption')
    ttProgress.value = 0
    const upload = {
      path: file.path,
      mode: ttMode.value,
      caption: caption.value,
      privacy: ttMode.value === 'direct' ? ttPrivacy.value : null,
      allowComments: ttComments.value,
      allowDuet: ttDuet.value,
      allowStitch: ttStitch.value,
      brandOrganic: ttOwnBrand.value,
      branded: ttBranded.value,
    }
    ttPosted.value = await invoke<TikTokPosted>('post_to_tiktok', { upload })
    const title = ttPosted.value.state === 'inbox' ? 'Sent to TikTok' : ttPosted.value.state === 'published' ? 'Posted to TikTok' : 'Uploaded to TikTok'
    notify({ title, detail: ttPosted.value.state === 'inbox' ? 'Open TikTok and tap the notification to finish' : undefined, icon: 'check' })
  } catch (error) {
    notify({ title: 'Couldn’t send to TikTok', detail: String(error), tone: 'bad', icon: 'close' })
  } finally {
    posting.value = false
    ttProgress.value = null
  }
}

/** Fresh title, tags and caption for the chosen network. */
function regenerate(shuffle = false) {
  if (shuffle) variant.value++
  title.value = makeTitle(ctx.value, variant.value)
  tags.value = makeTags(ctx.value, platformId.value)
  caption.value = makeCaption(platformId.value, title.value, tags.value, ctx.value)
}

watch(platformId, () => {
  exported.value = null
  ytPosted.value = null
  ttPosted.value = null
  regenerate()
})
// Editing the title or tags keeps the caption in step until the caption itself is edited.
let captionEdited = false
function markCaptionEdited() {
  captionEdited = true
}
watch([title, tags], () => {
  if (!captionEdited) caption.value = makeCaption(platformId.value, title.value, tags.value, ctx.value)
}, { deep: true })

function addTag() {
  const tag = tagDraft.value.replace(/^#/, '').trim().replace(/\s+/g, '')
  if (tag && !tags.value.includes(tag.toLowerCase())) tags.value = [...tags.value, tag.toLowerCase()]
  tagDraft.value = ''
}

const tooLong = computed(() => !!platform.value.maxMs && props.clip.durationMs > platform.value.maxMs)
const discordKbps = computed(() => (platform.value.maxBytes ? bitrateForLimit(platform.value.maxBytes, props.clip.durationMs) : null))
const discordStarved = computed(() => platformId.value === 'discord' && (discordKbps.value ?? 9999) < 900)
const webhooks = computed(() => settings.value.discordWebhooks)

/** The frame after the preset's crop and scaling, the same maths the encoder uses. */
function outputGeometry() {
  const even = (v: number) => Math.floor(v / 2) * 2
  const { width: w, height: h } = props.clip
  let crop: { x: number; y: number; width: number; height: number } | null = null
  if (platform.value.vertical && w / h > 9 / 16 + 0.01) {
    const cw = even((h * 9) / 16)
    crop = { x: even((w - cw) / 2), y: 0, width: cw, height: even(h) }
  }
  let ow = crop ? crop.width : even(w)
  let oh = crop ? crop.height : even(h)
  const max = platform.value.maxHeight
  if (max && oh > max) {
    ow = Math.max(2, even(Math.round((ow * max) / oh)))
    oh = even(max)
  }
  return { crop, ow, oh }
}

async function exportClip() {
  if (exporting.value) return null
  exporting.value = true
  progress.value = 0
  try {
    const { crop, ow, oh } = outputGeometry()
    const words = transcript.value?.words ?? []
    const overlays = burnCaptions.value && words.length ? await renderOverlays(buildCues(words, 'pop'), defaultCaptionSettings, ow, oh) : []
    const spec = {
      segments: [{ startMs: 0, endMs: props.clip.durationMs }],
      colorMatrix: null,
      crop,
      volume: 1,
      title: title.value,
      overlays,
      maxHeight: platform.value.maxHeight ?? null,
      videoKbps: discordKbps.value,
    }
    const result = await invoke<{ path: string; bytes: number; width: number; height: number }>('export_edit', {
      id: props.clip.id,
      spec,
      label: platform.value.label,
    })
    exported.value = { platform: platformId.value, ...result }
    return exported.value
  } catch (error) {
    if (String(error) !== 'Cancelled') notify({ title: 'Couldn’t export', detail: String(error), tone: 'bad', icon: 'close' })
    log('export failed', error)
    return null
  } finally {
    exporting.value = false
  }
}

async function copy(text: string, what: string) {
  try {
    await navigator.clipboard.writeText(text)
  } catch {
    // Older WebView fallback.
    const area = document.createElement('textarea')
    area.value = text
    document.body.append(area)
    area.select()
    document.execCommand('copy')
    area.remove()
  }
  notify({ title: `${what} copied`, detail: text.slice(0, 80), icon: 'check' }, 1800)
}

async function openUpload() {
  const text = platformId.value === 'youtube' || platformId.value === 'shorts' ? finalTitle(platformId.value, title.value) : caption.value
  await copy(text, platformId.value === 'youtube' || platformId.value === 'shorts' ? 'Title' : 'Caption')
  if (exported.value) invoke('reveal_export', { path: exported.value.path })
  if (platform.value.uploadUrl) invoke('open_upload_page', { url: platform.value.uploadUrl })
}

async function postToDiscord() {
  if (posting.value || !webhooks.value.length) return
  posting.value = true
  try {
    const file = exported.value?.platform === 'discord' ? exported.value : await exportClip()
    if (!file) return
    await invoke('post_to_discord', { webhook: webhook.value, path: file.path, message: caption.value })
    notify({ title: 'Posted to Discord', detail: webhooks.value[webhook.value]?.name, icon: 'check' })
  } catch (error) {
    notify({ title: 'Couldn’t post to Discord', detail: String(error), tone: 'bad', icon: 'close' })
  } finally {
    posting.value = false
  }
}

async function postToYouTube() {
  if (posting.value || !canPostYouTube.value) return
  posting.value = true
  ytPosted.value = null
  try {
    const file = exported.value?.platform === platformId.value ? exported.value : await exportClip()
    if (!file) return
    ytProgress.value = 0
    const upload = {
      path: file.path,
      title: finalTitle(platformId.value, title.value),
      description: caption.value,
      tags: tags.value,
      privacy: ytPrivacy.value,
      shorts: platformId.value === 'shorts',
    }
    const posted = await invoke<YouTubePosted>('post_to_youtube', { upload })
    ytPosted.value = posted
    notify({ title: 'Posted to YouTube', detail: upload.title, icon: 'check', action: () => invoke('open_posted', { url: posted.url }) })
  } catch (error) {
    notify({ title: 'Couldn’t post to YouTube', detail: String(error), tone: 'bad', icon: 'close' })
  } finally {
    posting.value = false
    ytProgress.value = null
  }
}

function onKey(e: KeyboardEvent) {
  if (e.key === 'Escape' && !exporting.value && !posting.value) emit('close')
}

onMounted(async () => {
  window.addEventListener('keydown', onKey)
  youtube.load()
  tiktok.load()
  offYouTube = await listen<{ sent: number; total: number }>('youtube://upload', (event) => {
    if (ytProgress.value !== null && event.payload.total) ytProgress.value = Math.round((event.payload.sent / event.payload.total) * 100)
  })
  offTikTok = await listen<{ sent: number; total: number }>('tiktok://upload', (event) => {
    if (ttProgress.value !== null && event.payload.total) ttProgress.value = Math.round((event.payload.sent / event.payload.total) * 100)
  })
  offProgress = await listen<{ doneMs: number; totalMs: number }>('editor://progress', (event) => {
    if (exporting.value) progress.value = event.payload.totalMs ? Math.round((event.payload.doneMs / event.payload.totalMs) * 100) : 0
  })
  const [t, h] = await Promise.all([
    invoke<Transcript | null>('get_captions', { id: props.clip.id }).catch(() => null),
    invoke<{ moments: { reasons: string[] }[] } | null>('get_highlights', { id: props.clip.id }).catch(() => null),
  ])
  transcript.value = t
  reasons.value = [...new Set((h?.moments ?? []).flatMap((m) => m.reasons))]
  regenerate()
})

onUnmounted(() => {
  window.removeEventListener('keydown', onKey)
  offProgress?.()
  offYouTube?.()
  offTikTok?.()
})
</script>

<template>
  <div class="fixed inset-0 z-50 grid place-items-center bg-black/60 p-3 backdrop-blur-sm" @click.self="!exporting && emit('close')">
    <div class="gr-surface flex max-h-[min(760px,calc(100vh-24px))] w-[min(760px,100%)] flex-col overflow-hidden rounded-3xl">
      <header class="flex items-center gap-3 border-b border-white/[0.06] px-5 py-4">
        <div class="min-w-0 flex-1">
          <p class="gr-label">Share</p>
          <p class="truncate font-black">{{ clip.title }}</p>
        </div>
        <button type="button" class="gr-fill-muted grid size-9 place-items-center rounded-xl" aria-label="Close" :disabled="exporting" @click="emit('close')">
          <AppIcon name="close" :size="15" />
        </button>
      </header>

      <div class="min-h-0 flex-1 overflow-y-auto p-5">
        <!-- Networks -->
        <div class="mb-5 grid grid-cols-3 gap-2 sm:grid-cols-6">
          <button
            v-for="p in platforms"
            :key="p.id"
            type="button"
            class="flex flex-col items-center gap-1.5 rounded-2xl px-2 py-3 text-center transition"
            :class="platformId === p.id ? 'gr-fill-soft ring-2 ring-[rgb(var(--accent-tint-rgb)/0.7)]' : 'gr-fill-muted hover:ring-1 hover:ring-white/15'"
            @click="platformId = p.id"
          >
            <PlatformIcon :id="p.id" :size="32" />
            <span class="text-[11px] leading-tight font-bold">{{ p.label }}</span>
          </button>
        </div>
        <p class="mb-4 text-xs text-stone-400">
          {{ platform.hint }}.
          <template v-if="platform.vertical && clip.width / clip.height > 0.6">Cropped to the centre; use Edit to pick the framing.</template>
        </p>
        <p v-if="tooLong" class="mb-4 rounded-xl bg-amber-400/10 px-3 py-2 text-xs text-amber-200">
          This clip is longer than {{ platform.label }} allows. Trim it in Edit or save a highlight first.
        </p>
        <p v-if="discordStarved" class="mb-4 rounded-xl bg-amber-400/10 px-3 py-2 text-xs text-amber-200">
          This clip is long for Discord’s 10 MB limit, so it will look soft. Trim it in Edit for a sharper post.
        </p>

        <!-- Title -->
        <label class="mb-3 block">
          <span class="mb-1 flex items-center justify-between text-xs font-bold">
            {{ platformId === 'youtube' || platformId === 'shorts' ? 'Title' : 'Hook' }}
            <button type="button" class="flex items-center gap-1 text-[11px] font-bold text-stone-400 hover:text-white" @click="regenerate(true)">
              <AppIcon name="refresh" :size="12" /> Another idea
            </button>
          </span>
          <input v-model="title" :maxlength="platform.titleLimit" class="field" />
        </label>

        <!-- Hashtags -->
        <div v-if="platformId !== 'discord'" class="mb-3">
          <span class="mb-1 block text-xs font-bold">Hashtags</span>
          <div class="field flex flex-wrap items-center gap-1.5">
            <span v-for="t in tags" :key="t" class="flex items-center gap-1 rounded-md bg-white/[0.08] px-1.5 py-0.5 text-xs font-bold">
              #{{ t }}
              <button type="button" class="text-stone-500 hover:text-white" :aria-label="`Remove #${t}`" @click="tags = tags.filter((x) => x !== t)">×</button>
            </span>
            <input
              v-model="tagDraft"
              placeholder="Add tag"
              class="min-w-20 flex-1 bg-transparent text-xs outline-none"
              @keydown.enter.prevent="addTag"
              @keydown.space.prevent="addTag"
              @blur="addTag"
            />
          </div>
        </div>

        <!-- Caption -->
        <label class="mb-3 block">
          <span class="mb-1 flex justify-between text-xs font-bold">
            {{ platformId === 'youtube' || platformId === 'shorts' ? 'Description' : platformId === 'discord' ? 'Message' : 'Caption' }}
            <span class="text-stone-500 tabular-nums">{{ caption.length }}/{{ platform.captionLimit }}</span>
          </span>
          <textarea
            v-model="caption"
            rows="3"
            :maxlength="platform.captionLimit"
            class="field resize-none"
            @input="markCaptionEdited"
          />
        </label>

        <label v-if="transcript?.words.length" class="mb-1 flex items-center gap-2 text-xs font-bold">
          <input v-model="burnCaptions" type="checkbox" class="size-4 accent-[rgb(var(--accent-tint-rgb))]" />
          Burn in the clip’s captions
        </label>

        <!-- Discord channel -->
        <div v-if="platformId === 'discord'" class="mt-4">
          <template v-if="webhooks.length">
            <span class="mb-1 block text-xs font-bold">Channel</span>
            <SelectMenu v-model="webhook" label="Discord channel" :options="webhooks.map((w, i) => ({ value: i, label: w.name }))" />
          </template>
          <p v-else class="rounded-xl bg-white/[0.04] px-3 py-2.5 text-xs text-stone-300">
            Add a Discord channel in Settings to post straight to it.
            <button type="button" class="font-bold text-[rgb(var(--accent-tint-rgb))]" @click="emit('close'); router.push({ name: 'settings', hash: '#social' })">Set up</button>
          </p>
        </div>

        <!-- YouTube -->
        <div v-if="isYouTube && youtube.status.value?.available" class="mt-4">
          <div v-if="youtube.status.value.connected" class="flex flex-wrap items-end gap-3">
            <div class="min-w-0 flex-1">
              <span class="mb-1 block text-xs font-bold">Channel</span>
              <p class="flex h-10 items-center gap-2 truncate rounded-xl bg-white/[0.04] px-3 text-sm font-bold">
                <PlatformIcon id="youtube" :size="20" /> {{ youtube.status.value.channel ?? 'Connected' }}
              </p>
            </div>
            <div class="w-40">
              <span class="mb-1 block text-xs font-bold">Visibility</span>
              <SelectMenu v-model="ytPrivacy" label="YouTube visibility" :options="ytPrivacyOptions" />
            </div>
          </div>
          <p v-else class="rounded-xl bg-white/[0.04] px-3 py-2.5 text-xs text-stone-300">
            Connect YouTube to post straight from GetRekt.
            <button type="button" class="font-bold text-[rgb(var(--accent-tint-rgb))]" @click="emit('close'); router.push({ name: 'settings', hash: '#social' })">Set up</button>
          </p>

          <div v-if="ytPosted && isYouTube" class="mt-3 flex items-center gap-3 rounded-2xl border border-emerald-400/20 bg-emerald-400/[0.06] p-3 text-xs">
            <AppIcon name="check" :size="16" class="shrink-0 text-emerald-300" />
            <div class="min-w-0 flex-1">
              <p class="font-bold">Posted to YouTube · {{ ytPosted.privacy }}</p>
              <p v-if="ytPosted.privacy !== ytPrivacy" class="text-stone-400">
                YouTube keeps uploads from new apps private until Google verifies GetRekt. Change it to {{ ytPrivacy }} in YouTube Studio.
              </p>
            </div>
            <button type="button" class="font-bold text-[rgb(var(--accent-tint-rgb))]" @click="invoke('open_posted', { url: ytPosted.url })">Open</button>
          </div>
        </div>

        <!-- TikTok -->
        <div v-if="platformId === 'tiktok' && tiktok.status.value?.available" class="mt-4">
          <template v-if="tiktok.status.value.connected">
            <div class="grid grid-cols-2 gap-1 rounded-xl bg-white/[0.04] p-1 text-xs font-bold" role="radiogroup" aria-label="How to send it">
              <button
                v-for="m in [{ id: 'draft', label: 'Send to drafts' }, { id: 'direct', label: 'Post now' }] as const"
                :key="m.id"
                type="button"
                role="radio"
                :aria-checked="ttMode === m.id"
                class="rounded-lg py-2 transition"
                :class="ttMode === m.id ? 'gr-fill-soft text-white' : 'text-stone-400 hover:text-white'"
                @click="ttMode = m.id"
              >
                {{ m.label }}
              </button>
            </div>

            <p v-if="ttMode === 'draft'" class="mt-2 text-xs text-stone-400">
              Lands in your TikTok inbox as <b class="text-stone-200">{{ tiktok.status.value.name ?? 'you' }}</b>. Tap the notification in the TikTok app to add
              sounds and post. The caption is copied so you can paste it there.
            </p>

            <!-- Direct Post: the settings TikTok requires apps to show before posting. -->
            <div v-else class="mt-3 space-y-3">
              <p v-if="ttCreatorError" class="text-xs text-rose-300">{{ ttCreatorError }}</p>
              <template v-else-if="ttCreator">
                <div class="flex flex-wrap items-end gap-3">
                  <div class="min-w-0 flex-1">
                    <span class="mb-1 block text-xs font-bold">Posting as</span>
                    <p class="flex h-10 items-center gap-2 truncate rounded-xl bg-white/[0.04] px-3 text-sm font-bold">
                      <PlatformIcon id="tiktok" :size="20" /> {{ ttCreator.nickname }}
                      <span v-if="ttCreator.username" class="font-semibold text-stone-500">@{{ ttCreator.username }}</span>
                    </p>
                  </div>
                  <div class="w-48">
                    <span class="mb-1 block text-xs font-bold">Who can see this</span>
                    <SelectMenu v-model="ttPrivacy" label="Who can see this post" placeholder="Choose…" :options="ttPrivacyOptions" />
                  </div>
                </div>
                <div class="flex flex-wrap gap-x-5 gap-y-2 text-sm">
                  <label class="flex items-center gap-2" :class="{ 'opacity-40': ttCreator.commentDisabled }">
                    <input v-model="ttComments" type="checkbox" class="size-4 accent-[rgb(var(--accent-tint-rgb))]" :disabled="ttCreator.commentDisabled" /> Allow comments
                  </label>
                  <label class="flex items-center gap-2" :class="{ 'opacity-40': ttCreator.duetDisabled }">
                    <input v-model="ttDuet" type="checkbox" class="size-4 accent-[rgb(var(--accent-tint-rgb))]" :disabled="ttCreator.duetDisabled" /> Allow Duet
                  </label>
                  <label class="flex items-center gap-2" :class="{ 'opacity-40': ttCreator.stitchDisabled }">
                    <input v-model="ttStitch" type="checkbox" class="size-4 accent-[rgb(var(--accent-tint-rgb))]" :disabled="ttCreator.stitchDisabled" /> Allow Stitch
                  </label>
                </div>
                <div class="rounded-xl bg-white/[0.03] p-3 text-sm">
                  <label class="flex items-center gap-2 font-semibold">
                    <input v-model="ttDisclose" type="checkbox" class="size-4 accent-[rgb(var(--accent-tint-rgb))]" /> This promotes a brand, product or service
                  </label>
                  <div v-if="ttDisclose" class="mt-2 space-y-1.5 pl-6 text-xs text-stone-300">
                    <label class="flex items-center gap-2"><input v-model="ttOwnBrand" type="checkbox" class="size-4 accent-[rgb(var(--accent-tint-rgb))]" /> Your brand: you’re promoting yourself or your business</label>
                    <label class="flex items-center gap-2"><input v-model="ttBranded" type="checkbox" class="size-4 accent-[rgb(var(--accent-tint-rgb))]" /> Branded content: a paid partnership with someone else</label>
                    <p class="text-stone-500">TikTok labels it “{{ ttBranded ? 'Paid partnership' : 'Promotional content' }}”.</p>
                  </div>
                </div>
                <p class="text-[11px] text-stone-500">
                  By posting, you agree to TikTok’s
                  <button type="button" class="underline hover:text-white" @click="invoke('open_posted', { url: 'https://www.tiktok.com/legal/page/global/music-usage-confirmation/en' })">Music Usage Confirmation</button>
                  <template v-if="ttBranded">
                    and
                    <button type="button" class="underline hover:text-white" @click="invoke('open_posted', { url: 'https://www.tiktok.com/legal/page/global/bc-policy/en' })">Branded Content Policy</button>
                  </template>. It can take a few minutes to appear on your profile.
                </p>
              </template>
              <p v-else class="text-xs text-stone-400">Loading your TikTok settings…</p>
            </div>

            <div v-if="ttPosted" class="mt-3 flex items-center gap-3 rounded-2xl border border-emerald-400/20 bg-emerald-400/[0.06] p-3 text-xs">
              <AppIcon name="check" :size="16" class="shrink-0 text-emerald-300" />
              <p class="min-w-0 flex-1">
                <template v-if="ttPosted.state === 'inbox'"><b>In your TikTok inbox.</b> Open TikTok and tap the notification to finish posting.</template>
                <template v-else-if="ttPosted.state === 'published'"><b>Posted to TikTok.</b> It can take a few minutes to show on your profile.</template>
                <template v-else><b>Uploaded.</b> TikTok is still processing it and will finish on its own.</template>
              </p>
            </div>
          </template>
          <p v-else class="rounded-xl bg-white/[0.04] px-3 py-2.5 text-xs text-stone-300">
            Connect TikTok to send clips straight from GetRekt.
            <button type="button" class="font-bold text-[rgb(var(--accent-tint-rgb))]" @click="emit('close'); router.push({ name: 'settings', hash: '#social' })">Set up</button>
          </p>
        </div>

        <!-- Result -->
        <div v-if="exported && exported.platform === platformId" class="mt-4 rounded-2xl border border-white/[0.06] bg-white/[0.03] p-3 text-xs">
          <p class="font-bold">Ready: {{ exported.width }}×{{ exported.height }} · {{ formatSize(exported.bytes) }}</p>
          <p class="truncate text-stone-500" :title="exported.path">{{ exported.path }}</p>
        </div>
      </div>

      <footer class="flex flex-wrap items-center gap-2 border-t border-white/[0.06] px-5 py-4">
        <div v-if="ttProgress !== null && !exporting" class="mr-auto flex min-w-40 flex-1 items-center gap-3">
          <div class="h-1.5 flex-1 overflow-hidden rounded-full bg-white/[0.08]">
            <div class="h-full rounded-full bg-[#25f4ee] transition-[width]" :style="{ width: `${ttProgress}%` }" />
          </div>
          <span class="text-xs font-bold text-stone-400 tabular-nums">{{ ttProgress < 100 ? `Uploading ${ttProgress}%` : 'TikTok is processing…' }}</span>
        </div>
        <div v-else-if="ytProgress !== null && !exporting" class="mr-auto flex min-w-40 flex-1 items-center gap-3">
          <div class="h-1.5 flex-1 overflow-hidden rounded-full bg-white/[0.08]">
            <div class="h-full rounded-full bg-[#ff0033] transition-[width]" :style="{ width: `${ytProgress}%` }" />
          </div>
          <span class="text-xs font-bold text-stone-400 tabular-nums">Uploading {{ ytProgress }}%</span>
        </div>
        <div v-else-if="exporting" class="mr-auto flex min-w-40 flex-1 items-center gap-3">
          <div class="h-1.5 flex-1 overflow-hidden rounded-full bg-white/[0.08]">
            <div class="h-full rounded-full bg-[rgb(var(--accent-tint-rgb))] transition-[width]" :style="{ width: `${progress}%` }" />
          </div>
          <span class="text-xs font-bold text-stone-400 tabular-nums">{{ progress }}%</span>
          <button type="button" class="text-xs font-bold text-stone-400 hover:text-white" @click="invoke('cancel_edit')">Cancel</button>
        </div>
        <button v-else type="button" class="mr-auto text-xs font-bold text-stone-400 hover:text-white" @click="copy(platformId === 'youtube' || platformId === 'shorts' ? `${finalTitle(platformId, title)}\n\n${caption}` : caption, 'Text')">
          Copy text
        </button>

        <template v-if="canPostTikTok">
          <span v-if="ttBlocked && ttProgress === null && !exporting" class="text-[11px] text-stone-500">{{ ttBlocked }}</span>
          <button v-if="exported && exported.platform === platformId" type="button" class="btn gr-fill-muted" :disabled="posting" @click="openUpload">
            <AppIcon name="upload" :size="14" /> Copy & open
          </button>
          <button type="button" class="btn gr-fill-soft gr-shine" :disabled="exporting || posting || !!ttBlocked" @click="postToTikTok">
            <PlatformIcon id="tiktok" :size="18" /> {{ posting ? 'Sending…' : ttMode === 'draft' ? 'Send to TikTok' : 'Post to TikTok' }}
          </button>
        </template>
        <template v-else-if="canPostYouTube">
          <button v-if="exported && exported.platform === platformId" type="button" class="btn gr-fill-muted" :disabled="posting" @click="openUpload">
            <AppIcon name="upload" :size="14" /> Copy & open
          </button>
          <button type="button" class="btn gr-fill-soft gr-shine" :disabled="exporting || posting" @click="postToYouTube">
            <PlatformIcon id="youtube" :size="18" /> {{ posting ? 'Posting…' : `Post to ${platform.label}` }}
          </button>
        </template>
        <template v-else-if="platformId === 'discord'">
          <button type="button" class="btn gr-fill-soft gr-shine" :disabled="exporting || posting || !webhooks.length" @click="postToDiscord">
            <AppIcon name="send" :size="14" /> {{ posting ? 'Posting…' : 'Post to Discord' }}
          </button>
        </template>
        <template v-else>
          <button v-if="!exported || exported.platform !== platformId" type="button" class="btn gr-fill-soft gr-shine" :disabled="exporting" @click="exportClip">
            <AppIcon name="upload" :size="14" /> Export for {{ platform.label }}
          </button>
          <template v-else>
            <button type="button" class="btn gr-fill-muted" @click="invoke('reveal_export', { path: exported.path })">
              <AppIcon name="folder" :size="14" /> Show file
            </button>
            <button type="button" class="btn gr-fill-soft gr-shine" @click="openUpload">
              <AppIcon name="upload" :size="14" /> Copy & open {{ platform.label }}
            </button>
          </template>
        </template>
      </footer>
    </div>
  </div>
</template>

<style scoped>
@reference '../style.css';

.field {
  @apply w-full rounded-xl border border-white/[0.08] bg-black/30 px-3 py-2 text-sm outline-none focus:border-white/20;
}
.btn {
  @apply flex h-10 items-center gap-2 rounded-xl px-4 text-xs font-black tracking-wide uppercase transition-all active:scale-95 disabled:opacity-50;
}
</style>
