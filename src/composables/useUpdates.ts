import { computed, ref } from 'vue'
import { invoke } from '@tauri-apps/api/core'
import { listen } from '@tauri-apps/api/event'
import { getVersion } from '@tauri-apps/api/app'
import { log } from '@/config'

export interface UpdateInfo {
  current: string
  version: string
  notes: string | null
  date: string | null
}

/** Mirrors `updates::UpdateStatus`. The backend checks on its own shortly after launch and every 30 minutes. */
interface UpdateStatus {
  available: UpdateInfo | null
  lastChecked: number | null
  nextCheck: number | null
  checking: boolean
  error: string | null
}

interface Progress {
  downloaded: number
  total: number | null
  phase: 'downloading' | 'installing'
}

const version = ref('')
const status = ref<UpdateStatus>({ available: null, lastChecked: null, nextCheck: null, checking: false, error: null })
const progress = ref<Progress | null>(null)
const installing = ref(false)
const installError = ref<string | null>(null)
let started = false

/** "Check now": the same check the schedule runs; the result arrives as a status event too. */
async function check() {
  if (status.value.checking || installing.value) return
  try {
    await invoke('check_update')
  } catch (e) {
    // Offline, no release yet, GitHub down: shown as a hint, not worth interrupting anyone over.
    log('update check failed', e)
  }
}

/** Downloads, installs and relaunches. Only returns if something went wrong. */
async function install() {
  if (installing.value || !status.value.available) return
  installing.value = true
  installError.value = null
  progress.value = { downloaded: 0, total: null, phase: 'downloading' }
  try {
    await invoke('install_update')
  } catch (e) {
    installError.value = String(e)
    log('update install failed', e)
    installing.value = false
    progress.value = null
  }
}

/** Follows the backend's update status once per window. */
function start() {
  if (started) return
  started = true
  getVersion().then((v) => (version.value = v))
  listen<Progress>('updater://progress', (event) => (progress.value = event.payload))
  listen<UpdateStatus>('updater://status', (event) => (status.value = event.payload))
  invoke<UpdateStatus>('update_status').then((s) => (status.value = s))
}

export function useUpdates() {
  return {
    version,
    status,
    available: computed(() => status.value.available),
    checking: computed(() => status.value.checking),
    lastChecked: computed(() => (status.value.lastChecked ? new Date(status.value.lastChecked) : null)),
    nextCheck: computed(() => (status.value.nextCheck ? new Date(status.value.nextCheck) : null)),
    progress,
    installing,
    error: computed(() => installError.value ?? status.value.error),
    /** 0–100 while downloading, null when the size is unknown or not downloading. */
    percent: computed(() => {
      const p = progress.value
      return p?.phase === 'downloading' && p.total ? Math.min(100, Math.round((p.downloaded / p.total) * 100)) : null
    }),
    check,
    install,
    start,
  }
}
