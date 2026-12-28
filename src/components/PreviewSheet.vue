<script setup lang="ts">
import { computed, ref, watch } from 'vue'
import { Archive, FolderOpen, History, MessageSquare, RefreshCw, ShieldCheck, Trash2, User } from 'lucide-vue-next'
import Layer from './Layer.vue'
import PreviewImpact from './PreviewImpact.vue'
import SessionLabel, { repairChoices } from './SessionLabel.vue'
import RepairProgress from './RepairProgress.vue'
import type { Preview, ResolvedLanguage, Rule, View } from '../contract'
import { previewCurrent, type Session } from '../session'
import {
  accountText, profileDisplay, backupRows, bytesText, deferredTitleText, numberText, providerDisplayName,
  relayWarningText, repairConfirmButtonText, repairHitsText, repairSummaryText,
  retentionConfirmText, retentionCountText, retentionDeleteSummaryText, retentionRuleSummary, retentionText,
  retentionTitleText, ruleTitle, transferCountText, workspaceId, type CopyKey, type Translate,
} from '../copy'

const props = defineProps<{ view: View; preview: Preview; session: Session; t: Translate; language: ResolvedLanguage }>()

const emit = defineEmits<{ cancel: [] }>()
const icons = { paths: FolderOpen, bind: User, sync: RefreshCw, rule: Archive, repair: MessageSquare, retention: ShieldCheck, recovery: History, deleteBackup: Trash2 }

// Keep the details tied to the token even if a tray action invalidates the preview.
const state = computed(() => props.preview.verified)
const before = computed(() => props.preview.before)
const kind = computed(() => props.preview.kind)
const current = computed(() => previewCurrent(props.preview, props.view.state))
const repairRun = computed(() => kind.value === 'repair' && props.view.repairProgress?.phase === 'repair'
  ? props.view.repairProgress : null)
const sync = computed(() => ['sync', 'bind', 'rule'].includes(kind.value))
const syncRun = computed(() => sync.value && props.view.confirming && props.view.syncProgress?.phase === 'sync' ? props.view.syncProgress : null)
const locked = computed(() => Boolean(props.view.busy || props.view.previewBusy || props.view.confirming ||
  props.preview.busy || syncRun.value))

const hasWritable = computed(() =>
  state.value.threads > state.value.busy || state.value.files > 0 || state.value.rows > 0)
const conflict = computed(() => kind.value === 'recovery' && !['before', 'after', 'mixed'].includes(state.value.backup.recovery))
const noWork = computed(() => kind.value === 'sync' && state.value.trusted && !state.value.paused && !hasWritable.value)
const bindFirst = computed(() => kind.value === 'bind' && !before.value.primary)
const firstTrust = computed(() => kind.value === 'sync' && before.value.catalog && before.value.primary &&
  !before.value.trusted && !before.value.trusts.length)
const waitingOnly = computed(() => noWork.value && state.value.busy > 0 && state.value.writable && current.value)
const explainTrust = computed(() => kind.value === 'bind' || !state.value.trusted)

const repairIds = computed(() => props.preview.repairIds ?? [])
const repairItems = computed(() => {
  const ids = new Set(repairIds.value)
  return repairChoices(before.value.sessions, props.language).filter(item => ids.has(item.id))
})
const repairReady = computed(() => repairItems.value.length > 0 &&
  repairItems.value.length === repairIds.value.length && state.value.repairs > 0)

const deleteEntry = computed(() => kind.value === 'deleteBackup'
  ? backupRows(before.value.backup.entries, props.language).find(entry => entry.id === props.preview.arg) ?? null
  : null)

const retentionAfter = computed(() => {
  if (props.preview.arg.startsWith('count:')) {
    const count = Number(props.preview.arg.slice('count:'.length))
    return { days: before.value.retention, count: Number.isFinite(count) ? count : state.value.retentionCount }
  }
  const days = Number(props.preview.arg)
  return { days: Number.isFinite(days) ? days : state.value.retention, count: before.value.retentionCount }
})

const pendingTransfer = computed(() => sync.value && Boolean(state.value.transfers?.length))
const ownershipOnly = computed(() => pendingTransfer.value && !state.value.currentTrust)
const needsTransfer = computed(() => pendingTransfer.value && !ownershipOnly.value)
const needsProvider = computed(() => sync.value && state.value.provider === 'custom' && state.value.providerTrusted === false)
const ownerReview = computed(() => kind.value === 'sync' && state.value.provider === 'custom' &&
  state.value.providerTrusted && !state.value.currentTrust)
