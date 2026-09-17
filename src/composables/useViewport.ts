import { ref } from 'vue'

// One media query per window for its whole lifetime, shared by every component that asks.
const query = window.matchMedia('(min-width: 1024px)')
const isWide = ref(query.matches)
query.addEventListener('change', (event) => (isWide.value = event.matches))

/** `isWide` mirrors Tailwind's lg breakpoint: side panels dock beside content from here up. */
export function useViewport() {
  return { isWide }
}
