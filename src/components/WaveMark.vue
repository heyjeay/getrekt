<script setup lang="ts">
// Audio waveform glyph that sits beside captions.
const bars = [10, 22, 34, 46, 30, 52, 38, 24, 44, 28, 16]
</script>

<template>
  <svg width="54" height="46" viewBox="0 0 54 46" fill="currentColor" aria-hidden="true">
    <rect v-for="(h, i) in bars" :key="i" :x="i * 5" :y="(46 - h) / 2" width="2" :height="h" rx="1" />
  </svg>
</template>
