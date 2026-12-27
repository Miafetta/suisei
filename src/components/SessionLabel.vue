<script lang="ts">
import type { RepairSession, ResolvedLanguage } from '../contract'

const labels = {
  zh: { unnamed: '未命名会话', archived: '已归档' },
  en: { unnamed: 'Unnamed session', archived: 'Archived' },
} as const

// 每个语言只创建一个格式化器，供所有会话复用；不指定时区即使用本机时区。
const dateOptions: Intl.DateTimeFormatOptions = {
  dateStyle: 'short', timeStyle: 'short', hour12: false,
}
const dateFormats: Record<ResolvedLanguage, Intl.DateTimeFormat> = {
  zh: new Intl.DateTimeFormat('zh-CN', dateOptions),
  en: new Intl.DateTimeFormat('en-US', dateOptions),
}

const uuidLike = /^[0-9a-f]{8}(?:-[0-9a-f]{4}){3}-[0-9a-f]{12}$|^[0-9a-f]{32}$/i
const pathLike = /^(?:[a-z]:[\\/]|[\\/]|~[\\/]|\.{1,2}[\\/]|[a-z][a-z\d+.-]*:\/\/)/i

export function repairChoices(items: RepairSession[], language: ResolvedLanguage) {
  const seen = new Map<string, number>()
  return items.map(item => {
    const raw = item.title.trim()
    const title = !raw || raw === item.id || uuidLike.test(raw.replace(/^\{|\}$/g, '')) || pathLike.test(raw)
      ? labels[language].unnamed : raw
    const project = item.project?.split(/[\\/]/).pop()
    const metadata = [
      project && !uuidLike.test(project) ? project : '',
      item.updatedAt ? dateFormats[language].format(item.updatedAt).replace(/\s/g, '\u00a0') : '',
      item.archived ? labels[language].archived : '',
    ].filter(Boolean).join(' · ')
    const key = title + '\n' + metadata
    const ordinal = (seen.get(key) || 0) + 1
    seen.set(key, ordinal)
    return { id: item.id, title, metadata, ordinal, hits: item.hits }
  })
}
</script>

<script setup lang="ts">
import { computed } from 'vue'

const props = defineProps<{
  choice: ReturnType<typeof repairChoices>[number]
  language?: ResolvedLanguage
}>()
const ordinalText = computed(() =>
  props.language === 'en' ? `Item ${props.choice.ordinal}` : `第 ${props.choice.ordinal} 项`)
</script>

<template>
  <span class="session-label grow">
    <b>{{ choice.title }}<span v-if="choice.ordinal > 1" class="ordinal">{{ ordinalText }}</span></b>
    <small v-if="choice.metadata">{{ choice.metadata }}</small>
  </span>
</template>

<style scoped>
.session-label { display: block; min-width: 0; overflow-wrap: anywhere; }
.ordinal { margin-left: .4em; color: var(--muted); font-weight: 400; font-size: 12.5px; white-space: nowrap; }
</style>