const consent = ref(false)
watch(() => props.preview.token, () => { consent.value = false }, { flush: 'sync' })
function person(id: string) {
  if (!id) return props.t('transfer.partial')
  const name = profileDisplay(state.value, id)?.text
  if (!name) return id
  // Show local identity codes when a display name and email would be ambiguous.
  const duplicate = state.value.profiles.some(p => p.id !== id && profileDisplay(state.value, p.id)?.text === name)
  return duplicate ? name + ' (' + id + ')' : name
}
const dialogTitle = computed(() => {
  if (ownershipOnly.value && kind.value === 'sync') return props.t('owner.review')
  if (needsTransfer.value && kind.value === 'sync') return props.t('transfer.title')
  if (ownerReview.value) return props.t('api.ownerTitle')
  if (repairRun.value) return props.t('diagnostics.repair.title')
  if (syncRun.value) return props.t('status.working')
  switch (kind.value) {
    case 'paths':
      return props.t('settings.paths.review')
    case 'bind':
      return props.t(bindFirst.value ? 'preview.title.bind' : 'preview.title.rebind')
    case 'rule':
      return props.t(state.value.trusted ? 'preview.title.rule' : 'preview.title.ruleTrust')
    case 'repair':
      return props.t('preview.title.repair')
    case 'retention':
      return retentionTitleText(state.value.backup.expired, retentionAfter.value.days, retentionAfter.value.count, props.language)
    case 'deleteBackup':
      return props.t('preview.title.deleteBackup')
    case 'recovery':
      if (conflict.value) return props.t('preview.title.recoveryConflict')
      if (state.value.backup.recovery === 'mixed') return props.t('preview.title.recoveryMixed')
      return props.t('preview.title.recovery')
    default:
      if (!state.value.trusted) {
        return props.t(hasWritable.value ? 'preview.title.syncTrust' : 'preview.title.syncTrustOnly')
      }
      if (state.value.paused && !hasWritable.value) return props.t('preview.title.syncResume')
      if (noWork.value && state.value.busy) return deferredTitleText(state.value.busy, props.language)
      if (noWork.value) return props.t('preview.title.syncNoop')
      return props.t('preview.title.sync')
  }
})

const confirmButtonText = computed(() => {
  if (ownershipOnly.value) return props.t('owner.save')
  if (needsTransfer.value && kind.value === 'sync') return props.t('transfer.action')
  if (ownerReview.value) return props.t(hasWritable.value ? 'api.ownerAction' : 'api.ownerOnly')
  switch (kind.value) {
    case 'paths':
      return props.t('settings.paths.commit')
    case 'bind':
      return props.t(bindFirst.value ? 'preview.confirm.bind' : 'preview.confirm.rebind')
    case 'rule':
      if (!state.value.trusted) return props.t('preview.confirm.ruleEnable')
      if (before.value.paused) return props.t('preview.confirm.ruleResume')
      return props.t('preview.confirm.rule')
    case 'repair':
      return repairConfirmButtonText(repairItems.value.length, props.language)
    case 'retention':
      return retentionConfirmText(state.value.backup.expired, props.language)
    case 'deleteBackup':
      return props.t('preview.confirm.deleteBackup')
    case 'recovery':
      if (state.value.backup.recovery === 'after') return props.t('preview.confirm.recoveryKeep')
      return props.t(state.value.backup.recovery === 'mixed' ? 'preview.confirm.recovery' : 'preview.confirm.recoveryFinish')
    default:
      if (!state.value.trusted) {
        return props.t(hasWritable.value ? 'preview.trust' : 'preview.trustOnly')
      }
      if (state.value.paused && !hasWritable.value) return props.t('actions.resume')
      return props.t('preview.confirm.sync')
  }
})

const showConfirm = computed(() => !conflict.value && !noWork.value &&
  !(kind.value === 'repair' && !repairReady.value) &&
  !(kind.value === 'deleteBackup' && !deleteEntry.value))
const enabled = computed(() => !locked.value && current.value && Boolean(props.preview.token.trim()) &&
  (kind.value === 'paths' ? Boolean(state.value.pathChange) : state.value.writable))

