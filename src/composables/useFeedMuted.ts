import { ref } from 'vue'

// Shared by every card in the feed for the life of the window, so scrolling keeps your choice.
const muted = ref(false)

export function useFeedMuted() {
  return muted
}
