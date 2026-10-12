<script setup lang="ts">
import { computed, nextTick, onMounted, onUnmounted, reactive, ref, watch } from 'vue'
import { useRoute, useRouter } from 'vue-router'
import { invoke } from '@tauri-apps/api/core'
import { listen, type UnlistenFn } from '@tauri-apps/api/event'
import AppIcon from '@/components/icons/AppIcon.vue'
import SelectMenu from '@/components/SelectMenu.vue'
import EditorTimeline, { type Segment } from '@/components/editor/EditorTimeline.vue'
import { useLibrary, videoSrc, type Recording } from '@/composables/useLibrary'
import { useNotch } from '@/composables/useNotch'
import { formatClock } from '@/composables/useRecorder'
import { colorMatrix, isNeutral, neutral, presets, type Adjustments } from '@/editor/filters'
import {
  buildCues,
  captionAt,
  captionStyles,
  defaultCaptionSettings,
  drawCaption,
  loadCaptionFonts,
  renderOverlays,
  retime,
  type CaptionPosition,
  type CaptionSettings,
  type CaptionStyle,
  type Transcript,
  type Word,
} from '@/editor/captions'
import { log } from '@/config'

const props = defineProps<{ id: string }>()
const router = useRouter()
const library = useLibrary()
const { notify } = useNotch()

const clip = ref<Recording>()
const missing = ref(false)
const video = ref<HTMLVideoElement>()
const stage = ref<HTMLDivElement>()

// ---------------------------------------------------------------------------------------------
// Edit state
// ---------------------------------------------------------------------------------------------

type Aspect = 'original' | '9:16' | '1:1' | '4:5'
const aspects: { id: Aspect; label: string; hint: string }[] = [
  { id: 'original', label: 'Original', hint: 'Full frame' },
  { id: '9:16', label: '9:16', hint: 'TikTok, Shorts, Reels' },
  { id: '1:1', label: '1:1', hint: 'Square' },
  { id: '4:5', label: '4:5', hint: 'Instagram feed' },
]

const durationMs = ref(0)
const currentMs = ref(0)
const playing = ref(false)
const segments = ref<Segment[]>([])
const selected = ref(0)
const adjust = reactive<Adjustments>({ ...neutral })
const presetId = ref('none')
const crop = reactive({ aspect: 'original' as Aspect, x: 0.5, y: 0.5 })
const volume = ref(1)
const muted = ref(false)
const title = ref('')

type Tab = 'filters' | 'crop' | 'captions' | 'highlights' | 'audio'
const tabs: { id: Tab; label: string }[] = [
  { id: 'filters', label: 'Look' },
  { id: 'crop', label: 'Crop' },
  { id: 'captions', label: 'Captions' },
  { id: 'highlights', label: 'Highlights' },
  { id: 'audio', label: 'Audio' },
]
const route = useRoute()
const tab = ref<Tab>(tabs.some((t) => t.id === route.query.tab) ? (route.query.tab as Tab) : 'filters')

const sliders: { key: keyof Adjustments; label: string; min: number }[] = [
  { key: 'brightness', label: 'Brightness', min: -1 },
  { key: 'contrast', label: 'Contrast', min: -1 },
  { key: 'saturation', label: 'Saturation', min: -1 },
  { key: 'warmth', label: 'Warmth', min: -1 },
  { key: 'fade', label: 'Fade', min: 0 },
]

const matrix = computed(() => colorMatrix(adjust))
const matrixValues = computed(() => matrix.value.join(' '))
const outputMs = computed(() => segments.value.reduce((sum, s) => sum + s.endMs - s.startMs, 0))
const edited = computed(
  () =>
    segments.value.length !== 1 ||
    segments.value[0]?.startMs > 0 ||
    (segments.value[0]?.endMs ?? 0) < durationMs.value ||
    !isNeutral(adjust) ||
    crop.aspect !== 'original' ||
    muted.value ||
    volume.value !== 1,
)

// ---------------------------------------------------------------------------------------------
// Undo / redo: snapshots of the whole edit, taken before each change.
// ---------------------------------------------------------------------------------------------

interface Snapshot {
  segments: Segment[]
  adjust: Adjustments
  presetId: string
  crop: { aspect: Aspect; x: number; y: number }
  volume: number
  muted: boolean
  words: Word[]
  captions: CaptionSettings
}
const HISTORY_LIMIT = 100
const past = ref<Snapshot[]>([])
const future = ref<Snapshot[]>([])

function snapshot(): Snapshot {
  return {
    segments: segments.value.map((s) => ({ ...s })),
    adjust: { ...adjust },
    presetId: presetId.value,
    crop: { ...crop },
    volume: volume.value,
    muted: muted.value,
    words: words.value.map((w) => ({ ...w })),
    captions: { ...captions },
  }
}

function restore(s: Snapshot) {
  segments.value = s.segments.map((x) => ({ ...x }))
  Object.assign(adjust, s.adjust)
  presetId.value = s.presetId
  Object.assign(crop, s.crop)
  volume.value = s.volume
  muted.value = s.muted
  if (s.words !== undefined && JSON.stringify(s.words) !== JSON.stringify(words.value)) {
    words.value = s.words.map((w) => ({ ...w }))
    persistCaptions()
  }
  Object.assign(captions, s.captions)
  selected.value = Math.min(selected.value, segments.value.length - 1)
}

/** Call before a change; it becomes one undo step. */
function record() {
  past.value.push(snapshot())
  if (past.value.length > HISTORY_LIMIT) past.value.shift()
  future.value = []
}

function undo() {
  const prev = past.value.pop()
  if (!prev) return
  future.value.push(snapshot())
  restore(prev)
}

function redo() {
  const next = future.value.pop()
  if (!next) return
  past.value.push(snapshot())
  restore(next)
}

/** Sliders and handle drags record once when they start, not on every step. */
let recordingDrag = false
function beginDrag() {
  if (!recordingDrag) {
    record()
    recordingDrag = true
  }
}
function endDrag() {
  recordingDrag = false
}

// ---------------------------------------------------------------------------------------------
// Timeline edits
// ---------------------------------------------------------------------------------------------

const MIN_MS = 200
const frameMs = computed(() => 1000 / 60)

function segmentAt(ms: number) {
  return segments.value.findIndex((s) => ms >= s.startMs && ms < s.endMs)
}

function split() {
  const at = Math.round(currentMs.value)
  const i = segmentAt(at)
  if (i < 0) return
  const s = segments.value[i]
  if (at - s.startMs < MIN_MS || s.endMs - at < MIN_MS) return
  record()
  segments.value.splice(i, 1, { startMs: s.startMs, endMs: at }, { startMs: at, endMs: s.endMs })
  selected.value = i + 1
}

