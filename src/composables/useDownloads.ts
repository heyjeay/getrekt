import axios from 'axios'
import { ref } from 'vue'
import { log } from '@/config'

const RELEASES_API = 'https://api.github.com/repos/heyjeay/getrekt_public/releases'
/** Refreshed each time Settings opens, but no more than once a minute: GitHub allows 60 unauthenticated
 *  API calls an hour per IP. */
const MIN_REFRESH_MS = 60 * 1000

interface GithubAsset {
  name: string
  download_count: number
}

interface GithubRelease {
  tag_name: string
  draft: boolean
  assets: GithubAsset[]
}

export interface DownloadStats {
  /** Installer downloads across every release: new installs plus in-app updates. */
  total: number
  latestTag: string | null
  /** Installer downloads of the newest release. */
  latest: number
  releases: number
}

const stats = ref<DownloadStats | null>(null)
const loading = ref(false)
let fetchedAt = 0

const installers = (release: GithubRelease) =>
  release.assets.filter((a) => a.name.endsWith('.exe')).reduce((sum, a) => sum + a.download_count, 0)

async function load() {
  if (loading.value || (stats.value && Date.now() - fetchedAt < MIN_REFRESH_MS)) return
  loading.value = true
  try {
    const { data } = await axios.get<GithubRelease[]>(RELEASES_API, {
      params: { per_page: 100 },
      headers: { Accept: 'application/vnd.github+json' },
      timeout: 10_000,
    })
    // The API lists newest first.
    const published = data.filter((r) => !r.draft)
    stats.value = {
      total: published.reduce((sum, r) => sum + installers(r), 0),
      latestTag: published[0]?.tag_name ?? null,
      latest: published[0] ? installers(published[0]) : 0,
      releases: published.length,
    }
    fetchedAt = Date.now()
  } catch (error) {
    // Rate limited or offline: keep whatever we showed last.
    log('download stats failed', error)
  } finally {
    loading.value = false
  }
}

export function useDownloads() {
  return { stats, loading, load }
}
