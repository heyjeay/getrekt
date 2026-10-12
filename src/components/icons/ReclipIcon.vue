<script setup lang="ts">
import { toRef } from 'vue'
import { useSlowPulse } from '@/composables/useSlowPulse'

/** Red play button wrapped in a replay arrow: the "Reclip" (save instant replay) mark. */
const props = withDefaults(defineProps<{ size?: number; spinning?: boolean; breathing?: boolean }>(), {
  size: 18,
  spinning: false,
  breathing: false,
})

/** The slow fade while the Reclip buffer runs. */
const opacity = useSlowPulse(toRef(props, 'breathing'))
</script>

<template>
  <!-- Own compositing layer: the header behind it is blurred glass, and without this every fade step
       re-rendered the whole blurred bar (~50% of a core; ~5% with it). -->
  <svg :width="size" :height="size" viewBox="0 0 26 26" fill="none" aria-hidden="true" class="will-change-transform">
    <!-- The arrow takes the text colour so it stays visible on the dark header. -->
    <g class="reclip-arrow" :class="{ 'reclip-arrow--spin': spinning }">
      <path d="M2.9 14.42A10.2 10.2 0 1 1 9.85 22.7" stroke="currentColor" stroke-width="2.6" stroke-linecap="round" />
      <path d="M6.42 21.59 9.62 25.36 11.22 20.41Z" fill="currentColor" stroke="currentColor" stroke-width="0.8" stroke-linejoin="round" />
    </g>
    <circle cx="13" cy="13" r="6.9" fill="var(--color-rec)" :opacity="opacity" />
    <path d="M11.3 9.9v6.2l5.1-3.1z" fill="#fff" stroke="#fff" stroke-width="0.9" stroke-linejoin="round" />
  </svg>
</template>

<style scoped>
.reclip-arrow {
  transform-origin: 13px 13px;
}
/* Only while a save is in progress (a second or two), so a CSS animation is fine here. */
.reclip-arrow--spin {
  animation: reclip-spin 900ms linear infinite;
}
@keyframes reclip-spin {
  to {
    transform: rotate(360deg);
  }
}

@media (prefers-reduced-motion: reduce) {
  .reclip-arrow--spin {
    animation: none;
  }
}
</style>
