import { ref } from 'vue'
import { setIdentity } from '@/p2p/connection'
import { fetchHost, HostError, type HostInfo, type HostRef } from '@/p2p/host'

const IDENTITY_KEY = 'getrekt.viewer'
const HOST_KEY = 'getrekt.key'

function stored(storage: Storage, key: string): string | null {
  try {
    return storage.getItem(key)
  } catch {
    return null
  }
}

function store(storage: Storage, key: string, value: string) {
  try {
    storage.setItem(key, value)
  } catch {
    // Private windows can refuse storage; the page still works for this visit.
  }
}

/** The share key arrives as `?k=` on the invite link. Keep it for this tab so reloads still work. */
function readKey() {
  const fromUrl = new URLSearchParams(location.search).get('k')
  if (fromUrl) store(sessionStorage, HOST_KEY, fromUrl)
  return fromUrl ?? stored(sessionStorage, HOST_KEY) ?? ''
}

function readIdentity() {
  try {
    const saved = JSON.parse(stored(localStorage, IDENTITY_KEY) ?? 'null')
    if (saved?.clientId && saved?.name) return saved as { clientId: string; name: string }
  } catch {
    // fall through to a fresh identity
  }
  const identity = { clientId: crypto.randomUUID(), name: `Viewer ${Math.floor(1000 + Math.random() * 9000)}` }
  store(localStorage, IDENTITY_KEY, JSON.stringify(identity))
  return identity
}

const host: HostRef = { baseUrl: location.origin, key: readKey() }
const identity = ref(readIdentity())
const info = ref<HostInfo | null>(null)
const problem = ref<HostError['kind'] | 'missing-key' | null>(host.key ? null : 'missing-key')
const loading = ref(false)

setIdentity(identity.value)

async function load() {
  if (!host.key) return
  loading.value = true
  try {
    info.value = await fetchHost(host)
    problem.value = null
  } catch (error) {
    problem.value = error instanceof HostError ? error.kind : 'offline'
  } finally {
    loading.value = false
  }
}

function rename(name: string) {
  const next = name.trim().slice(0, 40)
  if (!next) return
  identity.value = { ...identity.value, name: next }
  store(localStorage, IDENTITY_KEY, JSON.stringify(identity.value))
  setIdentity(identity.value)
}

export function useWatchHost() {
  return { host, identity, info, problem, loading, load, rename }
}