function removeSelected() {
  if (segments.value.length <= 1) {
    notify({ title: 'That’s the last section', detail: 'Trim it with the handles instead', icon: 'close' })
    return
  }
  record()
  segments.value.splice(selected.value, 1)
  selected.value = Math.max(0, Math.min(selected.value, segments.value.length - 1))
  seek(segments.value[selected.value].startMs)
}

/** "[" and "]": trim the section under the playhead to start or end here. */
function trimTo(edge: 'start' | 'end') {
  const at = Math.round(currentMs.value)
  const i = segmentAt(at)
  if (i < 0) return
  const s = segments.value[i]
  if (edge === 'start' && s.endMs - at < MIN_MS) return
  if (edge === 'end' && at - s.startMs < MIN_MS) return
  record()
  segments.value[i] = edge === 'start' ? { ...s, startMs: at } : { ...s, endMs: at }
  selected.value = i
}

function onResize(next: Segment[], done: boolean) {
  if (!done) beginDrag()
  segments.value = next
  if (done) endDrag()
}

function resetAll() {
  record()
  segments.value = [{ startMs: 0, endMs: durationMs.value }]
  Object.assign(adjust, neutral)
  presetId.value = 'none'
  Object.assign(crop, { aspect: 'original', x: 0.5, y: 0.5 })
  volume.value = 1
  muted.value = false
  selected.value = 0
}

// ---------------------------------------------------------------------------------------------
// Playback that skips the cut parts
// ---------------------------------------------------------------------------------------------

let frame = 0

function seek(ms: number) {
  const el = video.value
  if (!el) return
  const clamped = Math.max(0, Math.min(durationMs.value, ms))
  el.currentTime = clamped / 1000
  currentMs.value = clamped
}

function tick() {
  const el = video.value
  if (!el) return
  const now = el.currentTime * 1000
  currentMs.value = now
  if (segmentAt(now) < 0) {
    const next = segments.value.find((s) => s.startMs > now)
    if (next) seek(next.startMs)
    else {
      // Past the last section: stop, ready to play the edit again from the top.
      el.pause()
      seek(segments.value[0]?.startMs ?? 0)
      return
    }
  }
  if (!el.paused) frame = requestAnimationFrame(tick)
}

function togglePlay() {
  const el = video.value
  if (!el) return
  if (el.paused) {
    if (segmentAt(currentMs.value) < 0) {
      const next = segments.value.find((s) => s.startMs > currentMs.value) ?? segments.value[0]
      if (next) seek(next.startMs)
    }
    el.play()
  } else el.pause()
}

function onPlay() {
  playing.value = true
  cancelAnimationFrame(frame)
  frame = requestAnimationFrame(tick)
}

function onPause() {
  playing.value = false
  cancelAnimationFrame(frame)
  currentMs.value = (video.value?.currentTime ?? 0) * 1000
  drawPresetTiles()
}

function onMetadata() {
  const el = video.value
  if (!el) return
  durationMs.value = Math.round(el.duration * 1000)
  if (!segments.value.length) segments.value = [{ startMs: 0, endMs: durationMs.value }]
  measureStage()
}

watch([volume, muted], () => {
  if (!video.value) return
  // The preview can't go above 100%; the export applies the full gain.
  video.value.volume = Math.min(1, volume.value)
  video.value.muted = muted.value || volume.value === 0
})

// ---------------------------------------------------------------------------------------------
// Filter preview tiles: the current frame through each preset
// ---------------------------------------------------------------------------------------------

const tileCanvases = ref<Record<string, HTMLCanvasElement | null>>({})
let tileTimer: number | undefined

function drawPresetTiles() {
  clearTimeout(tileTimer)
  tileTimer = window.setTimeout(() => {
    const el = video.value
    if (!el || el.readyState < 2) return
    for (const p of presets) {
      const canvas = tileCanvases.value[p.id]
      canvas?.getContext('2d')?.drawImage(el, 0, 0, canvas.width, canvas.height)
    }
  }, 60)
}

function applyPreset(id: string) {
  const preset = presets.find((p) => p.id === id)
  if (!preset || id === presetId.value) return
  record()
  presetId.value = id
  Object.assign(adjust, preset.adjust)
}

function onSlider(key: keyof Adjustments, value: number) {
  beginDrag()
  adjust[key] = value
  presetId.value = presets.find((p) => Object.entries(p.adjust).every(([k, v]) => Math.abs(v - adjust[k as keyof Adjustments]) < 1e-3))?.id ?? 'custom'
}

// ---------------------------------------------------------------------------------------------
// Crop
// ---------------------------------------------------------------------------------------------

const stageSize = reactive({ width: 0, height: 0 })
let stageObserver: ResizeObserver | undefined

function measureStage() {
  const el = stage.value
  if (el) Object.assign(stageSize, { width: el.clientWidth, height: el.clientHeight })
}

/** Where the video actually sits inside the stage (object-fit: contain). */
const videoBox = computed(() => {
  const el = video.value
  const vw = el?.videoWidth || 16
  const vh = el?.videoHeight || 9
  const { width, height } = stageSize
  if (!width || !height) return { left: 0, top: 0, width: 0, height: 0 }
  const scale = Math.min(width / vw, height / vh)
  const w = vw * scale
  const h = vh * scale
  return { left: (width - w) / 2, top: (height - h) / 2, width: w, height: h }
})

function aspectRatio(a: Aspect) {
  return a === '9:16' ? 9 / 16 : a === '1:1' ? 1 : a === '4:5' ? 4 / 5 : null
}

/** Crop rectangle as fractions of the frame. */
const cropFrac = computed(() => {
  const ratio = aspectRatio(crop.aspect)
  const el = video.value
  if (!ratio || !el?.videoWidth) return null
  const frameRatio = el.videoWidth / el.videoHeight
  const w = ratio < frameRatio ? ratio / frameRatio : 1
  const h = ratio < frameRatio ? 1 : frameRatio / ratio
  return { x: (1 - w) * crop.x, y: (1 - h) * crop.y, w, h }
})

const cropStyle = computed(() => {
  const c = cropFrac.value
  const box = videoBox.value
  if (!c) return null
  return {
    left: `${box.left + c.x * box.width}px`,
    top: `${box.top + c.y * box.height}px`,
    width: `${c.w * box.width}px`,
    height: `${c.h * box.height}px`,
  }
})

function setAspect(a: Aspect) {
  if (a === crop.aspect) return
  record()
  Object.assign(crop, { aspect: a, x: 0.5, y: 0.5 })
}

