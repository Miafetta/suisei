import { ref, watchEffect } from 'vue'

export type Theme = 'system' | 'light' | 'dark'
const preference = 'suisei-appearance'
const system = matchMedia('(prefers-color-scheme: dark)')
export const theme = ref<Theme>('system')
try {
  const current = localStorage.getItem(preference)
  const value = current ?? localStorage.getItem('codex-sync-appearance')
  if (value === 'light' || value === 'dark') theme.value = value
  if (current === null && value === theme.value) localStorage.setItem(preference, value)
} catch { /* Storage may be unavailable in a private webview. */ }

function applyTheme() {
  document.documentElement.dataset.theme = theme.value === 'system'
    ? system.matches ? 'dark' : 'light'
    : theme.value
}

export function setTheme(value: Theme) {
  theme.value = value
  try { localStorage.setItem(preference, value) } catch { /* Keep this window's selection. */ }
}

watchEffect(applyTheme)
system.addEventListener('change', applyTheme)
