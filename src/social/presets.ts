/**
 * Share presets for each network, and the titles, captions and hashtags GetRekt writes for you.
 *
 * Everything is generated on this PC from what GetRekt already knows about the clip: the game, what
 * the smart highlights heard ("Rapid fire", "Laughter", a shouted "LET'S GO"), and the best line
 * from its captions.
 */

import type { Transcript } from '@/editor/captions'

export type PlatformId = 'tiktok' | 'shorts' | 'reels' | 'youtube' | 'discord' | 'x'

export interface Platform {
  id: PlatformId
  label: string
  /** Brand-ish accent for the card, not a logo. */
  color: string
  vertical: boolean
  /** Scale down to at most this height. */
  maxHeight?: number
  /** Longest video the network takes. */
  maxMs?: number
  /** Files must fit under this many bytes (the export aims a little lower). */
  maxBytes?: number
  uploadUrl?: string
  /** Characters allowed in the title / caption. */
  titleLimit: number
  captionLimit: number
  hint: string
}

export const platforms: Platform[] = [
  { id: 'tiktok', label: 'TikTok', color: '#25f4ee', vertical: true, maxMs: 10 * 60_000, uploadUrl: 'https://www.tiktok.com/tiktokstudio/upload', titleLimit: 150, captionLimit: 2200, hint: '9:16 vertical, up to 10 min' },
  { id: 'shorts', label: 'YouTube Shorts', color: '#ff0033', vertical: true, maxMs: 3 * 60_000, uploadUrl: 'https://studio.youtube.com/', titleLimit: 100, captionLimit: 5000, hint: '9:16 vertical, up to 3 min' },
  { id: 'reels', label: 'Instagram Reels', color: '#e1306c', vertical: true, maxMs: 3 * 60_000, uploadUrl: 'https://www.instagram.com/', titleLimit: 150, captionLimit: 2200, hint: '9:16 vertical, up to 3 min' },
  { id: 'youtube', label: 'YouTube', color: '#ff4e45', vertical: false, uploadUrl: 'https://studio.youtube.com/', titleLimit: 100, captionLimit: 5000, hint: 'Full frame, any length' },
  { id: 'discord', label: 'Discord', color: '#5865f2', vertical: false, maxHeight: 720, maxBytes: 10 * 1024 * 1024, titleLimit: 200, captionLimit: 2000, hint: '720p, fits under 10 MB' },
  { id: 'x', label: 'X', color: '#e7e9ea', vertical: false, maxHeight: 1080, maxMs: 140_000, uploadUrl: 'https://x.com/compose/post', titleLimit: 280, captionLimit: 280, hint: 'Full frame, up to 2:20' },
]

/** Hashtags people actually search for, per game. Matched against the clip's source name. */
const GAME_TAGS: [RegExp, string[]][] = [
  [/fivem|gta ?v|grand theft auto/i, ['fivem', 'gta5', 'gtarp', 'gtav']],
  [/wardogs/i, ['wardogs', 'fps']],
  [/fortnite/i, ['fortnite', 'fortniteclips']],
  [/valorant/i, ['valorant', 'valorantclips']],
  [/counter-?strike|cs2|csgo/i, ['cs2', 'counterstrike']],
  [/apex/i, ['apexlegends', 'apex']],
  [/call of duty|warzone|modern warfare|black ops/i, ['warzone', 'callofduty', 'cod']],
  [/minecraft/i, ['minecraft']],
  [/rocket league/i, ['rocketleague']],
  [/overwatch/i, ['overwatch2']],
  [/league of legends/i, ['leagueoflegends']],
  [/rust/i, ['rustgame']],
  [/pubg|battlegrounds/i, ['pubg']],
  [/rainbow six|r6/i, ['r6siege', 'rainbowsixsiege']],
  [/marvel rivals/i, ['marvelrivals']],
]
const GENERAL_TAGS = ['gaming', 'gamer', 'clips']
const PLATFORM_TAGS: Record<PlatformId, string[]> = {
  tiktok: ['fyp', 'foryou', 'gamingontiktok'],
  shorts: ['shorts', 'gamingshorts'],
  reels: ['reels', 'gamingreels'],
  youtube: ['gameplay'],
  discord: [],
  x: [],
}

/** A short, readable game name from a window title like "FiveM® by Cfx.re - Kudos RP". */
export function gameName(source: string) {
  const known = GAME_TAGS.find(([pattern]) => pattern.test(source))
  if (known && /fivem/i.test(source)) return 'FiveM'
  const cleaned = source.replace(/[®™©]/g, '').split(/ [-|–:] | by /i)[0].trim()
  return cleaned || 'Gaming'
}

