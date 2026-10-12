import { computed } from 'vue'
import { useSettings, type Friend } from './useSettings'
import { fetchHost, resolveInvite } from '@/p2p/host'

/** People whose posted clips appear in your Feed, streamed from their PCs. Stored in settings. */
export function useFriends() {
  const { settings, save } = useSettings()

  /** Validates the link by asking their PC who it is, so a typo fails here rather than in the Feed. */
  async function add(link: string): Promise<Friend> {
    const host = await resolveInvite(link)
    if (!host) throw new Error('That doesn’t look like a GetRekt invite link, or that PC hasn’t been seen in a while.')
    const info = await fetchHost(host)
    if (info.id === settings.value.clientId) throw new Error('That’s your own invite link.')
    const friend: Friend = { id: info.id, name: info.name, baseUrl: host.baseUrl, key: host.key }
    await save({ friends: [...settings.value.friends.filter((f) => f.id !== friend.id), friend] })
    return friend
  }

  /** Their PC moved, which happens on every restart when their link goes through a tunnel. */
  async function rememberAddress(id: string, baseUrl: string) {
    if (!settings.value.friends.some((f) => f.id === id && f.baseUrl !== baseUrl)) return
    await save({ friends: settings.value.friends.map((f) => (f.id === id ? { ...f, baseUrl } : f)) })
  }

  async function remove(id: string) {
    await save({ friends: settings.value.friends.filter((f) => f.id !== id) })
  }

  return { friends: computed(() => settings.value.friends), add, remove, rememberAddress }
}
