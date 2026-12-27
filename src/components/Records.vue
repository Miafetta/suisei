<script setup lang="ts">
import { computed, ref } from 'vue'
import { Archive, ChevronRight, CircleCheck, Clock, FolderOpen, HardDrive, RefreshCw, Trash2 } from 'lucide-vue-next'
import ChoiceMenu from './ChoiceMenu.vue'
import Layer from './Layer.vue'
import { retentionCounts, type BackupEntry, type ResolvedLanguage, type RetentionValue, type View } from '../contract'
import type { Session } from '../session'
import {
  backupActionLabel, backupRows, bytesText, completedBackupsHeading, readOnlyHint,
  isBackupErrorCode, messageText, numberText, retentionCountText, retentionRuleSummary, retentionText, type Translate,
} from '../copy'

const props = defineProps<{
  page: 'history' | 'backups'
  view: View
  session: Session
  t: Translate
  language: ResolvedLanguage
}>()

const state = computed(() => props.view.state)
const entries = computed(() => backupRows(state.value.backup.entries, props.language))
const busy = computed(() => Boolean(
  props.view.busy || props.view.previewBusy || props.view.confirming || props.view.cancelling ||
  props.view.preview || props.view.mode !== 'ready' || state.value.status === 'working',
))
const recoveryPending = computed(() => state.value.backup.recovery !== 'none' || state.value.status === 'recovery')
const backupErrorCode = computed(() => {
  if (state.value.backup.error) return state.value.backup.error
  if (
    state.value.status === 'error' &&
    isBackupErrorCode(state.value.message) &&
    entries.value.length === 0 &&
    state.value.backup.bytes === 0 &&
    state.value.backup.free === 0
  ) {
    return state.value.message
  }
  return ''
})
const backupFailed = computed(() => Boolean(backupErrorCode.value))
const backupErrorDetail = computed(() => backupErrorCode.value ? messageText(backupErrorCode.value, props.t) : '')
const truncated = computed(() => !backupFailed.value && state.value.backup.completedCount > 100)
const retentionOptions: readonly RetentionValue[] = [0, 7, 30, 90]
const retentionChoices = computed(() => retentionOptions.map(option => ({
  value: String(option),
  label: retentionText(option, props.t),
})))
const retentionCountChoices = computed(() => retentionCounts.map(option => ({
  value: String(option),
  label: retentionCountText(option, props.language, props.t),
})))
const retentionDisabled = computed(() => backupFailed.value || !state.value.writable || recoveryPending.value || busy.value)
const ruleSummary = computed(() => retentionRuleSummary(state.value.retention, state.value.retentionCount, props.language))
const selected = ref<typeof entries.value[number] | null>(null)

const dateLocale = computed(() => props.language === 'zh' ? 'zh-CN' : 'en-US')
const dateFormatter = computed(() => new Intl.DateTimeFormat(dateLocale.value, {
  year: 'numeric', month: 'short', day: 'numeric',
}))

function localDay(date: Date): string {
  return `${date.getFullYear()}-${date.getMonth()}-${date.getDate()}`
}
function isoTime(ms: number): string {
  return new Date(ms).toISOString()
}

const historyGroups = computed(() => {
  const now = new Date()
  const today = localDay(now)
  const yesterday = localDay(new Date(now.getFullYear(), now.getMonth(), now.getDate() - 1))
  const groups = new Map<string, { key: string; title: string; entries: typeof entries.value }>()
  for (const entry of entries.value) {
    const date = new Date(entry.completed)
    const key = localDay(date)
    let group = groups.get(key)
    if (!group) {
      const title = key === today ? props.t('history.today')
        : key === yesterday ? props.t('history.yesterday') : dateFormatter.value.format(date)
      group = { key, title, entries: [] }
      groups.set(key, group)
    }
    group.entries.push(entry)
  }
  return [...groups.values()]
})