let stopCropDrag: (() => void) | undefined
function dragCrop(e: PointerEvent) {
  const c = cropFrac.value
  const box = videoBox.value
  if (!c || !box.width) return
  record()
  const start = { x: e.clientX, y: e.clientY, cx: crop.x, cy: crop.y }
  const freeX = (1 - c.w) * box.width
  const freeY = (1 - c.h) * box.height
  const move = (ev: PointerEvent) => {
    crop.x = freeX > 0 ? Math.min(1, Math.max(0, start.cx + (ev.clientX - start.x) / freeX)) : 0.5
    crop.y = freeY > 0 ? Math.min(1, Math.max(0, start.cy + (ev.clientY - start.y) / freeY)) : 0.5
  }
  const up = () => stop()
  const stop = () => {
    window.removeEventListener('pointermove', move)
    window.removeEventListener('pointerup', up)
    stopCropDrag = undefined
  }
  stopCropDrag?.()
  window.addEventListener('pointermove', move)
  window.addEventListener('pointerup', up)
  stopCropDrag = stop
}

// ---------------------------------------------------------------------------------------------
// Captions: made on this PC with Whisper, previewed and burned in with the same drawing code
// ---------------------------------------------------------------------------------------------

interface CaptionModel {
  id: string
  label: string
  sizeMb: number
  hint: string
  installed: boolean
}

const languages = [
  { id: 'en', label: 'English' },
  { id: 'auto', label: 'Detect language' },
  { id: 'es', label: 'Spanish' },
  { id: 'fr', label: 'French' },
  { id: 'de', label: 'German' },
  { id: 'pt', label: 'Portuguese' },
  { id: 'it', label: 'Italian' },
  { id: 'nl', label: 'Dutch' },
  { id: 'pl', label: 'Polish' },
  { id: 'ru', label: 'Russian' },
  { id: 'tr', label: 'Turkish' },
  { id: 'ar', label: 'Arabic' },
  { id: 'hi', label: 'Hindi' },
  { id: 'ja', label: 'Japanese' },
  { id: 'ko', label: 'Korean' },
  { id: 'zh', label: 'Chinese' },
]
const captionPositions: { id: CaptionPosition; label: string }[] = [
  { id: 'top', label: 'Top' },
  { id: 'middle', label: 'Middle' },
  { id: 'bottom', label: 'Bottom' },
]

const captionModels = ref<CaptionModel[]>([])
const captionModel = ref('base')
const captionLanguage = ref('en')
const words = ref<Word[]>([])
/** Laughs and other tagged sounds from the last transcription, kept for highlights. */
let captionEvents: Word[] = []
const captions = reactive<CaptionSettings>({ ...defaultCaptionSettings })
const cues = computed(() => buildCues(words.value, captions.style))
const hasTranscript = ref(false)
const downloading = ref<{ id: string; percent: number | null } | null>(null)
const transcribing = ref(false)
const transcribePercent = ref(0)
const captionError = ref('')
const anyModelInstalled = computed(() => captionModels.value.some((m) => m.installed))
const selectedModel = computed(() => captionModels.value.find((m) => m.id === captionModel.value))
let offCaptionEvents: UnlistenFn[] = []

async function loadCaptions() {
  if (!clip.value) return
  try {
    captionModels.value = await invoke<CaptionModel[]>('caption_models')
    const installed = captionModels.value.find((m) => m.installed)
    if (installed) captionModel.value = installed.id
    const saved = await invoke<Transcript | null>('get_captions', { id: clip.value.id })
    if (saved) {
      words.value = saved.words
      captionEvents = saved.events ?? []
      hasTranscript.value = true
    }
  } catch (error) {
    log('captions: load failed', error)
  }
}

async function downloadModel(id: string) {
  captionError.value = ''
  downloading.value = { id, percent: 0 }
  try {
    await invoke('download_caption_model', { model: id })
    captionModels.value = await invoke<CaptionModel[]>('caption_models')
    captionModel.value = id
  } catch (error) {
    captionError.value = String(error)
  } finally {
    downloading.value = null
  }
}

async function makeCaptions() {
  if (!clip.value || transcribing.value) return
  captionError.value = ''
  transcribing.value = true
  transcribePercent.value = 0
  try {
    const transcript = await invoke<Transcript>('transcribe_clip', {
      id: clip.value.id,
      model: captionModel.value,
      language: captionLanguage.value === 'auto' ? '' : captionLanguage.value,
    })
    record()
    words.value = transcript.words
    captionEvents = transcript.events ?? []
    hasTranscript.value = true
    captions.enabled = true
    if (!transcript.words.length) captionError.value = 'No speech found in this clip.'
  } catch (error) {
    captionError.value = String(error)
  } finally {
    transcribing.value = false
  }
}

let persistTimer: number | undefined
/** Caption edits are kept with the clip, so they're there next time it's opened in the editor. */
function persistCaptions() {
  clearTimeout(persistTimer)
  const id = clip.value?.id
  if (!id) return
  persistTimer = window.setTimeout(() => {
    const transcript: Transcript = { language: captionLanguage.value, model: captionModel.value, words: words.value, events: captionEvents }
    invoke('save_captions', { id, transcript }).catch((error) => log('captions: save failed', error))
  }, 600)
}

function editCue(index: number, text: string) {
  const cue = cues.value[index]
  if (!cue || text.trim() === cue.words.map((w) => w.text).join(' ')) return
  record()
  words.value = [...words.value.slice(0, cue.first), ...retime(cue, text.trim()), ...words.value.slice(cue.first + cue.words.length)]
  persistCaptions()
}

function removeCue(index: number) {
  const cue = cues.value[index]
  if (!cue) return
  record()
  words.value = [...words.value.slice(0, cue.first), ...words.value.slice(cue.first + cue.words.length)]
  persistCaptions()
}

function setCaption<K extends keyof CaptionSettings>(key: K, value: CaptionSettings[K]) {
  if (captions[key] === value) return
  record()
  captions[key] = value
}

// Live preview: a canvas over the part of the video that will be saved.
const captionCanvas = ref<HTMLCanvasElement>()
const previewBox = computed(() => {
  const box = videoBox.value
  const c = cropFrac.value
  return c ? { left: box.left + c.x * box.width, top: box.top + c.y * box.height, width: c.w * box.width, height: c.h * box.height } : box
})
let captionKey = ''
function drawPreviewCaption(force = false) {
  const canvas = captionCanvas.value
  if (!canvas) return
  const box = previewBox.value
  const at = captions.enabled ? captionAt(cues.value, currentMs.value) : null
  const key = `${Math.round(box.width)}x${Math.round(box.height)}|${at?.cue}:${at?.word}`
  if (!force && key === captionKey) return
  captionKey = key
  const dpr = window.devicePixelRatio || 1
  canvas.width = Math.max(1, Math.round(box.width * dpr))
  canvas.height = Math.max(1, Math.round(box.height * dpr))
  const ctx = canvas.getContext('2d')
  if (!ctx) return
  ctx.clearRect(0, 0, canvas.width, canvas.height)
  if (at) drawCaption(ctx, canvas.width, canvas.height, cues.value[at.cue], at.word, captions)
}
watch(currentMs, () => drawPreviewCaption())
watch([cues, () => ({ ...captions }), previewBox], () => drawPreviewCaption(true), { deep: true })

