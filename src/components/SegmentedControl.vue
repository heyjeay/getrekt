<script setup lang="ts" generic="T extends string | number">
defineProps<{ modelValue: T; options: { value: T; label: string; hint?: string }[]; label: string }>()
defineEmits<{ 'update:modelValue': [value: T] }>()
</script>

<template>
  <div role="radiogroup" :aria-label="label" class="flex shrink-0 gap-1 rounded-xl border border-white/[0.06] bg-black/25 p-1 *:flex-1 sm:*:flex-none">
    <button
      v-for="option in options"
      :key="option.value"
      type="button"
      role="radio"
      :aria-checked="modelValue === option.value"
      :title="option.hint"
      class="rounded-lg px-3.5 py-1.5 text-xs font-bold whitespace-nowrap transition-all"
      :class="modelValue === option.value ? 'gr-fill-soft text-white' : 'text-stone-400 hover:text-white'"
      @click="$emit('update:modelValue', option.value)"
    >
      {{ option.label }}
    </button>
  </div>
</template>
