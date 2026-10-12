import { computed, ref } from 'vue'
import { invoke } from '@tauri-apps/api/core'
import { listen } from '@tauri-apps/api/event'
import { setIdentity } from '@/p2p/connection'
import { inviteLink, type HostRef } from '@/p2p/host'
import { log } from '@/config'

export type TunnelState =
  | { state: 'off' }
  /** First run only: fetching the helper that carries the connection. */
  | { state: 'fetching' }
  | { state: 'starting' }
  | { state: 'open'; url: string }
  | { state: 'failed'; message: string }

export type UpnpState =
  | { state: 'off' }
  | { state: 'working' }
  | { state: 'open'; externalIp: string }
  | { state: 'failed'; message: string }

export interface ShareStatus {
  running: boolean
  sharing: boolean
  port: number
  key: string
  clientId: string
  name: string
  localUrl: string | null
  lanUrl: string | null
  publicUrl: string | null
  /** An invite link that survives restarts, once the phonebook knows this PC's address. */
  durableUrl: string | null
  upnp: UpnpState
  tunnel: TunnelState
  error: string | null
}

const status = ref<ShareStatus | null>(null)
let started: Promise<void> | undefined

function apply(next: ShareStatus) {
  status.value = next
  setIdentity({ clientId: next.clientId, name: next.name })
}

/** Loads once per window and follows backend updates (UPnP finishing, key resets) for its lifetime. */
function load() {
  started ??= (async () => {
    await listen<ShareStatus>('share://status', (event) => {
      log('share status', event.payload)
      apply(event.payload)
    })
    apply(await invoke<ShareStatus>('share_status'))
  })()
  return started
}

export function useSharing() {
  /** This PC's own server, for replies on your own clips. Always available, even with sharing off. */
  const localHost = computed<HostRef | null>(() =>
    status.value?.localUrl ? { baseUrl: status.value.localUrl, key: status.value.key } : null,
  )
  const publicInvite = computed(() => (status.value?.publicUrl ? inviteLink(status.value.publicUrl, status.value.key) : null))
  const lanInvite = computed(() => (status.value?.lanUrl ? inviteLink(status.value.lanUrl, status.value.key) : null))

  return {
    status,
    localHost,
    publicInvite,
    lanInvite,
    /** The link to hand out: the one that reaches everyone if we have it, the Wi-Fi one otherwise. */
    bestInvite: computed(() => status.value?.durableUrl ?? publicInvite.value ?? lanInvite.value),
    load,
    setSharing: async (enabled: boolean) => apply(await invoke<ShareStatus>('set_sharing', { enabled })),
    retry: async () => apply(await invoke<ShareStatus>('retry_sharing')),
    resetKey: async () => apply(await invoke<ShareStatus>('reset_share_key')),
  }
}