// ---------------------------------------------------------------------------------------------
// Smart highlights: the moments worth keeping, found from the clip's sound (and captions)
// ---------------------------------------------------------------------------------------------

interface Moment {
  startMs: number
  endMs: number
  peakMs: number
  score: number
  reasons: string[]
}
interface HighlightsResult {
  moments: Moment[]
  usedSpeech: boolean
  intensity: number[]
}

const highlights = ref<HighlightsResult | null>(null)
const scanning = ref(false)

async function loadHighlights() {
  if (!clip.value) return
  try {
    highlights.value = await invoke<HighlightsResult | null>('get_highlights', { id: clip.value.id })
  } catch (error) {
    log('highlights: load failed', error)
  }
}

async function findHighlights() {
  if (!clip.value || scanning.value) return
  scanning.value = true
  try {
    highlights.value = await invoke<HighlightsResult>('find_highlights', { id: clip.value.id })
  } catch (error) {
    notify({ title: 'Couldn’t find highlights', detail: String(error), tone: 'bad', icon: 'close' })
  } finally {
    scanning.value = false
  }
}

function keepOnly(m: Moment) {
  record()
  segments.value = [{ startMs: m.startMs, endMs: m.endMs }]
  selected.value = 0
  seek(m.startMs)
}

function previewMoment(m: Moment) {
  seek(m.startMs)
  video.value?.play()
}

// ---------------------------------------------------------------------------------------------
// Export
// ---------------------------------------------------------------------------------------------

const saving = ref(false)
const saveProgress = ref(0)
let offProgress: UnlistenFn | undefined

const saveLabel = ref('')
let batchCancelled = false

/** Renders `parts` of the clip with the current look, crop, captions and audio as a new clip. */
async function renderEdit(parts: Segment[], name: string) {
  const el = video.value!
  const c = cropFrac.value
  // Captions are drawn at the saved frame's own size, on the same even pixels the encoder uses.
  const outWidth = (c ? Math.round(c.w * el.videoWidth) : el.videoWidth) & ~1
  const outHeight = (c ? Math.round(c.h * el.videoHeight) : el.videoHeight) & ~1
  saveProgress.value = 0
  const overlays = captions.enabled && cues.value.length ? await renderOverlays(cues.value, captions, outWidth, outHeight) : []
  const spec = {
    segments: parts.map((s) => ({ startMs: Math.round(s.startMs), endMs: Math.round(s.endMs) })),
    colorMatrix: isNeutral(adjust) ? null : matrix.value,
    crop: c
      ? {
          x: Math.round(c.x * el.videoWidth),
          y: Math.round(c.y * el.videoHeight),
          width: Math.round(c.w * el.videoWidth),
          height: Math.round(c.h * el.videoHeight),
        }
      : null,
    volume: muted.value ? 0 : volume.value,
    title: name,
    overlays,
  }
  return invoke<Recording>('render_edit', { id: clip.value!.id, spec })
}

async function save() {
  if (!clip.value || !video.value || saving.value) return
  video.value.pause()
  saving.value = true
  saveLabel.value = 'Saving your edit'
  try {
    const made = await renderEdit(segments.value, title.value)
    await library.refresh()
    notify({ title: 'Edit saved', detail: made.title, icon: 'check', action: () => router.push({ name: 'clip', params: { id: made.id } }) })
    router.replace({ name: 'clip', params: { id: made.id } })
  } catch (error) {
    if (String(error) !== 'Cancelled') notify({ title: 'Couldn’t save the edit', detail: String(error), tone: 'bad', icon: 'close' })
    log('render_edit failed', error)
  } finally {
    saving.value = false
  }
}

/** Saves each moment as its own clip, with the current look, crop and captions. */
async function saveMoments(list: Moment[]) {
  if (!clip.value || !video.value || saving.value || !list.length) return
  video.value.pause()
  saving.value = true
  batchCancelled = false
  const all = highlights.value?.moments ?? list
  const made: Recording[] = []
  try {
    for (const [i, m] of list.entries()) {
      if (batchCancelled) break
      saveLabel.value = list.length > 1 ? `Saving highlight ${i + 1} of ${list.length}` : 'Saving highlight'
      made.push(await renderEdit([{ startMs: m.startMs, endMs: m.endMs }], `${clip.value.title} - Highlight ${all.indexOf(m) + 1}`))
    }
  } catch (error) {
    if (String(error) !== 'Cancelled') notify({ title: 'Couldn’t save a highlight', detail: String(error), tone: 'bad', icon: 'close' })
    log('highlight render failed', error)
  } finally {
    saving.value = false
  }
  if (made.length) {
    await library.refresh()
    notify({
      title: made.length === 1 ? 'Highlight saved' : `${made.length} highlights saved`,
      detail: 'They’re in Clips',
      icon: 'check',
      action: () => router.push(made.length === 1 ? { name: 'clip', params: { id: made[0].id } } : { name: 'library' }),
    })
  }
}

function cancelSave() {
  batchCancelled = true
  invoke('cancel_edit')
}

// ---------------------------------------------------------------------------------------------
// Keyboard
// ---------------------------------------------------------------------------------------------

function onKey(e: KeyboardEvent) {
  const typing = e.target instanceof Element && e.target.closest('input, textarea, select, [contenteditable]')
  if (saving.value || typing) return
  const ctrl = e.ctrlKey || e.metaKey
  if (ctrl && e.key.toLowerCase() === 'z') {
    e.preventDefault()
    if (e.shiftKey) redo()
    else undo()
  } else if (ctrl && e.key.toLowerCase() === 'y') {
    e.preventDefault()
    redo()
  } else if (e.key === ' ' || e.key.toLowerCase() === 'k') {
    e.preventDefault()
    togglePlay()
  } else if (e.key.toLowerCase() === 's' && !ctrl) {
    split()
  } else if (e.key === 'Delete' || e.key === 'Backspace') {
    removeSelected()
  } else if (e.key === '[') {
    trimTo('start')
  } else if (e.key === ']') {
    trimTo('end')
  } else if (e.key === 'ArrowLeft' || e.key === 'ArrowRight') {
    e.preventDefault()
    video.value?.pause()
    const step = e.shiftKey ? 1000 : frameMs.value
    seek(currentMs.value + (e.key === 'ArrowLeft' ? -step : step))
  } else if (e.key === 'Home') {
    seek(segments.value[0]?.startMs ?? 0)
  } else if (e.key === 'End') {
    seek(segments.value.at(-1)?.endMs ?? durationMs.value)
  }
}

