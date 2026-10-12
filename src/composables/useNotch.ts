import { ref } from 'vue'
import { appLog } from '@/logger'
import type { IconName } from '@/components/icons/AppIcon.vue'

export interface NotchAlert {
  title: string
  detail?: string
  tone?: 'good' | 'bad'
  icon?: IconName
  action?: () => void
}

// The header's tab capsule doubles as the notification surface; one alert at a time.
const alert = ref<(NotchAlert & { id: number }) | null>(null)
let seq = 0
let timer: number | undefined

function dismiss() {
  clearTimeout(timer)
  timer = undefined
  alert.value = null
}

function notify(next: NotchAlert, ms = 4500) {
  // Every problem shown to the user goes in the log too, so a support log tells the same story.
  if (next.tone === 'bad') appLog('warn', `shown: ${next.title}${next.detail ? ` · ${next.detail}` : ''}`)
  clearTimeout(timer)
  alert.value = { ...next, id: ++seq }
  timer = window.setTimeout(dismiss, ms)
}

export function useNotch() {
  return { alert, notify, dismiss }
}
