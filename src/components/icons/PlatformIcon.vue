<script setup lang="ts">
import { computed } from 'vue'
import { siDiscord, siInstagram, siTiktok, siX, siYoutube, siYoutubeshorts } from 'simple-icons'
import type { PlatformId } from '@/social/presets'

/** A platform's real logo on its brand colour, as a small rounded tile (icons: Simple Icons, CC0). */
const props = withDefaults(defineProps<{ id: PlatformId; size?: number }>(), { size: 32 })

const brands: Record<PlatformId, { path: string; background: string; glyph: string; tiktok?: boolean }> = {
  tiktok: { path: siTiktok.path, background: '#000', glyph: '#fff', tiktok: true },
  shorts: { path: siYoutubeshorts.path, background: '#ff0033', glyph: '#fff' },
  reels: {
    path: siInstagram.path,
    background: 'radial-gradient(circle at 30% 107%, #fdf497 0%, #fd5949 45%, #d6249f 60%, #285aeb 90%)',
    glyph: '#fff',
  },
  youtube: { path: siYoutube.path, background: '#ff0000', glyph: '#fff' },
  discord: { path: siDiscord.path, background: '#5865f2', glyph: '#fff' },
  x: { path: siX.path, background: '#000', glyph: '#fff' },
}

const brand = computed(() => brands[props.id])
</script>

<template>
  <span
    class="grid shrink-0 place-items-center rounded-[28%] ring-1 ring-white/10"
    :style="{ width: `${size}px`, height: `${size}px`, background: brand.background }"
    aria-hidden="true"
  >
    <svg
      viewBox="0 0 24 24"
      :width="Math.round(size * 0.56)"
      :height="Math.round(size * 0.56)"
      :fill="brand.glyph"
      :class="{ 'tiktok-glow': brand.tiktok }"
    >
      <path :d="brand.path" />
    </svg>
  </span>
</template>

<style scoped>
/* TikTok's cyan and red offset, the way its logo is drawn. */
.tiktok-glow {
  filter: drop-shadow(-1px -1px 0 #25f4ee) drop-shadow(1px 1px 0 #fe2c55);
}
</style>