// ---------------------------------------------------------------------------------------------

onMounted(async () => {
  window.addEventListener('keydown', onKey)
  stageObserver = new ResizeObserver(measureStage)
  if (stage.value) stageObserver.observe(stage.value)
  offProgress = await listen<{ doneMs: number; totalMs: number }>('editor://progress', (event) => {
    const { doneMs, totalMs } = event.payload
    saveProgress.value = totalMs ? Math.min(100, (doneMs / totalMs) * 100) : 0
  })
  offCaptionEvents = await Promise.all([
    listen<{ id: string; downloaded: number; total: number | null }>('captions://download', (event) => {
      const { id, downloaded, total } = event.payload
      downloading.value = { id, percent: total ? Math.round((downloaded / total) * 100) : null }
    }),
    listen<number>('captions://progress', (event) => (transcribePercent.value = event.payload)),
  ])
  loadCaptionFonts().then(() => drawPreviewCaption(true))
  try {
    clip.value = await library.get(props.id)
    title.value = `${clip.value.title} - Edit`
    await nextTick()
    measureStage()
    loadCaptions()
    loadHighlights()
  } catch (error) {
    log('editor: clip not found', props.id, error)
    missing.value = true
  }
})

onUnmounted(() => {
  offCaptionEvents.forEach((off) => off())
  clearTimeout(persistTimer)
  window.removeEventListener('keydown', onKey)
  cancelAnimationFrame(frame)
  clearTimeout(tileTimer)
  stageObserver?.disconnect()
  stopCropDrag?.()
  offProgress?.()
})
</script>

