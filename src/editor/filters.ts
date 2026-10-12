/**
 * Colour filters for the clip editor.
 *
 * Every look is a 4x5 colour matrix (rows R, G, B, A; column 5 an offset in 0..1). The preview
 * applies it with an SVG feColorMatrix in sRGB space and the export applies the very same numbers in
 * Rust, so what you see is what gets saved.
 */

export interface Adjustments {
  /** -1..1, adds light evenly. */
  brightness: number
  /** -1..1, stretches or flattens around mid grey. */
  contrast: number
  /** -1..1, -1 is black and white. */
  saturation: number
  /** -1..1, cool (blue) to warm (orange). */
  warmth: number
  /** 0..1, lifts the blacks for a washed-out film look. */
  fade: number
}

export const neutral: Adjustments = { brightness: 0, contrast: 0, saturation: 0, warmth: 0, fade: 0 }

export interface Preset {
  id: string
  label: string
  adjust: Adjustments
}

export const presets: Preset[] = [
  { id: 'none', label: 'Original', adjust: neutral },
  { id: 'vivid', label: 'Vivid', adjust: { ...neutral, saturation: 0.35, contrast: 0.12 } },
  { id: 'punchy', label: 'Punchy', adjust: { ...neutral, contrast: 0.3, saturation: 0.2, brightness: -0.03 } },
  { id: 'cinematic', label: 'Cinematic', adjust: { ...neutral, contrast: 0.18, saturation: -0.18, warmth: 0.12, fade: 0.12 } },
  { id: 'warm', label: 'Golden', adjust: { ...neutral, warmth: 0.55, saturation: 0.1, brightness: 0.02 } },
  { id: 'cool', label: 'Frost', adjust: { ...neutral, warmth: -0.55, contrast: 0.08 } },
  { id: 'faded', label: 'Faded', adjust: { ...neutral, fade: 0.55, saturation: -0.2, contrast: -0.1 } },
  { id: 'noir', label: 'Noir', adjust: { ...neutral, saturation: -1, contrast: 0.28 } },
]

type Matrix = number[] // 20 values, row-major 4x5

const IDENTITY: Matrix = [1, 0, 0, 0, 0, 0, 1, 0, 0, 0, 0, 0, 1, 0, 0, 0, 0, 0, 1, 0]

/** a then b, as 4x5 affine colour matrices. */
function multiply(b: Matrix, a: Matrix): Matrix {
  const out: Matrix = new Array(20).fill(0)
  for (let row = 0; row < 4; row++) {
    for (let col = 0; col < 5; col++) {
      let sum = col === 4 ? b[row * 5 + 4] : 0
      for (let k = 0; k < 4; k++) sum += b[row * 5 + k] * a[k * 5 + col]
      out[row * 5 + col] = sum
    }
  }
  return out
}

function scaleOffset(scale: [number, number, number], offset: [number, number, number]): Matrix {
  return [scale[0], 0, 0, 0, offset[0], 0, scale[1], 0, 0, offset[1], 0, 0, scale[2], 0, offset[2], 0, 0, 0, 1, 0]
}

/** Rec. 709 luma weights, the same ones CSS saturate() uses. */
function saturationMatrix(s: number): Matrix {
  const [r, g, b] = [0.2126, 0.7152, 0.0722]
  return [
    r + (1 - r) * s, g * (1 - s), b * (1 - s), 0, 0,
    r * (1 - s), g + (1 - g) * s, b * (1 - s), 0, 0,
    r * (1 - s), g * (1 - s), b + (1 - b) * s, 0, 0,
    0, 0, 0, 1, 0,
  ]
}

export function colorMatrix(a: Adjustments): Matrix {
  let m = IDENTITY
  if (a.saturation) m = multiply(saturationMatrix(1 + a.saturation), m)
  if (a.warmth) m = multiply(scaleOffset([1 + 0.14 * a.warmth, 1 + 0.03 * a.warmth, 1 - 0.14 * a.warmth], [0, 0, 0]), m)
  if (a.contrast) {
    const k = 1 + a.contrast
    m = multiply(scaleOffset([k, k, k], [0.5 * (1 - k), 0.5 * (1 - k), 0.5 * (1 - k)]), m)
  }
  if (a.fade) {
    const k = 1 - 0.22 * a.fade
    const lift = 0.11 * a.fade
    m = multiply(scaleOffset([k, k, k], [lift, lift, lift]), m)
  }
  if (a.brightness) {
    const b = 0.25 * a.brightness
    m = multiply(scaleOffset([1, 1, 1], [b, b, b]), m)
  }
  return m.map((v) => Math.round(v * 10000) / 10000)
}

export function isNeutral(a: Adjustments) {
  return Object.values(a).every((v) => Math.abs(v) < 1e-4)
}