function onRetentionChange(value: string) {
  const days = retentionOptions.find(option => String(option) === value)
  if (days === undefined || days === state.value.retention || retentionDisabled.value) return
  void props.session.previewRetention(days)
}
function onRetentionCountChange(value: string) {
  const count = retentionCounts.find(option => String(option) === value)
  if (count === undefined || count === state.value.retentionCount || retentionDisabled.value) return
  void props.session.previewRetentionCount(count)
}

function deleteBlockedReason(index: number): string {
  if (index === 0) return props.t('backups.latestProtected')
  if (!state.value.writable) return props.t('readonly.delete')
  if (recoveryPending.value) return props.t('backups.locked')
  if (busy.value) return props.t('backups.deleteBusy')
  return ''
}
function revealAriaLabel(index: number): string {
  return backupActionLabel('reveal', entries.value[index].displayTime, state.value.mac, props.language)
}
function deleteAriaLabel(index: number): string {
  return backupActionLabel('delete', entries.value[index].displayTime, state.value.mac, props.language, deleteBlockedReason(index))
}
function deleteDisabled(index: number): boolean {
  return Boolean(deleteBlockedReason(index))
}
function previewDelete(entry: BackupEntry, index: number) {
  if (deleteDisabled(index)) return
  void props.session.previewDeleteBackup(entry.id)
}
function retryBackups() {
  if (busy.value) return
  void props.session.refresh()
}
function reveal(entry: BackupEntry) {
  if (busy.value) return
  void props.session.revealBackup(entry.id)
}
</script>