<template>
  <div v-if="clip" class="flex h-full flex-col gap-3 p-3 sm:gap-4 sm:p-5">
    <!-- The same matrix drives the preview and the export. -->
    <svg class="absolute size-0" aria-hidden="true">
      <filter id="gr-edit-filter" color-interpolation-filters="sRGB">
        <feColorMatrix type="matrix" :values="matrixValues" />
      </filter>
      <filter v-for="p in presets" :id="`gr-preset-${p.id}`" :key="p.id" color-interpolation-filters="sRGB">
        <feColorMatrix type="matrix" :values="colorMatrix(p.adjust).join(' ')" />
      </filter>
    </svg>

    <!-- Header -->
    <header class="flex items-center gap-2 sm:gap-3">
      <button
        type="button"
        aria-label="Back"
        class="gr-fill-muted grid size-9 shrink-0 place-items-center rounded-xl transition-all active:scale-95 sm:size-10"
        @click="router.back()"
      >
        <AppIcon name="back" :size="17" :stroke="2.5" />
      </button>
      <div class="min-w-0 flex-1">
        <p class="gr-label">Edit clip</p>
        <input
          v-model="title"
          maxlength="120"
          aria-label="Name of the edited clip"
          class="-mx-1.5 w-[calc(100%+12px)] truncate rounded-lg bg-transparent px-1.5 py-0.5 text-base font-black tracking-tight outline-none hover:bg-white/[0.03] focus:bg-white/5 sm:text-xl"
        />
      </div>
      <div class="flex shrink-0 items-center gap-1.5">
        <button type="button" class="tool gr-fill-muted" :disabled="!past.length" title="Undo (Ctrl+Z)" aria-label="Undo" @click="undo">
          <AppIcon name="undo" :size="15" />
        </button>
        <button type="button" class="tool gr-fill-muted" :disabled="!future.length" title="Redo (Ctrl+Y)" aria-label="Redo" @click="redo">
          <AppIcon name="redo" :size="15" />
        </button>
        <button type="button" class="tool gr-fill-muted hidden sm:grid" :disabled="!edited" title="Start over" aria-label="Start over" @click="resetAll">
          <AppIcon name="refresh" :size="15" />
        </button>
        <button
          type="button"
          class="gr-fill-soft gr-shine flex h-9 items-center gap-2 rounded-xl px-3 text-xs font-black tracking-wide uppercase transition-all active:scale-95 disabled:opacity-50 sm:h-10 sm:px-4"
          :disabled="saving || !durationMs"
          @click="save"
        >
          <AppIcon name="check" :size="14" :stroke="2.6" />
          <span class="hidden sm:inline">Save as new clip</span>
          <span class="sm:hidden">Save</span>
        </button>
      </div>
    </header>

    <!-- Preview + tools -->
    <div class="flex min-h-0 flex-1 flex-col gap-3 lg:flex-row lg:gap-4">
      <div ref="stage" class="relative min-h-[180px] flex-1 overflow-hidden rounded-2xl bg-black">
        <video
          ref="video"
          :src="videoSrc(clip)"
          class="absolute inset-0 size-full object-contain"
          :style="{ filter: isNeutral(adjust) ? 'none' : 'url(#gr-edit-filter)' }"
          preload="auto"
          playsinline
          @loadedmetadata="onMetadata"
          @loadeddata="drawPresetTiles"
          @seeked="drawPresetTiles"
          @play="onPlay"
          @pause="onPause"
          @click="togglePlay"
        />
        <!-- Captions preview, over exactly the part of the frame that gets saved. -->
        <canvas
          v-show="captions.enabled && words.length"
          ref="captionCanvas"
          class="pointer-events-none absolute z-10"
          :style="{ left: `${previewBox.left}px`, top: `${previewBox.top}px`, width: `${previewBox.width}px`, height: `${previewBox.height}px` }"
        />
        <!-- Crop frame: everything outside it is dimmed and won't be saved. -->
        <div
          v-if="cropStyle"
          class="crop-frame absolute cursor-move rounded-sm ring-2 ring-white/90"
          :style="cropStyle"
          @pointerdown.prevent="dragCrop"
        >
          <div class="pointer-events-none absolute inset-0 grid grid-cols-3 grid-rows-3">
            <span v-for="i in 9" :key="i" class="border border-white/15" />
          </div>
          <span class="absolute top-2 left-2 rounded-md bg-black/60 px-1.5 py-0.5 text-[10px] font-black text-white">{{ crop.aspect }}</span>
        </div>
        <button
          v-if="!playing"
          type="button"
          class="absolute inset-0 m-auto grid size-14 place-items-center rounded-full bg-black/45 text-white backdrop-blur-sm transition hover:bg-black/60"
          aria-label="Play"
          @click="togglePlay"
        >
          <AppIcon name="play" :size="22" filled />
        </button>
      </div>

      <aside class="gr-card flex max-h-[42%] shrink-0 flex-col rounded-2xl lg:max-h-none lg:w-[320px]">
        <div role="tablist" class="flex gap-1 border-b border-white/[0.06] p-1.5">
          <button
            v-for="t in tabs"
            :key="t.id"
            type="button"
            role="tab"
            :aria-selected="tab === t.id"
            class="flex-1 rounded-lg px-2 py-1.5 text-xs font-bold transition"
            :class="tab === t.id ? 'gr-fill-soft text-white' : 'text-stone-400 hover:text-white'"
            @click="tab = t.id"
          >
            {{ t.label }}
          </button>
        </div>

        <div class="min-h-0 flex-1 overflow-y-auto p-3.5">
          <!-- Filters -->
          <div v-if="tab === 'filters'" class="grid grid-cols-3 gap-2 lg:grid-cols-2">
            <button
              v-for="p in presets"
              :key="p.id"
              type="button"
              class="group overflow-hidden rounded-xl text-left ring-2 transition"
              :class="presetId === p.id ? 'ring-[rgb(var(--accent-tint-rgb))]' : 'ring-transparent hover:ring-white/20'"
              @click="applyPreset(p.id)"
            >
              <canvas
                :ref="(el) => (tileCanvases[p.id] = el as HTMLCanvasElement)"
                width="160"
                height="90"
                class="block aspect-video w-full bg-black/40"
                :style="{ filter: `url(#gr-preset-${p.id})` }"
              />
              <span class="block px-2 py-1 text-[11px] font-bold" :class="presetId === p.id ? 'text-white' : 'text-stone-400'">{{ p.label }}</span>
            </button>
          </div>

          <!-- Fine-tune, under the looks -->
          <div v-if="tab === 'filters'" class="mt-5 space-y-4 border-t border-white/[0.06] pt-4">
            <p class="gr-label">Fine-tune</p>
            <label v-for="s in sliders" :key="s.key" class="block">
              <span class="mb-1 flex justify-between text-xs font-bold">
                {{ s.label }}
                <span class="text-stone-500 tabular-nums">{{ Math.round(adjust[s.key] * 100) }}</span>
              </span>
              <input
                type="range"
                class="slider"
                :min="s.min"
                max="1"
                step="0.01"
                :value="adjust[s.key]"
                @input="onSlider(s.key, Number(($event.target as HTMLInputElement).value))"
                @change="endDrag"
                @dblclick="onSlider(s.key, 0); endDrag()"
              />
            </label>
            <p class="text-[11px] text-stone-500">Double-click a slider to reset it.</p>
          </div>

          <!-- Crop -->
          <div v-else-if="tab === 'crop'" class="space-y-2">
            <button
              v-for="a in aspects"
              :key="a.id"
              type="button"
              class="flex w-full items-center gap-3 rounded-xl px-3 py-2.5 text-left transition"
              :class="crop.aspect === a.id ? 'gr-fill-soft text-white' : 'gr-fill-muted text-stone-300'"
              @click="setAspect(a.id)"
            >
              <span
                class="shrink-0 rounded-[3px] border-2 border-current opacity-80"
                :style="{
                  width: `${a.id === '9:16' ? 12 : a.id === '4:5' ? 16 : a.id === '1:1' ? 18 : 26}px`,
                  height: `${a.id === 'original' ? 15 : a.id === '1:1' ? 18 : 20}px`,
                }"
              />
              <span class="min-w-0 flex-1">
                <span class="block text-sm font-bold">{{ a.label }}</span>
                <span class="block text-[11px] text-stone-500">{{ a.hint }}</span>
              </span>
            </button>
            <p v-if="crop.aspect !== 'original'" class="pt-1 text-[11px] text-stone-500">Drag the frame on the video to choose what stays in.</p>
          </div>

          <!-- Captions -->
          <div v-else-if="tab === 'captions'" class="space-y-4">
            <template v-if="!anyModelInstalled">
              <p class="text-xs leading-relaxed text-stone-400">
                Captions are made on your PC with Whisper, so your clip never leaves it. Pick a model for the one-time download:
              </p>
              <button
                v-for="m in captionModels"
                :key="m.id"
                type="button"
                class="gr-fill-muted flex w-full items-center gap-3 rounded-xl px-3 py-2.5 text-left transition disabled:opacity-50"
                :disabled="!!downloading"
                @click="downloadModel(m.id)"
              >
                <span class="min-w-0 flex-1">
                  <span class="block text-sm font-bold">{{ m.label }} <span class="font-semibold text-stone-500">· {{ m.sizeMb }} MB</span></span>
                  <span class="block text-[11px] text-stone-500">{{ m.hint }}</span>
                </span>
                <AppIcon name="upload" :size="15" class="rotate-180 text-stone-400" />
              </button>
            </template>

            <template v-else>
              <div class="grid grid-cols-2 gap-2">
                <div>
                  <span class="mb-1 block text-[11px] font-bold text-stone-400">Language</span>
                  <SelectMenu v-model="captionLanguage" size="sm" label="Caption language" :options="languages.map((l) => ({ value: l.id, label: l.label }))" />
                </div>
                <div>
                  <span class="mb-1 block text-[11px] font-bold text-stone-400">Model</span>
                  <SelectMenu
                    v-model="captionModel"
                    size="sm"
                    label="Caption model"
                    :options="captionModels.map((m) => ({ value: m.id, label: m.label, hint: m.installed ? undefined : `${m.sizeMb} MB` }))"
                  />
                </div>
              </div>
              <button
                v-if="selectedModel && !selectedModel.installed"
                type="button"
                class="gr-fill-muted flex h-10 w-full items-center justify-center gap-2 rounded-xl text-xs font-bold disabled:opacity-50"
                :disabled="!!downloading"
                @click="downloadModel(selectedModel.id)"
              >
                Download {{ selectedModel.label }} ({{ selectedModel.sizeMb }} MB)
              </button>
              <button
                v-else
                type="button"
                class="gr-fill-soft gr-shine flex h-10 w-full items-center justify-center gap-2 rounded-xl text-xs font-black tracking-wide uppercase disabled:opacity-60"
                :disabled="transcribing"
                @click="makeCaptions"
              >
                <AppIcon name="comment" :size="14" :class="{ 'animate-pulse': transcribing }" />
                {{ transcribing ? `Listening… ${transcribePercent}%` : hasTranscript ? 'Redo captions' : 'Make captions' }}
              </button>
            </template>

            <div v-if="downloading" class="space-y-1.5">
              <p class="text-[11px] font-bold text-stone-400">Downloading {{ captionModels.find((m) => m.id === downloading?.id)?.label }} model{{ downloading.percent === null ? '…' : ` · ${downloading.percent}%` }}</p>
              <div class="h-1.5 overflow-hidden rounded-full bg-white/[0.08]">
                <div class="h-full rounded-full bg-[rgb(var(--accent-tint-rgb))] transition-[width]" :style="{ width: `${downloading.percent ?? 5}%` }" />
              </div>
            </div>
            <p v-if="captionError" class="rounded-xl bg-white/[0.04] px-3 py-2 text-xs text-stone-300">{{ captionError }}</p>

            <template v-if="words.length">
              <label class="flex items-center justify-between gap-3 text-xs font-bold">
                Show captions
                <input type="checkbox" class="size-4 accent-[rgb(var(--accent-tint-rgb))]" :checked="captions.enabled" @change="setCaption('enabled', !captions.enabled)" />
              </label>

              <div class="grid grid-cols-3 gap-1.5">
                <button
                  v-for="(def, id) in captionStyles"
                  :key="id"
                  type="button"
                  class="rounded-xl px-2 py-2 text-center transition"
                  :class="captions.style === id ? 'gr-fill-soft text-white' : 'gr-fill-muted text-stone-300'"
                  :title="def.hint"
                  @click="setCaption('style', id as CaptionStyle)"
                >
                  <span class="block text-xs font-black" :style="{ color: def.highlight ?? def.color }">{{ def.label }}</span>
                </button>
              </div>
              <div class="grid grid-cols-3 gap-1.5">
                <button
                  v-for="pos in captionPositions"
                  :key="pos.id"
                  type="button"
                  class="rounded-xl px-2 py-1.5 text-xs font-bold transition"
                  :class="captions.position === pos.id ? 'gr-fill-soft text-white' : 'gr-fill-muted text-stone-400'"
                  @click="setCaption('position', pos.id)"
                >
                  {{ pos.label }}
                </button>
              </div>
              <label class="block">
                <span class="mb-1 flex justify-between text-xs font-bold">
                  Size
                  <span class="text-stone-500 tabular-nums">{{ Math.round(captions.size * 100) }}%</span>
                </span>
                <input
                  type="range"
                  class="slider"
                  min="0.6"
                  max="1.6"
                  step="0.05"
                  :value="captions.size"
                  @input="beginDrag(); captions.size = Number(($event.target as HTMLInputElement).value)"
                  @change="endDrag"
                />
              </label>

              <div>
                <p class="gr-label mb-2">Captions · click to jump, type to fix</p>
                <ul class="space-y-1.5">
                  <li
                    v-for="(cue, i) in cues"
                    :key="`${cue.first}-${cue.startMs}`"
                    class="group flex items-center gap-2 rounded-lg px-1.5 py-1 transition"
                    :class="currentMs >= cue.startMs && currentMs < cue.endMs ? 'bg-[rgb(var(--accent-rgb)/0.14)]' : 'hover:bg-white/[0.03]'"
                  >
                    <button type="button" class="w-10 shrink-0 text-left text-[10px] font-bold text-stone-500 tabular-nums" @click="seek(cue.startMs)">
                      {{ formatClock(cue.startMs) }}
                    </button>
                    <input
                      :value="cue.words.map((w) => w.text).join(' ')"
                      class="min-w-0 flex-1 rounded-md bg-transparent px-1 py-0.5 text-xs outline-none focus:bg-white/5"
                      aria-label="Caption text"
                      @focus="seek(cue.startMs)"
                      @change="editCue(i, ($event.target as HTMLInputElement).value)"
                      @keydown.enter="($event.target as HTMLInputElement).blur()"
                    />
                    <button
                      type="button"
                      class="grid size-6 shrink-0 place-items-center rounded-md text-stone-500 opacity-0 transition group-hover:opacity-100 hover:text-white"
                      aria-label="Remove caption"
                      @click="removeCue(i)"
                    >
                      <AppIcon name="close" :size="12" />
                    </button>
                  </li>
                </ul>
              </div>
            </template>
          </div>

          <!-- Highlights -->
          <div v-else-if="tab === 'highlights'" class="space-y-3">
            <p v-if="!highlights" class="text-xs leading-relaxed text-stone-400">
              Finds the best moments by listening to the clip: gunfights, explosions and loud action, plus laughs and hype
              like “let’s go” when the clip has captions. Long recordings are checked for you after they’re saved.
            </p>
            <button
              type="button"
              class="gr-fill-soft gr-shine flex h-10 w-full items-center justify-center gap-2 rounded-xl text-xs font-black tracking-wide uppercase disabled:opacity-60"
              :disabled="scanning"
              @click="findHighlights"
            >
              <AppIcon name="sparkle" :size="14" :class="{ 'animate-pulse': scanning }" />
              {{ scanning ? 'Listening…' : highlights ? 'Look again' : 'Find highlights' }}
            </button>
            <p v-if="highlights && !highlights.usedSpeech" class="text-[11px] text-stone-500">
              Tip: make captions first and highlights also pick up laughs and hype.
            </p>

            <template v-if="highlights">
              <p v-if="!highlights.moments.length" class="rounded-xl bg-white/[0.04] px-3 py-2.5 text-xs text-stone-300">
                Nothing stood out: the action in this clip is pretty even.
              </p>
              <div v-else class="space-y-2">
                <div
                  v-for="(m, i) in highlights.moments"
                  :key="`${m.startMs}-${i}`"
                  class="rounded-xl border border-white/[0.06] bg-white/[0.03] p-2.5"
                >
                  <div class="mb-1.5 flex items-center gap-2">
                    <span class="grid size-6 shrink-0 place-items-center rounded-lg bg-[rgb(var(--accent-rgb)/0.2)] text-[11px] font-black text-[rgb(var(--accent-tint-rgb))]">{{ i + 1 }}</span>
                    <button type="button" class="text-xs font-bold tabular-nums hover:text-white" @click="previewMoment(m)">
                      {{ formatClock(m.startMs) }} – {{ formatClock(m.endMs) }}
                    </button>
                    <span class="ml-auto h-1.5 w-14 overflow-hidden rounded-full bg-white/[0.08]" :title="`Strength ${m.score}`">
                      <span class="block h-full rounded-full bg-[rgb(var(--accent-tint-rgb))]" :style="{ width: `${m.score}%` }" />
                    </span>
                  </div>
                  <div class="mb-2 flex flex-wrap gap-1">
                    <span v-for="r in m.reasons" :key="r" class="rounded-md bg-white/[0.06] px-1.5 py-0.5 text-[10px] font-bold text-stone-300">{{ r }}</span>
                  </div>
                  <div class="grid grid-cols-3 gap-1.5">
                    <button type="button" class="mini gr-fill-muted" @click="previewMoment(m)"><AppIcon name="play" :size="11" filled /> Play</button>
                    <button type="button" class="mini gr-fill-muted" @click="keepOnly(m)">Keep only</button>
                    <button type="button" class="mini gr-fill-soft" :disabled="saving" @click="saveMoments([m])">Save clip</button>
                  </div>
                </div>
                <button
                  v-if="highlights.moments.length > 1"
                  type="button"
                  class="gr-fill-muted flex h-9 w-full items-center justify-center gap-2 rounded-xl text-xs font-bold disabled:opacity-50"
                  :disabled="saving"
                  @click="saveMoments(highlights.moments)"
                >
                  Save all {{ highlights.moments.length }} as clips
                </button>
                <p class="text-[11px] text-stone-500">Saved highlights use this clip’s look, crop and captions.</p>
              </div>
            </template>
          </div>

          <!-- Audio -->
          <div v-else class="space-y-4">
            <label class="block">
              <span class="mb-1 flex justify-between text-xs font-bold">
                Volume
                <span class="text-stone-500 tabular-nums">{{ muted ? 'Muted' : `${Math.round(volume * 100)}%` }}</span>
              </span>
              <input
                type="range"
                class="slider"
                min="0"
                max="2"
                step="0.05"
                :value="volume"
                :disabled="muted"
                @input="beginDrag(); volume = Number(($event.target as HTMLInputElement).value)"
                @change="endDrag"
              />
            </label>
            <button
              type="button"
              class="flex w-full items-center justify-center gap-2 rounded-xl px-3 py-2.5 text-sm font-bold transition"
              :class="muted ? 'gr-fill-soft text-white' : 'gr-fill-muted text-stone-300'"
              @click="record(); muted = !muted"
            >
              <AppIcon :name="muted ? 'mute' : 'volume'" :size="15" />
              {{ muted ? 'Sound off' : 'Mute the clip' }}
            </button>
            <p class="text-[11px] text-stone-500">Above 100% is applied when you save; the preview tops out at 100%.</p>
          </div>
        </div>
      </aside>
    </div>

    <!-- Transport + timeline -->
    <section class="gr-card rounded-2xl p-3 sm:p-4">
      <div class="mb-3 flex flex-wrap items-center gap-1.5 sm:gap-2">
        <button type="button" class="tool gr-fill-muted" :aria-label="playing ? 'Pause' : 'Play'" title="Play / pause (Space)" @click="togglePlay">
          <AppIcon :name="playing ? 'pause' : 'play'" :size="15" filled />
        </button>
        <span class="mr-auto pl-1 text-xs font-bold text-stone-300 tabular-nums">
          {{ formatClock(currentMs) }}
          <span class="text-stone-500">· edit {{ formatClock(outputMs) }}</span>
        </span>
        <button type="button" class="chip gr-fill-muted" title="Trim the section to start here ( [ )" @click="trimTo('start')">[ Start</button>
        <button type="button" class="chip gr-fill-muted" title="Split at the playhead (S)" @click="split">
          <AppIcon name="scissors" :size="13" /> Split
        </button>
        <button type="button" class="chip gr-fill-muted" title="Trim the section to end here ( ] )" @click="trimTo('end')">End ]</button>
        <button type="button" class="chip gr-fill-muted" :disabled="segments.length <= 1" title="Remove the selected section (Delete)" @click="removeSelected">
          <AppIcon name="trash" :size="13" /> Remove
        </button>
      </div>

      <EditorTimeline
        v-if="durationMs"
        :src="videoSrc(clip)"
        :duration-ms="durationMs"
        :segments="segments"
        :selected="selected"
        :current-ms="currentMs"
        :moments="highlights?.moments ?? []"
        :intensity="highlights?.intensity ?? []"
        @moment="(i) => highlights && previewMoment(highlights.moments[i])"
        @seek="seek"
        @select="selected = $event"
        @resize="onResize"
      />
      <p class="mt-2 hidden text-[11px] text-stone-500 sm:block">
        Space play · S split · Delete remove section · [ ] trim to playhead · ← → step a frame (Shift: 1s) · Ctrl+Z undo
      </p>
    </section>

    <!-- Saving -->
    <Transition name="fade">
      <div v-if="saving" class="fixed inset-0 z-50 grid place-items-center bg-black/60 backdrop-blur-sm">
        <div class="gr-surface w-[min(360px,calc(100%-32px))] rounded-3xl p-6 text-center">
          <p class="mb-1 font-black">{{ saveLabel }}</p>
          <p class="mb-4 text-xs text-stone-400">{{ Math.round(saveProgress) }}% · the original clip stays as it is</p>
          <div class="mb-5 h-2 overflow-hidden rounded-full bg-white/[0.08]">
            <div class="h-full rounded-full bg-[rgb(var(--accent-tint-rgb))] transition-[width] duration-200" :style="{ width: `${saveProgress}%` }" />
          </div>
          <button type="button" class="gr-fill-muted rounded-xl px-4 py-2 text-xs font-bold" @click="cancelSave">Cancel</button>
        </div>
      </div>
    </Transition>
  </div>

  <div v-else-if="missing" class="grid h-full place-items-center p-6 text-center">
    <div class="gr-surface max-w-sm rounded-3xl px-8 py-7">
      <p class="mb-1 font-black">Clip not found</p>
      <p class="mb-5 text-sm text-stone-400">It may have been deleted or moved.</p>
      <RouterLink :to="{ name: 'library' }" class="gr-fill-soft gr-shine inline-block rounded-xl px-5 py-2.5 text-sm font-bold">Back to clips</RouterLink>
    </div>
  </div>
</template>

<style scoped>
@reference '../style.css';

.tool {
  @apply grid size-9 place-items-center rounded-xl text-stone-200 transition-all active:scale-95 disabled:opacity-35 sm:size-10;
}
.chip {
  @apply flex h-8 items-center gap-1.5 rounded-lg px-2.5 text-[11px] font-bold text-stone-200 transition-all active:scale-95 disabled:opacity-35;
}
.slider {
  @apply w-full;
  accent-color: rgb(var(--accent-tint-rgb));
}
.mini {
  @apply flex h-7 items-center justify-center gap-1 rounded-lg text-[10px] font-bold text-stone-200 transition active:scale-95 disabled:opacity-50;
}
.crop-frame {
  box-shadow: 0 0 0 100vmax rgb(0 0 0 / 0.62);
}
.fade-enter-active,
.fade-leave-active {
  transition: opacity 180ms ease;
}
.fade-enter-from,
.fade-leave-to {
  opacity: 0;
}
</style>