const relayName = computed(() => providerDisplayName(state.value, props.t))
const showRelayConsent = computed(() => state.value.provider === 'custom')
const autoNote = computed(() => {
  if (ownershipOnly.value) return ''
  if (needsTransfer.value && state.value.paused) return props.t('preview.resume')
  if (firstTrust.value && hasWritable.value) return props.t('preview.auto')
  if (kind.value === 'rule' && !state.value.trusted) return props.t(before.value.paused ? 'preview.resume' : 'preview.auto')
  if (kind.value === 'sync' && before.value.paused && hasWritable.value) return props.t('preview.resume')
  return ''
})
const retentionSummary = computed(() => {
  const { days, count } = retentionAfter.value
  return days || count ? retentionRuleSummary(days, count, props.language) : props.t('preview.retentionOff')
})
const compareWorkspaces = computed(() => kind.value === 'bind' && !bindFirst.value &&
  workspaceId(before.value.primary) !== workspaceId(state.value.primary) &&
  accountText(before.value, before.value.primary, props.t) === accountText(state.value, state.value.primary, props.t))
const retentionBeforeDays = computed(() => retentionText(before.value.retention, props.t))
const retentionAfterDays = computed(() => retentionText(retentionAfter.value.days, props.t))
const retentionBeforeCount = computed(() => retentionCountText(before.value.retentionCount, props.language, props.t))
const retentionAfterCount = computed(() => retentionCountText(retentionAfter.value.count, props.language, props.t))
const daysChanged = computed(() => before.value.retention !== retentionAfter.value.days)
const countChanged = computed(() => before.value.retentionCount !== retentionAfter.value.count)

const changedFolders = computed(() => {
  const next = state.value.pathChange
  if (!next) return []
  const folders = [
    { label: props.t('settings.paths.home'), from: before.value.home, to: next.home },
    { label: props.t('settings.paths.cc'), from: before.value.cc, to: next.cc },
  ]
  if (next.previousSqlite !== before.value.home || next.sqlite !== next.home) {
    folders.push({ label: props.t('settings.paths.sqlite'), from: next.previousSqlite, to: next.sqlite })
  }
  return folders.filter(folder => folder.from !== folder.to)
})

const rules: Rule[] = ['fixed', 'follow']
function switchRule(rule: Rule) {
  if (!enabled.value || state.value.followArchived === (rule === 'follow')) return
  if (firstTrust.value) void props.session.previewFirstRule(rule)
  else void props.session.previewBind(rule)
}
</script>

