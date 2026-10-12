import axios from 'axios'
import { log } from '@/config'
import type { HostRef } from './host'

/**
 * Where GetRekt PCs say they can be reached. A tunnel address changes every restart, so an invite
 * link points here and this points at the PC. Only addresses live here; clips, replies and the
 * invite key never pass through it.
 */
export const PHONEBOOK = 'https://s.grkt.workers.dev'

/** The id a PC is listed under: the front of its install id, kept short so links stay short. */
export const idFor = (clientId: string) => clientId.replace(/-/g, '').toLowerCase().slice(0, 12)

export const isPhonebookLink = (link: string) => {
  try {
    return new URL(link.trim()).origin === PHONEBOOK
  } catch {
    return false
  }
}

/** Reads `<phonebook>/<id>?k=<key>` back into the two things that matter. */
export function parseDurableInvite(link: string): { id: string; key: string } | null {
  try {
    const url = new URL(link.trim())
    if (url.origin !== PHONEBOOK) return null
    const [id] = url.pathname.split('/').filter(Boolean)
    const key = url.searchParams.get('k')
    return id && /^[a-f0-9]{8,32}$/.test(id) && key ? { id, key } : null
  } catch {
    return null
  }
}

/** Where that PC says it is now, or null if it hasn't been seen for a fortnight. */
export async function lookup(clientId: string, timeoutMs = 5000): Promise<string | null> {
  try {
    const { data } = await axios.get<{ url: string }>(`${PHONEBOOK}/a/${idFor(clientId)}`, { timeout: timeoutMs, withCredentials: false })
    return data.url ?? null
  } catch (error) {
    log('phonebook lookup failed', clientId, error)
    return null
  }
}

/** The host a durable invite points at right now. */
export async function resolveDurable(link: string): Promise<HostRef | null> {
  const parsed = parseDurableInvite(link)
  if (!parsed) return null
  const baseUrl = await lookup(parsed.id)
  return baseUrl ? { baseUrl, key: parsed.key } : null
}
