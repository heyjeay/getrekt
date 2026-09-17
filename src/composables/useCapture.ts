import { computed, ref } from 'vue'
import { invoke } from '@tauri-apps/api/core'
import { log } from '@/config'
import { useSettings, type CaptureTarget } from './useSettings'

export interface Source {
  kind: 'display' | 'window'
  title: string
  process: string
  index: number | null
  isGame: boolean
  primary: boolean
  minimized: boolean
  width: number
  height: number
}

const sources = ref<Source[]>([])
const detected = ref<Source | null>(null)
const scanning = ref(false)

/** Enumerating windows touches every process, so only do it when the picker asks. */
async function scan() {
  scanning.value = true
  try {
    const [list, game] = await Promise.all([invoke<Source[]>('list_sources'), invoke<Source | null>('detect_source')])
    sources.value = list
    detected.value = game
    log('sources', list.length, 'detected', game?.title)
  } finally {
    scanning.value = false
  }
}

export function isSelected(source: Source, target: CaptureTarget) {
  if (source.kind === 'display') return target.mode === 'display' && target.index === source.index
  return target.mode === 'window' && target.process === source.process && target.title === source.title
}

export function targetFor(source: Source): CaptureTarget {
  return source.kind === 'display'
    ? { mode: 'display', index: source.index ?? 1 }
    : { mode: 'window', process: source.process, title: source.title }
}

export function useCapture() {
  const { settings } = useSettings()
  const label = computed(() => {
    const t = settings.value.target
    if (t.mode === 'auto') return detected.value ? detected.value.title : 'Auto detect'
    if (t.mode === 'display') return `Display ${t.index}`
    return t.title
  })

  return {
    sources,
    detected,
    scanning,
    label,
    displays: computed(() => sources.value.filter((s) => s.kind === 'display')),
    games: computed(() => sources.value.filter((s) => s.kind === 'window' && s.isGame)),
    windows: computed(() => sources.value.filter((s) => s.kind === 'window' && !s.isGame)),
    scan,
  }
}
