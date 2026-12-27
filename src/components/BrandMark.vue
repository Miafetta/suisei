<script setup lang="ts">
import { useId } from 'vue'

const uid = useId()
</script>

<template>
  <svg class="logomark" aria-hidden="true" viewBox="10 10 52 52" fill="none" stroke-linecap="round">
    <defs>
      <g :id="`${uid}-tail`">
        <path fill="currentColor" d="M14.17 30.56A22.5 22.5 0 0 1 42.2 14.37A7.3 7.3 0 1 1 37.57 28.2C30.67 25.55 22.18 29.19 17.47 32.74A2.1 2.1 0 0 1 14.17 30.56Z"/>
        <path d="M53.01 24.39A20.6 20.6 0 0 1 56.4 33.13" fill="none" stroke="var(--mist)" stroke-width="3.8"/>
      </g>
      <path :id="`${uid}-star`" d="M-1.25-8.9C-1.66-4.81-4.72-1.7-8.91-1.25C-10.36-1.08-10.36 1.08-8.91 1.25C-4.72 1.7-1.66 4.81-1.25 8.9C-1.08 10.37 1.08 10.37 1.25 8.9C1.66 4.81 4.72 1.7 8.91 1.25C10.36 1.08 10.36-1.08 8.91-1.25C4.72-1.7 1.66-4.81 1.25-8.9C1.08-10.37-1.08-10.37-1.25-8.9Z"/>
    </defs>
    <g transform="rotate(-22 36 36)">
      <use :href="`#${uid}-tail`"/>
      <use :href="`#${uid}-tail`" transform="rotate(180 36 36)"/>
    </g>
    <use :href="`#${uid}-star`" fill="currentColor" transform="translate(36 36) scale(.53)"/>
  </svg>
</template>

<style scoped>
.logomark { color: #198675; --mist: #96d6c6; }
:root[data-theme=dark] .logomark { color: #69c7b2; --mist: #197d6e; }
</style>
