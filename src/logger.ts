import { invoke } from '@tauri-apps/api/core'

/**
 * Writes to GetRekt's app log (the one testers export from Settings → Support). For things worth
 * seeing in a bug report: errors the user was shown and crashes. Verbose output stays in `log()`.
 */
export function appLog(level: 'info' | 'warn' | 'error', message: string) {
  invoke('log_frontend', { level, message }).catch(() => {
    // Logging must never break the app.
  })
}

/** Sends uncaught errors and rejected promises from this window to the app log. */
export function captureErrors(window: string) {
  addEventListener('error', (event) => appLog('error', `${window}: ${event.message} (${event.filename}:${event.lineno})`))
  addEventListener('unhandledrejection', (event) => appLog('error', `${window}: unhandled ${String(event.reason)}`))
}
