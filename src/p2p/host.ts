import axios from 'axios'
import { isPhonebookLink, resolveDurable } from './phonebook'

/** A PC serving clips: its address plus the share key from its invite link. */
export interface HostRef {
  /** e.g. `http://203.0.113.7:47800`, no trailing slash */
  baseUrl: string
  key: string
}

/** A posted clip as another PC describes it. Never includes local file paths. */
export interface PublicClip {
  id: string
  title: string
  caption: string
  createdAt: number
  durationMs: number
  width: number
  height: number
  source: string
  isGame: boolean
  likes: number
  replies: number
  views: number
}

/** A screenshot somebody has put in their feed, as their PC describes it. */
export interface PublicShot {
  id: string
  /** The game or app it was taken in. */
  app: string
  /** What they called it. Empty means they didn't, and `app` is shown instead. */
  title: string
  caption: string
  width: number
  height: number
  createdAt: number
  likes: number
  replies: number
  views: number
}

export interface HostInfo {
  /** The host's install id */
  id: string
  name: string
  clips: PublicClip[]
  /** Screenshots in their feed. Absent on older GetRekts, which only shared clips. */
  shots?: PublicShot[]
  /** What they're up to, when they're letting friends see it. Games only, never window titles. */
  activity?: { playing: string | null; recording: boolean } | null
}

export interface Reply {
  id: string
  authorId: string
  author: string
  body: string
  sentAt: number
  isHost: boolean
}

export interface Participant {
  clientId: string
  name: string
  isHost: boolean
}

/**
 * Screenshots and clips share one list of rooms on the host, so a screenshot's is prefixed. Clip
 * ids never contain a colon, so nothing is ambiguous.
 */
export const SHOT_ROOM = 's:'

const withKey = (host: HostRef, path: string) => `${host.baseUrl}${path}?k=${encodeURIComponent(host.key)}`

export const clipVideoUrl = (host: HostRef, clipId: string) => withKey(host, `/api/clips/${encodeURIComponent(clipId)}/video`)
export const clipThumbUrl = (host: HostRef, clipId: string) => withKey(host, `/api/clips/${encodeURIComponent(clipId)}/thumb`)
export const shotImageUrl = (host: HostRef, shotId: string) => withKey(host, `/api/shots/${encodeURIComponent(shotId)}/image`)
export const shotThumbUrl = (host: HostRef, shotId: string) => withKey(host, `/api/shots/${encodeURIComponent(shotId)}/thumb`)
export const socketUrl = (host: HostRef) => withKey(host, '/ws').replace(/^http/, 'ws')
export const inviteLink = (baseUrl: string, key: string) => `${baseUrl}/?k=${encodeURIComponent(key)}`
export const hostKey = (host: HostRef) => `${host.baseUrl}#${host.key}`

/**
 * Accepts an invite link as copied from GetRekt, e.g. `http://1.2.3.4:47800/?k=abc`. A phonebook
 * link is rejected here: it names a PC rather than an address, so it has to be looked up first.
 */
export function parseInvite(link: string): HostRef | null {
  try {
    const url = new URL(link.trim())
    const key = url.searchParams.get('k')
    if (!/^https?:$/.test(url.protocol) || !key || isPhonebookLink(link)) return null
    return { baseUrl: url.origin, key }
  } catch {
    return null
  }
}

/** Either kind of invite link, resolved to somewhere we can actually talk to. */
export async function resolveInvite(link: string): Promise<HostRef | null> {
  return parseInvite(link) ?? (await resolveDurable(link))
}

export class HostError extends Error {
  constructor(
    message: string,
    readonly kind: 'offline' | 'unauthorized' | 'bad-response',
  ) {
    super(message)
  }
}

/** Who a host is and what they've posted. Friends' PCs can be off, so this always times out. */
export async function fetchHost(host: HostRef, timeoutMs = 5000): Promise<HostInfo> {
  try {
    // The key goes in a header, not cookies: every host is a different origin and nothing is logged in.
    const { data } = await axios.get<HostInfo>(`${host.baseUrl}/api/host`, {
      headers: { 'x-getrekt-key': host.key },
      timeout: timeoutMs,
      withCredentials: false,
    })
    return data
  } catch (error) {
    const status = axios.isAxiosError(error) ? error.response?.status : undefined
    if (status === 401) throw new HostError('This invite link was reset or is wrong.', 'unauthorized')
    if (status) throw new HostError(`Their PC answered with ${status}.`, 'bad-response')
    throw new HostError('Their PC is offline or unreachable.', 'offline')
  }
}
