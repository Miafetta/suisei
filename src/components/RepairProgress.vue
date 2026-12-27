<script setup lang="ts">
import { computed } from 'vue'
import type { RepairProgress, ResolvedLanguage, SyncProgress } from '../contract'
import { repairProgressText, type Translate } from '../copy'

const props = defineProps<{
  progress: RepairProgress | SyncProgress | null
  compact?: boolean
  language: ResolvedLanguage
  t: Translate
}>()

const percent = computed(() => props.progress?.total ? props.progress.processed / props.progress.total * 100 : 0)
const label = computed(() => {
  switch (props.progress?.phase) {
    case 'repair': return props.t('repair.progress.repair')
    case 'check': return props.t('sync.progress.check')
    case 'sync': return props.t('sync.progress.sync')
    default: return props.t('repair.progress.scan')
  }
})
const count = computed(() => props.progress
  ? repairProgressText(props.progress.processed, props.progress.total, props.language, props.progress.phase)
  : props.t('repair.progress.counting'))
</script>

<template>
  <div
    class="repair-progress"
    role="progressbar"
    :aria-label="label"
    :aria-valuemin="0"
    :aria-valuemax="progress?.total || undefined"
    :aria-valuenow="progress?.processed"
    :aria-valuetext="count"
  >
    <div class="repair-progress-head">
      <span v-if="!compact && !progress" class="repair-progress-label">{{ label }}</span>
      <span class="repair-progress-count">{{ count }}</span>
    </div>
    <div class="repair-progress-track" aria-hidden="true">
      <span v-if="!progress" class="repair-progress-moving"></span>
      <span v-else class="repair-progress-value" :style="{ width: percent + '%' }"></span>
    </div>
  </div>
</template>

<style scoped>
.repair-progress { display: grid; gap: 7px; margin: 8px 0 12px; }
.repair-progress-head { display: flex; flex-wrap: wrap; align-items: baseline; justify-content: space-between; gap: 2px 12px; font-size: 13px; line-height: 1.45; }
.repair-progress-label { color: var(--body); font-weight: 550; }
.repair-progress-count { color: var(--muted); text-align: right; font-variant-numeric: tabular-nums; }
.repair-progress-track { height: 6px; overflow: hidden; border-radius: 999px; background: var(--selected); }
.repair-progress-track span { display: block; height: 100%; border-radius: inherit; background: var(--green); }
.repair-progress-value { transition: width 160ms var(--ease-out); }
.repair-progress-moving { width: 38%; animation: repair-progress-slide 1.35s ease-in-out infinite; }
@keyframes repair-progress-slide {
  from { transform: translateX(-110%); }
  to { transform: translateX(270%); }
}
@media (prefers-reduced-motion: reduce) {
  .repair-progress-value { transition: none; }
  .repair-progress-moving { width: 100%; animation: none; opacity: .38; }
}
@media (forced-colors: active) {
  .repair-progress-track { border: 1px solid CanvasText; }
  .repair-progress-track span { background: Highlight; forced-color-adjust: none; }
}
</style>