<template>
  <Layer :icon="icons[kind]" :title="dialogTitle" :close-label="t('preview.close')" :locked="locked" @close="emit('cancel')">
    <template v-if="sync">
      <template v-if="syncRun">
        <RepairProgress :progress="syncRun" :language="language" :t="t" compact />
      </template>
      <template v-else>
        <template v-if="bindFirst || firstTrust">
          <h3>{{ t('preview.bindRule') }}</h3>
          <div class="panel">
            <label v-for="rule in rules" :key="rule" class="row">
              <span class="grow"><b>{{ t(ruleTitle(rule)) }}</b>
                <small>{{ t(rule === 'fixed' ? 'settings.rule.fixedDesc' : 'settings.rule.followDesc') }}</small>
              </span>
              <input
                type="radio"
                name="binding"
                :aria-label="t(ruleTitle(rule))"
                :disabled="!enabled"
                :checked="(rule === 'follow') === state.followArchived"
                @change="switchRule(rule)"
              />
            </label>
          </div>
          <p v-if="view.previewBusy" role="status" class="sub">{{ t('preview.refreshing') }}</p>
        </template>
        <dl v-else-if="kind === 'bind'" class="facts">
          <div class="fact"><dt>{{ t('preview.bindBefore') }}</dt><dd class="account-text">{{ accountText(before, before.primary, t) }}
            <small v-if="compareWorkspaces">{{ t('identity.workspace') }} {{ workspaceId(before.primary) }}</small>
          </dd></div>
          <div class="fact"><dt>{{ t('preview.bindAfter') }}</dt><dd class="account-text">{{ accountText(state, state.primary, t) }}
            <small v-if="compareWorkspaces">{{ t('identity.workspace') }} {{ workspaceId(state.primary) }}</small>
          </dd></div>
        </dl>
        <template v-else-if="kind === 'rule'">
          <dl class="facts">
            <div class="fact"><dt>{{ t('preview.ruleBefore') }}</dt><dd>{{ t(ruleTitle(before.followArchived ? 'follow' : 'fixed')) }}</dd></div>
            <div class="fact"><dt>{{ t('preview.ruleAfter') }}</dt><dd>{{ t(ruleTitle(state.followArchived ? 'follow' : 'fixed')) }}</dd></div>
          </dl>
          <p v-if="!before.followArchived && state.followArchived" class="sub">{{ t('settings.rule.followDesc') }}</p>
          <p v-else-if="before.followArchived && !state.followArchived" class="sub">{{ t('settings.rule.fixedDesc') }}</p>
        </template>

        <section v-if="needsTransfer" class="transfers">
          <h3 v-if="kind !== 'sync'">{{ t('transfer.title') }}</h3>
          <div v-for="(pair, i) in state.transfers" :key="i" class="transfer">
            <span>{{ person(pair.from) }} → <b>{{ person(pair.to) }}</b></span>
            <small>{{ transferCountText(pair.count, language) }}</small>
          </div>
          <p class="sub">{{ t('transfer.scope') }}</p>
          <label class="consent"><input type="checkbox" v-model="consent" :disabled="!enabled || needsProvider" />
            {{ t('transfer.consent') }}</label>
        </section>
        <PreviewImpact :ownership-only="ownershipOnly" :snapshot="state" :language="language" :t="t" :waiting-only="waitingOnly" :show-noop="!noWork" />
        <p v-if="autoNote" class="sub">{{ autoNote }}</p>
        <p v-if="explainTrust" class="sub sync-notes">
          {{ [t('preview.allProjectsNote'), t('preview.trustScope'), showRelayConsent ? t('scope.note') : ''].join(language === 'en' ? ' ' : '').trim() }}
        </p>
      </template>
    </template>

    <template v-else-if="kind === 'paths'">
      <dl class="facts">
        <div v-for="folder in changedFolders" :key="folder.label" class="fact">
          <dt>{{ folder.label }}</dt>
          <dd><small>{{ folder.from || t('settings.paths.unknown') }}</small>→ {{ folder.to || t('settings.paths.auto') }}</dd>
        </div>
      </dl>
    </template>

    <template v-else-if="kind === 'repair'">
      <template v-if="repairRun">
        <RepairProgress :progress="repairRun" :language="language" :t="t" />
      </template>
      <p v-else-if="!repairReady">{{ t('preview.repairEmpty') }}</p>
      <template v-else>
        <p class="repair-summary">{{ repairSummaryText(repairItems.length, state.repairs, language) }}</p>
        <p class="sub">{{ t('preview.repairNote') }}</p>
        <div class="panel" role="list">
          <div v-for="item in repairItems" :key="item.id" class="row" role="listitem">
            <SessionLabel :choice="item" :language="language" />
            <span class="right">{{ repairHitsText(item.hits, language) }}</span>
          </div>
        </div>
      </template>
    </template>

    <template v-else-if="kind === 'retention'">
      <dl class="facts">
        <div class="fact">
          <dt>{{ t('preview.retentionDays') }}</dt>
          <dd>{{ daysChanged ? `${retentionBeforeDays} → ${retentionAfterDays}` : retentionAfterDays }}</dd>
        </div>
        <div class="fact">
          <dt>{{ t('preview.retentionCount') }}</dt>
          <dd>{{ countChanged ? `${retentionBeforeCount} → ${retentionAfterCount}` : retentionAfterCount }}</dd>
        </div>
      </dl>
      <p class="sub">{{ retentionSummary }}</p>
      <p :class="state.backup.expired ? 'alert' : 'sub'">
        {{ retentionDeleteSummaryText(state.backup.expired, language) }}<template v-if="state.backup.expired">{{ language === 'en' ? ' ' : '' }}{{ t('preview.retentionNote') }}</template>
      </p>
    </template>

    <template v-else-if="kind === 'deleteBackup'">
      <template v-if="deleteEntry">
        <dl class="facts">
          <div class="fact"><dt>{{ t('history.time') }}</dt><dd>{{ deleteEntry.detailTime }}</dd></div>
          <div class="fact"><dt>{{ t('preview.files') }}</dt><dd>{{ numberText(deleteEntry.files, language) }}</dd></div>
          <div class="fact"><dt>{{ t('preview.entries') }}</dt><dd>{{ numberText(deleteEntry.rows, language) }}</dd></div>
          <div class="fact"><dt>{{ t('preview.backupSize') }}</dt><dd>{{ bytesText(deleteEntry.bytes, language) }}</dd></div>
        </dl>
        <p>{{ t('preview.deleteBackupScope') }}</p>
        <p class="sub">{{ t('preview.deleteBackupIrreversible') }}</p>
      </template>
      <p v-else class="alert" role="alert">{{ t('preview.deleteBackupUnavailable') }}</p>
    </template>

    <template v-else>
      <p :class="{ alert: conflict }">{{ t(`recovery.${state.backup.recovery}` as CopyKey) }}</p>
      <dl v-if="!conflict" class="facts">
        <div class="fact"><dt>{{ t('preview.files') }}</dt><dd>{{ numberText(state.files, language) }}</dd></div>
        <div class="fact"><dt>{{ t('preview.entries') }}</dt><dd>{{ numberText(state.rows, language) }}</dd></div>
      </dl>
      <p>{{ t(`recoveryAction.${state.backup.recovery}` as CopyKey) }}</p>
      <p v-if="!conflict" class="sub">{{ t('preview.paused') }}</p>
    </template>

    <template v-if="!repairRun && !syncRun" #footer>
      <p v-if="!current" class="alert preview-note" role="alert">{{ t('preview.stale') }}</p>
      <p v-else-if="kind === 'paths'" class="alert preview-note">{{ t('settings.paths.warning') }}</p>
      <p v-else-if="!state.writable" class="alert preview-note">{{ t('hint.readonly') }}</p>
      <p v-else-if="!preview.token && !conflict" class="alert preview-note">{{ t('preview.tokenMissing') }}</p>
      <div v-else-if="sync && showRelayConsent && !noWork" class="alert preview-note relay-warning">
        <p>{{ relayWarningText(relayName, language) }}</p>
        <p>{{ t(needsProvider ? 'api.required' : 'preview.apiKeyNote') }}</p>
        <p v-if="ownershipOnly && !needsProvider">{{ t('owner.note') }}</p>
        <p v-if="needsTransfer && !consent && !needsProvider">{{ t('transfer.review') }}</p>
      </div>
      <p v-else-if="ownershipOnly" class="sub preview-note">{{ t('owner.note') }}</p>
      <p v-else-if="needsTransfer && !consent" class="sub preview-note">{{ t('transfer.review') }}</p>
      <p v-else-if="sync && explainTrust" class="sub preview-note">{{ t('scope.note') }}</p>
      <span v-if="view.confirming" class="footer-status" role="status">{{ t('common.working') }}</span>
      <button type="button" class="action" :disabled="locked" @click="emit('cancel')">{{ t(!showConfirm ? 'preview.closeOnly' : kind === 'repair' ? 'preview.editSelection' : 'preview.cancel') }}</button>
      <button v-if="showConfirm" type="button" class="action primary" :class="{ destructive: kind === 'paths' || kind === 'deleteBackup' || (kind === 'retention' && state.backup.expired) }" :disabled="!enabled || needsProvider || (needsTransfer && !consent)" @click="session.confirm(ownershipOnly ? 'ownership' : needsTransfer && consent ? 'transfer' : 'sync')">
        {{ confirmButtonText }}
      </button>
    </template>
  </Layer>
</template>

<style scoped>
.transfers { display: grid; gap: 8px; margin-bottom: 12px; }
.transfer { display: flex; align-items: center; gap: 12px; overflow-wrap: anywhere; font-size: 13px; }
.transfer span { flex: 1; }
.transfer small { color: var(--muted); }
.consent { display: flex; align-items: center; gap: 8px; font-size: 14px; font-weight: 500; cursor: pointer; }
.consent input { width: 16px; height: 16px; accent-color: var(--body); flex: none; }
.preview-note { flex: 0 0 100%; min-width: 0; overflow-wrap: anywhere; line-height: 1.5; }
.alert.preview-note { padding: 9px 12px; }
.relay-warning p + p { margin-top: 3px; }
@media (max-height: 560px) {
  .preview-note { line-height: 1.4; }
  .alert.preview-note { padding: 7px 12px; }
}
.repair-summary { color: var(--ink); font-weight: 550; }
.footer-status { font-size: 13px; color: var(--muted); margin-right: auto; }
</style>
