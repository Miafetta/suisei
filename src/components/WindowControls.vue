<script setup lang="ts">
import { computed, onBeforeUnmount, onMounted, ref } from 'vue'
import { getCurrentWindow } from '@tauri-apps/api/window'
import type { Translate } from '../copy'

const props = defineProps<{ t: Translate }>()
const emit = defineEmits<{ error: [message: string] }>()

const appWindow = getCurrentWindow()
const maximized = ref(false)
const pending = ref(false)
const toggleLabel = computed(() => props.t(maximized.value ? 'window.restore' : 'window.maximize'))
let revision = 0

async function syncMaximized() {
  const check = ++revision
  try {
    const value = await appWindow.isMaximized()
    if (check === revision) maximized.value = value
  } catch {
    if (check === revision) emit('error', props.t('window.failure'))
  }
}

async function run(action: 'minimize' | 'toggleMaximize' | 'close') {
  if (pending.value) return
  pending.value = true
  try {
    await appWindow[action]()
    if (action === 'toggleMaximize') await syncMaximized()
  } catch {
    emit('error', props.t('window.failure'))
  } finally {
    pending.value = false
  }
}

onMounted(() => {
  window.addEventListener('resize', syncMaximized)
  void syncMaximized()
})
onBeforeUnmount(() => {
  revision++
  window.removeEventListener('resize', syncMaximized)
})
</script>

<template>
  <div class="window-controls" data-tauri-drag-region="false">
    <button type="button" :title="t('window.minimize')" :aria-label="t('window.minimize')"
      :disabled="pending" @click="run('minimize')">
      <svg viewBox="0 0 10 10" aria-hidden="true"><path d="M.5 5h9"/></svg>
    </button>
    <button type="button" :title="toggleLabel" :aria-label="toggleLabel"
      :disabled="pending" @click="run('toggleMaximize')">
      <svg viewBox="0 0 10 10" aria-hidden="true">
        <template v-if="maximized">
          <path d="M2.5 2.5V.5h7v7h-2"/>
          <rect x=".5" y="2.5" width="7" height="7" rx=".75"/>
        </template>
        <rect v-else x=".5" y=".5" width="9" height="9" rx=".75"/>
      </svg>
    </button>
    <button type="button" class="close" :title="t('window.close')" :aria-label="t('window.close')"
      :disabled="pending" @click="run('close')">
      <svg viewBox="0 0 10 10" aria-hidden="true"><path d="M.7 .7 9.3 9.3 M9.3 .7 .7 9.3"/></svg>
    </button>
  </div>
</template>

<style scoped>
.window-controls{display:flex;flex:none;align-self:stretch}
button{width:46px;cursor:default;transition:background .1s,color .1s}
button:disabled{opacity:1}
button:hover:not(:disabled){background:color-mix(in srgb,var(--ink) 9%,transparent)}
button:active:not(:disabled){transform:none;background:color-mix(in srgb,var(--ink) 15%,transparent)}
button:focus-visible{outline:1.5px solid currentColor;outline-offset:-3px}
.close:hover:not(:disabled),.close:focus-visible{color:white;background:#c42b1c}
.close:active:not(:disabled){color:white;background:#a3261b}
svg{width:10px;height:10px;fill:none;stroke:currentColor;stroke-width:1;stroke-linecap:round;stroke-linejoin:round}
</style>
