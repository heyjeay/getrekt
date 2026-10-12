<script setup lang="ts">
// Single stroke-icon set so the whole app shares one visual weight.
const paths = {
  back: 'M15 5l-7 7 7 7',
  plus: 'M12 5v14M5 12h14',
  // Centroid sits at x≈12, the optical centre of a right-pointing triangle; don't nudge it with margins.
  play: 'M8 5.5v13a1 1 0 0 0 1.5.86l10.5-6.5a1 1 0 0 0 0-1.72L9.5 4.64A1 1 0 0 0 8 5.5z',
  pause: 'M8 5v14M16 5v14',
  gear: 'M12 15.5a3.5 3.5 0 1 0 0-7 3.5 3.5 0 0 0 0 7zM19.4 13a7.6 7.6 0 0 0 0-2l2-1.6-2-3.4-2.4 1a7.4 7.4 0 0 0-1.7-1L15 3.5h-4l-.4 2.5a7.4 7.4 0 0 0-1.7 1l-2.4-1-2 3.4 2 1.6a7.6 7.6 0 0 0 0 2l-2 1.6 2 3.4 2.4-1a7.4 7.4 0 0 0 1.7 1l.4 2.5h4l.4-2.5a7.4 7.4 0 0 0 1.7-1l2.4 1 2-3.4z',
  upload: 'M12 15V4M7.5 8.5 12 4l4.5 4.5M4 14v5a1 1 0 0 0 1 1h14a1 1 0 0 0 1-1v-5',
  volume: 'M4 9.5v5h3.5L12 18.5v-13L7.5 9.5zM15.5 9a4 4 0 0 1 0 6M18 6.5a7.5 7.5 0 0 1 0 11',
  mute: 'M4 9.5v5h3.5L12 18.5v-13L7.5 9.5zM16 9.5l5 5M21 9.5l-5 5',
  send: 'M4.5 4.5 20 12 4.5 19.5 7 12zM7 12h7',
  image: 'M4 5h16v14H4zM4 16l4.5-4.5 4 4 2.5-2.5L20 17M15.5 9.5h.01',
  heart: 'M12 20s-7.5-4.6-9-9.3C2 7.5 4.2 4.5 7.3 4.5c2 0 3.6 1.1 4.7 2.7 1.1-1.6 2.7-2.7 4.7-2.7 3.1 0 5.3 3 4.3 6.2-1.5 4.7-9 9.3-9 9.3z',
  comment: 'M4 5h16v11H9l-5 4z',
  folder: 'M3.5 6.5h6l2 2h9v10h-17z',
  trash: 'M5 7h14M10 11v6M14 11v6M6.5 7l1 12h9l1-12M9.5 7V4.5h5V7',
  close: 'M6 6l12 12M18 6 6 18',
  minimize: 'M6 12h12',
  maximize: 'M6.5 6.5h11v11h-11z',
  stop: 'M7 7h10v10H7z',
  check: 'M5 12.5 10 17l9-10',
  users: 'M9 11a3.5 3.5 0 1 0 0-7 3.5 3.5 0 0 0 0 7zM2.5 20a6.5 6.5 0 0 1 13 0M16 4.3a3.5 3.5 0 0 1 0 6.4M18.5 14a6.5 6.5 0 0 1 3 6',
  grid: 'M4 4h7v7H4zM13 4h7v7h-7zM4 13h7v7H4zM13 13h7v7h-7z',
  // Clapperboard: board plus a hinged, striped clapper.
  clips:
    'M3.5 10h17v8.5A1.5 1.5 0 0 1 19 20H5a1.5 1.5 0 0 1-1.5-1.5zM3.5 10l-.45-2.5a1.5 1.5 0 0 1 1.2-1.75l13.3-2.35a1.5 1.5 0 0 1 1.75 1.2L19.75 7M8.2 5.3l2.4 3.9M13.3 4.4l2.4 3.9',
  // Stacked cards: a front card with two more peeking out behind it, like a feed you scroll through.
  stack:
    'M5 10h14a1.5 1.5 0 0 1 1.5 1.5v7.5a1.5 1.5 0 0 1-1.5 1.5H5A1.5 1.5 0 0 1 3.5 19v-7.5A1.5 1.5 0 0 1 5 10zM5.5 10V8.25a1 1 0 0 1 1-1h11a1 1 0 0 1 1 1V10M7.5 7.25V5.5a1 1 0 0 1 1-1h7a1 1 0 0 1 1 1v1.75',
  feed: 'M7 3h10a1 1 0 0 1 1 1v16a1 1 0 0 1-1 1H7a1 1 0 0 1-1-1V4a1 1 0 0 1 1-1zM10.5 9.5v5l4-2.5z',
  monitor: 'M3 4.5h18v12H3zM8.5 20.5h7M12 16.5v4',
  window: 'M3.5 4.5h17v15h-17zM3.5 8.5h17',
  gamepad: 'M7 8h10a4.5 4.5 0 0 1 4.4 5.5l-.7 3.2a2.4 2.4 0 0 1-4.2 1L15 16H9l-1.5 1.7a2.4 2.4 0 0 1-4.2-1l-.7-3.2A4.5 4.5 0 0 1 7 8zM8 11v3M6.5 12.5h3M15.5 12h.01M17.5 14h.01',
  star: 'M12 3.6l2.6 5.4 5.9.8-4.3 4.2 1 5.9-5.2-2.8-5.2 2.8 1-5.9L3.5 9.8l5.9-.8z',
  sparkle: 'M12 3l1.9 5.1L19 10l-5.1 1.9L12 17l-1.9-5.1L5 10l5.1-1.9zM19 16l.8 2.2L22 19l-2.2.8L19 22l-.8-2.2L16 19l2.2-.8z',
  search: 'M11 18a7 7 0 1 0 0-14 7 7 0 0 0 0 14zM20 20l-4-4',
  mic: 'M12 3.5a3 3 0 0 1 3 3v5a3 3 0 0 1-6 0v-5a3 3 0 0 1 3-3zM5.5 11a6.5 6.5 0 0 0 13 0M12 17.5v3',
  refresh: 'M20 11a8 8 0 0 0-14.3-4.9L4 8M4 4v4h4M4 13a8 8 0 0 0 14.3 4.9L20 16M20 20v-4h-4',
  chevron: 'M6 9l6 6 6-6',
  rewind: 'M11 7 6 12l5 5M18 7l-5 5 5 5',
  forward: 'M13 7l5 5-5 5M6 7l5 5-5 5',
  clock: 'M12 21a9 9 0 1 0 0-18 9 9 0 0 0 0 18zM12 7.5V12l3 2',
  calendar: 'M4.5 6h15v14h-15zM4.5 10h15M8.5 3.5v4M15.5 3.5v4',
  record: 'M12 21a9 9 0 1 0 0-18 9 9 0 0 0 0 18zM12 15.5a3.5 3.5 0 1 0 0-7 3.5 3.5 0 0 0 0 7z',
  sliders: 'M4 6h9M17 6h3M4 12h3M11 12h9M4 18h11M19 18h1M15 4v4M9 10v4M17 16v4',
  keyboard: 'M3 6.5h18v11H3zM7 10h.01M11 10h.01M15 10h.01M8 14h8',
  activity: 'M3 12h4l2.5-6.5 5 13L17 12h4',
  scissors: 'M6 9a3 3 0 1 0 0-6 3 3 0 0 0 0 6zM6 21a3 3 0 1 0 0-6 3 3 0 0 0 0 6zM20 4 8.1 15.9M14.5 14.5 20 20M8.1 8.1 12 12',
  undo: 'M9 14 4 9l5-5M4 9h11a5 5 0 0 1 0 10h-3',
  redo: 'M15 14l5-5-5-5M20 9H9a5 5 0 0 0 0 10h3',
} as const

export type IconName = keyof typeof paths

const props = withDefaults(defineProps<{ name: IconName; size?: number; filled?: boolean; stroke?: number }>(), {
  size: 20,
  filled: false,
  stroke: 2,
})
</script>

<template>
  <svg
    :width="props.size"
    :height="props.size"
    viewBox="0 0 24 24"
    :fill="props.filled ? 'currentColor' : 'none'"
    stroke="currentColor"
    :stroke-width="props.stroke"
    stroke-linecap="round"
    stroke-linejoin="round"
    aria-hidden="true"
  >
    <path :d="paths[props.name]" />
  </svg>
</template>
