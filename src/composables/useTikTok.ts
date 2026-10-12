import { ref } from 'vue'
import { invoke } from '@tauri-apps/api/core'
import { listen } from '@tauri-apps/api/event'
import { log } from '@/config'

export interface TikTokStatus {
  /** This build has a TikTok client; without one the feature stays hidden. */
  available: boolean
  connected: boolean
  name: string | null
}

/** What the creator allows; TikTok requires showing these before a Direct Post. */
export interface TikTokCreator {
  nickname: string
  username: string
  avatarUrl: string
  privacyOptions: string[]
  commentDisabled: boolean
  duetDisabled: boolean
  stitchDisabled: boolean
  maxDurationSec: number
}

export interface TikTokPosted {
  publishId: string
  /** "inbox" (draft waiting in TikTok), "published", or "processing". */
  state: string
}

/** TikTok's privacy levels, in its own words. */
export const privacyLabels: Record<string, string> = {
  PUBLIC_TO_EVERYONE: 'Everyone',
  MUTUAL_FOLLOW_FRIENDS: 'Friends',
  FOLLOWER_OF_CREATOR: 'Followers',
  SELF_ONLY: 'Only me',
}

const status = ref<TikTokStatus | null>(null)
const connecting = ref(false)
/** TikTok's sign-in link while a sign-in waits, for pasting into another browser. */
const signInUrl = ref<string | null>(null)
let loaded: Promise<void> | undefined

function load() {
  loaded ??= (async () => {
    await listen<string>('tiktok://signin', (event) => (signInUrl.value = event.payload))
    status.value = await invoke<TikTokStatus>('tiktok_status')
  })().catch((e) => log('tiktok status failed', e))
  return loaded
}

async function connect() {
  connecting.value = true
  try {
    status.value = await invoke<TikTokStatus>('tiktok_connect')
  } finally {
    connecting.value = false
    signInUrl.value = null
  }
}

function cancel() {
  return invoke('tiktok_cancel_connect')
}

async function disconnect() {
  status.value = await invoke<TikTokStatus>('tiktok_disconnect')
}

export function useTikTok() {
  return { status, connecting, signInUrl, load, connect, cancel, disconnect }
}
