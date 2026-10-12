/**
 * Caption layout and drawing for the clip editor.
 *
 * One function draws a caption onto a canvas. The live preview calls it on a canvas over the video,
 * and the export calls it for every caption state and burns the PNGs into the frames, so the saved
 * video looks exactly like the preview. Sizes are relative to the frame, not to pixels.
 */

export interface Word {
  text: string
  startMs: number
  endMs: number
}

export interface Transcript {
  language: string
  model: string
  words: Word[]
  /** Sounds Whisper tagged, e.g. "(laughs)": not captions, but smart highlights use them. */
  events?: Word[]
}

export type CaptionStyle = 'pop' | 'clean' | 'bold'
export type CaptionPosition = 'top' | 'middle' | 'bottom'

export interface CaptionSettings {
  enabled: boolean
  style: CaptionStyle
  position: CaptionPosition
  /** Multiplier on the base size, 0.6..1.6. */
  size: number
}

export const defaultCaptionSettings: CaptionSettings = { enabled: true, style: 'pop', position: 'bottom', size: 1 }

interface StyleDef {
  label: string
  hint: string
  /** Words per caption at most. */
  maxWords: number
  weight: number
  scale: number
  upper: boolean
  color: string
  /** Colour of the word being spoken, for word-by-word styles. */
  highlight?: string
  /** Outline width as a fraction of the font size. */
  stroke: number
  /** Dark rounded box behind each line. */
  box: boolean
}

export const captionStyles: Record<CaptionStyle, StyleDef> = {
  pop: { label: 'Pop', hint: 'Word by word, TikTok style', maxWords: 3, weight: 900, scale: 1, upper: true, color: '#ffffff', highlight: '#ffd23f', stroke: 0.2, box: false },
  clean: { label: 'Clean', hint: 'Subtitles on a soft box', maxWords: 8, weight: 700, scale: 0.72, upper: false, color: '#ffffff', stroke: 0, box: true },
  bold: { label: 'Bold', hint: 'Big yellow lines', maxWords: 4, weight: 900, scale: 1.08, upper: true, color: '#ffe14d', stroke: 0.2, box: false },
}

const positions: Record<CaptionPosition, number> = { top: 0.17, middle: 0.5, bottom: 0.78 }

export interface Cue {
  startMs: number
  endMs: number
  /** Index of the cue's first word in the transcript. */
  first: number
  words: Word[]
}

/** Groups words into captions: a few words each, breaking at pauses and sentence ends. */
export function buildCues(words: Word[], style: CaptionStyle): Cue[] {
  const maxWords = captionStyles[style].maxWords
  const cues: Cue[] = []
  let current: Word[] = []
  let first = 0
  const flush = (nextStart?: number) => {
    if (!current.length) return
    const last = current[current.length - 1]
    // Linger a little after the last word, but never overlap the next caption.
    const end = Math.max(last.endMs, Math.min(last.endMs + 500, nextStart ?? Infinity))
    cues.push({ startMs: current[0].startMs, endMs: end, first, words: current })
    current = []
  }
  words.forEach((word, i) => {
    const prev = current[current.length - 1]
    const pause = prev ? word.startMs - prev.endMs : 0
    const sentenceEnded = prev ? /[.!?]$/.test(prev.text) : false
    if (current.length && (current.length >= maxWords || pause > 700 || sentenceEnded)) flush(word.startMs)
    if (!current.length) first = i
    current.push(word)
  })
  flush()
  return cues
}

/** The caption and word showing at `ms`, if any. */
export function captionAt(cues: Cue[], ms: number): { cue: number; word: number } | null {
  const cue = cues.findIndex((c) => ms >= c.startMs && ms < c.endMs)
  if (cue < 0) return null
  const words = cues[cue].words
  let word = 0
  for (let i = 0; i < words.length; i++) if (ms >= words[i].startMs) word = i
  return { cue, word }
}

/** Replaces a caption's words with new text, spreading the timing evenly across its span. */
export function retime(cue: Cue, text: string): Word[] {
  const parts = text.split(/\s+/).filter(Boolean)
  if (!parts.length) return []
  const end = cue.words[cue.words.length - 1]?.endMs ?? cue.endMs
  const step = (end - cue.startMs) / parts.length
  return parts.map((part, i) => ({ text: part, startMs: Math.round(cue.startMs + i * step), endMs: Math.round(cue.startMs + (i + 1) * step) }))
}

export interface Box {
  x: number
  y: number
  width: number
  height: number
}

const FONT = 'Montserrat, "Segoe UI", sans-serif'

/** Makes sure the caption weights are loaded before anything is drawn with them. */
export function loadCaptionFonts() {
  return Promise.all([700, 800, 900].map((w) => document.fonts.load(`${w} 40px Montserrat`))).catch(() => undefined)
}

/**
 * Draws one caption state on a `width` x `height` frame. `active` is the word being spoken (-1 for
 * none). Returns the area drawn on, so the export can keep just that part.
 */