export function gameTags(source: string) {
  return GAME_TAGS.find(([pattern]) => pattern.test(source))?.[1] ?? [gameName(source).toLowerCase().replace(/[^a-z0-9]/g, '')].filter(Boolean)
}

const HYPE = ['let’s go', "let's go", 'lets go', 'no way', 'oh my god', 'what the', 'insane', 'clutch', 'headshot', 'get rekt', 'sheesh', 'no shot', 'gg']

/** The line most worth quoting: a hype phrase if there is one, else the most excited-sounding line. */
export function bestQuote(transcript: Transcript | null) {
  const words = transcript?.words ?? []
  if (!words.length) return null
  // Rebuild lines from pauses.
  const lines: string[] = []
  let line: string[] = []
  words.forEach((w, i) => {
    if (line.length && (w.startMs - words[i - 1].endMs > 700 || line.length >= 8)) {
      lines.push(line.join(' '))
      line = []
    }
    line.push(w.text)
  })
  if (line.length) lines.push(line.join(' '))
  const hype = lines.find((l) => HYPE.some((h) => l.toLowerCase().includes(h)))
  if (hype) {
    const phrase = HYPE.find((h) => hype.toLowerCase().includes(h))!
    return phrase.toUpperCase().replace("'", '’')
  }
  const excited = lines.filter((l) => /!/.test(l) && l.length <= 40)
  return excited[0]?.replace(/[.!?]+$/, '') ?? null
}

export interface ShareContext {
  source: string
  /** Reasons from smart highlights, e.g. "Laughter", "Rapid fire". */
  reasons: string[]
  transcript: Transcript | null
}

const HOOKS = {
  laugh: ['I can’t breathe 😂', 'This had us crying 😂', 'We lost it 💀', 'Nobody was ready for this 😂'],
  action: ['Absolute chaos 💥', 'Clutch or kick? 🔥', 'They did NOT see that coming 😤', 'Pure chaos in {game} 💥', 'The cleanest play you’ll see today 🎯'],
  general: ['{game} moments you have to see 👀', 'Only in {game} 😭', 'Wait for it… 👀', 'This is why I play {game} 🔥'],
}

/** A title for the clip. `variant` picks between alternatives for the shuffle button. */
export function makeTitle(ctx: ShareContext, variant = 0) {
  const game = gameName(ctx.source)
  const quote = bestQuote(ctx.transcript)
  const laughing = ctx.reasons.includes('Laughter')
  const action = ctx.reasons.some((r) => r === 'Rapid fire' || r === 'Loud action')
  const options: string[] = []
  if (quote) options.push(`“${quote}” 😤 ${game}`, `${game}: “${quote}”`)
  const pool = laughing ? HOOKS.laugh : action ? HOOKS.action : HOOKS.general
  for (const hook of pool) options.push(hook.includes('{game}') ? hook.replace('{game}', game) : `${hook} | ${game}`)
  return options[variant % options.length]
}

export function makeTags(ctx: ShareContext, platform: PlatformId) {
  const tags = [...gameTags(ctx.source), ...GENERAL_TAGS, ...PLATFORM_TAGS[platform]]
  if (ctx.reasons.includes('Laughter')) tags.push('funny')
  if (ctx.reasons.includes('Rapid fire')) tags.push('clutch')
  const unique = [...new Set(tags.map((t) => t.toLowerCase()))]
  const limit = platform === 'x' ? 3 : platform === 'discord' ? 0 : 8
  return unique.slice(0, limit)
}

/** The text that goes with the post on each network. */
export function makeCaption(platform: PlatformId, title: string, tags: string[], ctx: ShareContext) {
  const hashtags = tags.map((t) => `#${t}`).join(' ')
  switch (platform) {
    case 'youtube':
      return `${title}\n\n${gameName(ctx.source)} gameplay, clipped with GetRekt.\n\n${hashtags}`
    case 'shorts':
      return `${hashtags}${hashtags.includes('#shorts') ? '' : ' #shorts'}`
    case 'discord':
      return title
    default:
      return `${title} ${hashtags}`.trim()
  }
}

/** Title as the network wants it (YouTube Shorts are found by #Shorts in the title). */
export function finalTitle(platform: PlatformId, title: string) {
  const limit = platforms.find((p) => p.id === platform)!.titleLimit
  const withTag = platform === 'shorts' && !/#shorts/i.test(title) ? `${title} #Shorts` : title
  return [...withTag].slice(0, limit).join('')
}

/** Video bitrate that fits a size limit for a clip of `durationMs`, leaving room for audio and the container. */
export function bitrateForLimit(maxBytes: number, durationMs: number) {
  const seconds = Math.max(1, durationMs / 1000)
  const totalKbps = (maxBytes * 8 * 0.9) / seconds / 1000
  return Math.max(300, Math.floor(totalKbps - 192))
}
