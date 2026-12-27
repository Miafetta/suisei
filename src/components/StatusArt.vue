<script setup lang="ts">
import { computed } from 'vue'
const props = defineProps<{ mode: 'ok' | 'working' | 'pause' | 'setup' | 'confirm' | 'conflict' | 'recover' }>()
const badge = {
    ok:'M114 95.5l6.2 6.2L133 88.8',
    working:'M123 85a10 10 0 1 0 10 10',
    pause:'M118.6 88v14m8-14v14',
    setup:'M115 95h15m-7.5-7.5v15',
    confirm:'M123 86.5V96m0 7v.2',
    recover:'M123 86.5V96m0 7v.2',
    conflict:'M123 86.5V96m0 7v.2'
  }
const color = computed(() => {
  if (['confirm','conflict','recover'].includes(props.mode)) return 'var(--amber)'
  if (['setup','pause'].includes(props.mode)) return 'var(--muted)'
  return 'var(--light-green)'
})
</script>

<template>
  <svg class="art" aria-hidden="true" viewBox="0 0 174 133" fill="none" stroke="currentColor" stroke-linecap="round" stroke-linejoin="round">
    <defs><pattern id="hatch" width="4" height="4" patternUnits="userSpaceOnUse"><path d="m0 4 4-4" stroke="var(--hatch)" stroke-width="1.3"/></pattern></defs>
    <g stroke-width="2.3">
      <path d="M28 25q5 0 6-8 1 7 6 8-5 1-6 8-1-7-6-8ZM144 31q8-1 9-11 1 10 9 11-8 1-9 11-1-10-9-11Z"/>
      <path d="m11 75 9-3m-3-10 4 2m122-13 6-2M18 96h9m-4.5-5v10"/>
      <path d="M51 13h.1M153 82h.1M138 11h.1" stroke-width="4"/>
    </g>
    <ellipse cx="85" cy="122" rx="44" ry="3.6" stroke="none" fill="currentColor" opacity=".07"/>
    <g stroke-width="3.1">
      <path fill="var(--bubble)" d="M58 46q1-26 24-26h29q25 0 25 25v7q0 11-6.6 18l4 13q.7 3.7-3.3 2l-16-7H81q-24 0-23-32Z"/>
      <path fill="url(#hatch)" stroke="none" d="M65 32q4-6 15-6h15q24 0 24 23v20l12 14-18-7H79Z"/>
      <path fill="var(--bg)" d="M31 58q.5-23 25-23h28q26 0 26 24v13q0 24-26 24H63l-23 12q-3.4 1.5-2.3-2.5l4.6-14Q31 85 31 72Z"/>
    </g>
    <path stroke-width="3.6" d="M52 61a19 19 0 0 1 31-8l4 5m0-11v11H76m11 12a19 19 0 0 1-31 8l-4-5m0 11V73h11"/>
    <g :key="mode" class="art-badge">
      <circle cx="123" cy="95" r="21.5" :fill="color" stroke="var(--bg)" stroke-width="4"/>
      <path :d="badge[mode]" :class="{rotating:mode==='working'}" stroke="#fff" stroke-width="3.7"/>
    </g>
  </svg>
</template>

<style scoped>
.art-badge{transform-origin:123px 95px;animation:status-badge-in .24s var(--ease-out)}
@keyframes status-badge-in{from{opacity:0;transform:scale(.82)}}
</style>