export function drawCaption(ctx: CanvasRenderingContext2D, width: number, height: number, cue: Cue, active: number, settings: CaptionSettings): Box {
  const style = captionStyles[settings.style]
  const px = Math.max(8, Math.round(Math.min(width, height * 0.8) * 0.074 * settings.size * style.scale))
  ctx.save()
  ctx.font = `${style.weight} ${px}px ${FONT}`
  ctx.textBaseline = 'alphabetic'
  ctx.lineJoin = 'round'
  ctx.miterLimit = 2

  // Wrap into lines no wider than most of the frame.
  const maxWidth = width * 0.86
  const space = ctx.measureText(' ').width
  const lines: { items: { text: string; width: number; index: number }[]; width: number }[] = []
  let line: { items: { text: string; width: number; index: number }[]; width: number } = { items: [], width: 0 }
  cue.words.forEach((w, index) => {
    const text = style.upper ? w.text.toUpperCase() : w.text
    const wordWidth = ctx.measureText(text).width
    const extra = line.items.length ? space + wordWidth : wordWidth
    if (line.items.length && line.width + extra > maxWidth) {
      lines.push(line)
      line = { items: [], width: 0 }
    }
    line.width += line.items.length ? space + wordWidth : wordWidth
    line.items.push({ text, width: wordWidth, index })
  })
  if (line.items.length) lines.push(line)

  const lineHeight = px * 1.2
  const blockHeight = lines.length * lineHeight
  const top = Math.min(height - blockHeight - px * 0.4, Math.max(px * 0.4, height * positions[settings.position] - blockHeight / 2))
  const pad = style.box ? px * 0.36 : px * style.stroke + px * 0.1
  let minX = Infinity, minY = Infinity, maxX = -Infinity, maxY = -Infinity

  lines.forEach((l, row) => {
    let x = (width - l.width) / 2
    const baseline = top + row * lineHeight + px * 0.92
    const lineTop = top + row * lineHeight

    if (style.box) {
      const bx = x - px * 0.36
      const by = lineTop - px * 0.02
      const bw = l.width + px * 0.72
      const bh = lineHeight + px * 0.04
      ctx.fillStyle = 'rgba(0, 0, 0, 0.62)'
      ctx.beginPath()
      ctx.roundRect(bx, by, bw, bh, px * 0.22)
      ctx.fill()
    }
    minX = Math.min(minX, x - pad)
    maxX = Math.max(maxX, x + l.width + pad)
    minY = Math.min(minY, lineTop - pad)
    maxY = Math.max(maxY, lineTop + lineHeight + pad)

    for (const item of l.items) {
      const isActive = item.index === active && !!style.highlight
      ctx.save()
      if (isActive) {
        // The spoken word pops slightly larger around its own centre.
        const cx = x + item.width / 2
        const cy = baseline - px * 0.35
        ctx.translate(cx, cy)
        ctx.scale(1.1, 1.1)
        ctx.translate(-cx, -cy)
      }
      if (style.stroke > 0) {
        ctx.lineWidth = px * style.stroke
        ctx.strokeStyle = '#000000'
        ctx.strokeText(item.text, x, baseline)
      }
      ctx.shadowColor = style.box ? 'transparent' : 'rgba(0, 0, 0, 0.45)'
      ctx.shadowBlur = px * 0.14
      ctx.shadowOffsetY = px * 0.05
      ctx.fillStyle = isActive ? style.highlight! : style.color
      ctx.fillText(item.text, x, baseline)
      ctx.restore()
      x += item.width + space
    }
  })
  ctx.restore()

  const x0 = Math.max(0, Math.floor(minX))
  const y0 = Math.max(0, Math.floor(minY))
  return { x: x0, y: y0, width: Math.min(width, Math.ceil(maxX)) - x0, height: Math.min(height, Math.ceil(maxY)) - y0 }
}

export interface OverlaySpec {
  startMs: number
  endMs: number
  x: number
  y: number
  png: string
}

/**
 * Every distinct caption state as a positioned PNG for the export: one per word for word-by-word
 * styles, one per caption otherwise. Times are on the source clip's timeline.
 */
export async function renderOverlays(cues: Cue[], settings: CaptionSettings, width: number, height: number): Promise<OverlaySpec[]> {
  await loadCaptionFonts()
  const frame = document.createElement('canvas')
  frame.width = width
  frame.height = height
  const ctx = frame.getContext('2d')!
  const piece = document.createElement('canvas')
  const pieceCtx = piece.getContext('2d')!
  const byWord = !!captionStyles[settings.style].highlight
  const out: OverlaySpec[] = []

  for (const cue of cues) {
    const states = byWord
      ? cue.words.map((w, i) => ({ active: i, startMs: i === 0 ? cue.startMs : w.startMs, endMs: i + 1 < cue.words.length ? cue.words[i + 1].startMs : cue.endMs }))
      : [{ active: -1, startMs: cue.startMs, endMs: cue.endMs }]
    for (const state of states) {
      if (state.endMs <= state.startMs) continue
      ctx.clearRect(0, 0, width, height)
      const box = drawCaption(ctx, width, height, cue, state.active, settings)
      if (box.width <= 0 || box.height <= 0) continue
      piece.width = box.width
      piece.height = box.height
      pieceCtx.clearRect(0, 0, box.width, box.height)
      pieceCtx.drawImage(frame, box.x, box.y, box.width, box.height, 0, 0, box.width, box.height)
      out.push({ startMs: state.startMs, endMs: state.endMs, x: box.x, y: box.y, png: piece.toDataURL('image/png').split(',')[1] })
    }
  }
  return out
}