<template>
  <template v-if="page === 'history'">
    <p v-if="!backupFailed && entries.length" class="sub page-summary">{{ t('history.note') }}</p>
    <template v-if="backupFailed">
      <p class="alert" role="alert">
        {{ backupErrorDetail || t('history.readFailed') }}
      </p>
      <div class="retry-row">
        <button type="button" class="action primary" :disabled="busy" @click="retryBackups">
          <RefreshCw class="ico" aria-hidden="true" />
          <span>{{ t('connect.retry') }}</span>
        </button>
      </div>
    </template>
    <template v-else-if="entries.length">
      <template v-for="group in historyGroups" :key="group.key">
        <h2>{{ group.title }}</h2>
        <div class="panel flat-list">
          <button
            v-for="entry in group.entries"
            :key="entry.id"
            type="button"
            class="row"
            @click="selected = entry"
          >
            <CircleCheck class="ico" aria-hidden="true" />
            <span class="grow">
              <b><time :datetime="isoTime(entry.completed)" :aria-label="entry.displayTime">{{ entry.clockTime }}</time></b>
            </span>
            <span class="right">{{ t('preview.files') }} {{ numberText(entry.files, language) }}</span>
            <span class="right">{{ bytesText(entry.bytes, language) }}</span>
            <ChevronRight class="ico sm chev" aria-hidden="true" />
          </button>
        </div>
      </template>
    </template>
    <p v-else class="sub">{{ t('history.empty') }} {{ t('history.note') }}</p>
    <p v-if="truncated" class="sub">{{ t('history.recent') }}</p>

    <Transition name="layer">
      <Layer v-if="selected" :icon="CircleCheck" :title="t('history.title')" :close-label="t('nav.close')" @close="selected = null">
        <dl class="facts">
          <div class="fact">
            <dt>{{ t('history.time') }}</dt>
            <dd>{{ selected.detailTime }}</dd>
          </div>
          <div class="fact">
            <dt>{{ t('preview.files') }}</dt>
            <dd>{{ numberText(selected.files, language) }}</dd>
          </div>
          <div class="fact">
            <dt>{{ t('preview.entries') }}</dt>
            <dd>{{ numberText(selected.rows, language) }}</dd>
          </div>
          <div class="fact">
            <dt>{{ t('preview.backupSize') }}</dt>
            <dd>{{ bytesText(selected.bytes, language) }}</dd>
          </div>
        </dl>
      </Layer>
    </Transition>
  </template>

  <template v-else>
    <template v-if="backupFailed">
      <p class="alert" role="alert">
        {{ backupErrorDetail || t('backups.readFailed') }}
      </p>
      <div class="retry-row">
        <button type="button" class="action primary" :disabled="busy" @click="retryBackups">
          <RefreshCw class="ico" aria-hidden="true" />
          <span>{{ t('connect.retry') }}</span>
        </button>
      </div>
      <p class="sub">{{ t('backups.note') }}</p>
    </template>
    <template v-else>
      <p v-if="recoveryPending" class="alert">{{ t('backups.locked') }}</p>
      <h2>{{ t('backups.storage') }}</h2>
      <div class="panel">
        <div class="row">
          <HardDrive class="ico" aria-hidden="true" />
          <span class="grow">
            <b>{{ t('meta.backup') }} {{ bytesText(state.backup.bytes, language) }}</b>
            <small>{{ t('meta.free') }} {{ bytesText(state.backup.free, language) }}</small>
          </span>
        </div>
        <div class="row">
          <Clock class="ico" aria-hidden="true" />
          <span class="grow">
            <b>{{ t('backups.clean') }}</b>
          </span>
          <ChoiceMenu
            :label="t('backups.clean')"
            :value="String(state.retention)"
            :options="retentionChoices"
            :disabled="retentionDisabled"
            @change="onRetentionChange"
          />
        </div>
        <div class="row">
          <Archive class="ico" aria-hidden="true" />
          <span class="grow">
            <b>{{ t('backups.cleanCount') }}</b>
          </span>
          <ChoiceMenu
            :label="t('backups.cleanCount')"
            :value="String(state.retentionCount)"
            :options="retentionCountChoices"
            :disabled="retentionDisabled"
            @change="onRetentionCountChange"
          />
        </div>
      </div>
      <p v-if="!state.writable" class="sub">{{ readOnlyHint('backups', state, t) }}</p>
      <p class="sub">{{ ruleSummary }}</p>
      <h2>{{ completedBackupsHeading(state.backup.completedCount, language) }}</h2>
      <ul v-if="entries.length" class="files">
        <li v-for="(entry, index) in entries" :key="entry.id">
          <span class="backup-time">
            <time :datetime="isoTime(entry.completed)">{{ entry.displayTime }}</time>
            <span v-if="index === 0" class="backup-protected">{{ t('backups.protected') }}</span>
          </span>
          <span>{{ t('preview.files') }} {{ numberText(entry.files, language) }}</span>
          <span>{{ bytesText(entry.bytes, language) }}</span>
          <span class="backup-actions">
            <button
              type="button"
              class="backup-action"
              :title="t(state.mac ? 'backups.revealMac' : 'backups.reveal')"
              :aria-label="revealAriaLabel(index)"
              :disabled="busy"
              @click="reveal(entry)"
            >
              <FolderOpen class="ico sm" aria-hidden="true" />
            </button>
            <button
              type="button"
              class="backup-action"
              :title="deleteBlockedReason(index) || t('backups.delete')"
              :aria-label="deleteAriaLabel(index)"
              :disabled="deleteDisabled(index)"
              @click="previewDelete(entry, index)"
            >
              <Trash2 class="ico sm" aria-hidden="true" />
            </button>
          </span>
        </li>
      </ul>
      <p v-if="truncated" class="sub">{{ t('backups.recent') }}</p>
      <p class="sub">{{ t('backups.note') }}</p>
    </template>
  </template>
</template>

<style scoped>
.retry-row { display: flex; margin: 12px 0 8px; }
.flat-list { font-variant-numeric: tabular-nums; }
.flat-list .right + .right { flex: 0 0 6em; }
.files li { grid-template-columns: minmax(0, 1.8fr) minmax(0, .9fr) minmax(0, .9fr) auto; }
.backup-time { display: flex; flex-direction: column; gap: 2px; min-width: 0; color: var(--ink); font-size: 14px; }
.backup-protected { font-size: 12px; color: var(--green); }
.backup-actions { display: flex; align-items: center; gap: 2px; }
.backup-action { width: 30px; height: 30px; border-radius: 8px; flex: none; color: var(--muted); }
.backup-action:hover:not(:disabled) { color: var(--ink); }
</style>
