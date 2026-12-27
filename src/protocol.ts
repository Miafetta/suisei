import { Channel, invoke } from '@tauri-apps/api/core'
import { listen } from '@tauri-apps/api/event'
import { isSnapshot, type ControlAction, type WireSnapshot } from './contract'

/** Tauri 2 injects this bridge only into desktop webviews, including Playwright test webviews. */
export function desktopAvailable(): boolean {
  return typeof window !== 'undefined' && '__TAURI_INTERNALS__' in window
}

export function control(action: ControlAction, value: string, onProgress?: (counts: unknown) => void): Promise<unknown> {
  const progress = onProgress ? new Channel(onProgress) : undefined
  return invoke<unknown>('control', { action, value, progress })
}

/** Subscribe before reading the cached state so no snapshot is missed in between. */
export async function openDesktop(onSnapshot: (snapshot: WireSnapshot) => void, onSync: (counts: unknown) => void): Promise<() => void> {
  let heardLive = false
  const unlisten = await listen<unknown>('snapshot', ({ payload }) => {
    if (!isSnapshot(payload)) return
    heardLive = true
    onSnapshot(payload)
  })
  let stopProgress: (() => void) | undefined
  const stop = () => { stopProgress?.(); unlisten() }
  try {
    stopProgress = await listen<unknown>('sync-progress', ({ payload }) => onSync(payload))
    const initial = await control('status', '')
    if (!heardLive) {
      if (!isSnapshot(initial)) throw new Error('MALFORMED')
      onSnapshot(initial)
    }
    return stop
  } catch (cause) {
    stop()
    throw cause
  }
}
