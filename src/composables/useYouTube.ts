import { ref } from 'vue'
import { invoke } from '@tauri-apps/api/core'
import { listen } from '@tauri-apps/api/event'
import { log } from '@/config'

export interface YouTubeStatus {
  /** This build has a YouTube client; without one the feature stays hidden. */
  available: boolean
  connected: boolean
  channel: string | null
}

export type YouTubePrivacy = 'public' | 'unlisted' | 'private'

export interface YouTubePosted {
  id: string
  url: string
  /** What YouTube actually set: unverified apps' uploads are kept private. */
  privacy: string
}

const status = ref<YouTubeStatus | null>(null)
const connecting = ref(false)
/** Google's sign-in link while a sign-in waits, for pasting into another browser. */
const signInUrl = ref<string | null>(null)
let loaded: Promise<void> | undefined

function load() {
  loaded ??= (async () => {
    await listen<string>('youtube://signin', (event) => (signInUrl.value = event.payload))
    status.value = await invoke<YouTubeStatus>('youtube_status')
  })().catch((e) => log('youtube status failed', e))
  return loaded
}

/** Opens Google's sign-in in the browser; resolves once it redirects back (or fails). */
async function connect() {
  connecting.value = true
  try {
    status.value = await invoke<YouTubeStatus>('youtube_connect')
  } finally {
    connecting.value = false
    signInUrl.value = null
  }
}

/** Stops waiting for the browser; `connect` then rejects with "Sign-in cancelled". */
function cancel() {
  return invoke('youtube_cancel_connect')
}

async function disconnect() {
  status.value = await invoke<YouTubeStatus>('youtube_disconnect')
}

export function useYouTube() {
  return { status, connecting, signInUrl, load, connect, cancel, disconnect }
}
