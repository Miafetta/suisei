<script setup lang="ts">
import { computed, nextTick, onBeforeUnmount, ref, watch } from 'vue'
import { Activity, ChevronRight, MessageSquare, User } from 'lucide-vue-next'
import Layer from './Layer.vue'
import ProviderIcon from './ProviderIcon.vue'
import SessionLabel, { repairChoices } from './SessionLabel.vue'
import RepairProgress from './RepairProgress.vue'
import type { ResolvedLanguage, View, WireSnapshot } from '../contract'
import type { Session } from '../session'
import {
  accountText, destinations, endpointLabel, providerDisplayName, relayWarningText, repairAllText, repairCheckedFoundText,
  repairDoneText, repairHitsText, repairRescanFoundText, repairEmptyText, readOnlyHint,
  repairSelectedText, repairSkippedText, sourceLabel, type Translate,
} from '../copy'

const props = defineProps<{
  view: View
  session: Session
  t: Translate
  language: ResolvedLanguage
}>()
const emit = defineEmits<{ (e: 'suppress-global-error', value: boolean): void }>()

type DiagnosticsDialog = 'connection' | 'repair' | null
type CandidateState = 'idle' | 'loading' | 'ready' | 'failed'

const state = computed(() => props.view.state)
const busy = computed(() => Boolean(props.view.busy) || props.view.previewBusy || props.view.confirming || props.view.cancelling)
const dialog = ref<DiagnosticsDialog>(null)
const candidateState = ref<CandidateState>('idle')
const scanning = computed(() => candidateState.value === 'loading')
const selectedIds = ref(new Set<string>())
const repairList = ref<InstanceType<typeof Layer>>()
const selectionChanged = ref(false)
let repairScroll = 0
const repairDone = ref<{ sessions: number; records: number } | null>(null)
const isRescan = ref(false)
const scanErrorText = ref('')

const choices = computed(() => candidateState.value === 'ready' && !props.view.error
  ? repairChoices(state.value.sessions, props.language)
  : [])
const allChoiceIds = computed(() => choices.value.map(item => item.id))
const selectedChoiceIds = computed(() => allChoiceIds.value.filter(id => selectedIds.value.has(id)))
const repairUnavailable = computed(() => !state.value.writable ||
  state.value.status === 'recovery' ||
  state.value.backup.recovery !== 'none' ||
  Boolean(state.value.backup.token) ||
  (!state.value.primary && state.value.provider !== 'custom') || !state.value.trusted || state.value.status === 'error' || state.value.status === 'working')
const canRepair = computed(() => !repairUnavailable.value && !busy.value)
const repairLocked = computed(() => busy.value && !scanning.value)
const connectionVerified = computed(() => Boolean(state.value.provider) && !props.view.error &&
  state.value.status !== 'error' && state.value.status !== 'recovery')
const providerName = computed(() => providerDisplayName(state.value, props.t))
const connectionText = computed(() => connectionVerified.value && state.value.provider
  ? `${providerName.value} · ${props.t('diagnostics.direct')}`
  : providerName.value)
const activeAccount = computed(() => {
  const { id } = destinations(state.value, props.t).active
  return accountText(state.value, id, props.t)
})
const repairHint = computed(() => {
  if (!state.value.writable) return readOnlyHint('repair', state.value, props.t)
  if (state.value.status === 'recovery' || state.value.backup.recovery !== 'none' || state.value.backup.token) {
    return props.t('diagnostics.repair.blockedRecovery')
  }
  if (state.value.status === 'working') return props.t('diagnostics.repair.blockedWorking')
  if (state.value.status === 'error') return props.t('hint.error')
  if (!state.value.primary && state.value.provider !== 'custom') return props.t('diagnostics.repair.blockedPrimary')
  if (!state.value.trusted) return props.t('diagnostics.repair.blockedUntrusted')
  return props.t('diagnostics.repair.hintShort')
})
const skippedText = computed(() => repairSkippedText(state.value.scanBusy, state.value.scanFailed, props.language))
const scanSummary = computed(() => {
  if (choices.value.length > 0) {
    return isRescan.value
      ? repairRescanFoundText(choices.value.length, props.language)
      : repairCheckedFoundText(state.value.scanChecked, choices.value.length, props.language)
  }
  if (state.value.scanChecked === 0 && (state.value.scanBusy > 0 || state.value.scanFailed > 0)) {
    return props.t('diagnostics.repair.allSkipped')
  }
  return repairEmptyText(state.value.scanChecked, props.language, Boolean(skippedText.value))
})
const rescanFailed = computed(() => Boolean(repairDone.value) && !scanning.value &&
  (Boolean(props.view.error) || candidateState.value === 'failed'))
const suppressGlobalError = computed(() =>
  dialog.value === 'repair' &&
  !scanning.value &&
  Boolean(props.view.error) &&
  Boolean(scanErrorText.value) &&
  props.view.error === scanErrorText.value &&
  (rescanFailed.value || candidateState.value === 'failed'))

watch(suppressGlobalError, value => emit('suppress-global-error', value), { immediate: true })
onBeforeUnmount(() => emit('suppress-global-error', false))

function openConnection() { if (!busy.value) dialog.value = 'connection' }
function closeDialog() {
  if (repairLocked.value) return
  if (dialog.value === 'repair') {
    if (scanning.value) void props.session.cancelScan()
    if (scanErrorText.value && props.view.error === scanErrorText.value) props.session.dismissError()
    candidateState.value = 'idle'
    repairDone.value = null
    isRescan.value = false
    scanErrorText.value = ''
  }
  dialog.value = null
}
async function openRepair(rescan = false) {
  if (!canRepair.value || dialog.value) return
  selectedIds.value.clear()
  selectionChanged.value = false
  isRescan.value = rescan
  scanErrorText.value = ''
  candidateState.value = 'loading'
  dialog.value = 'repair'
  const loaded = await props.session.candidates()
  if (dialog.value === 'repair') {
    candidateState.value = loaded ? 'ready' : 'failed'
    scanErrorText.value = loaded ? '' : props.view.error
  }
}

async function returnToRepair(before: WireSnapshot) {
  const checked = new Set(selectedIds.value)
  await openRepair()
  if (dialog.value !== 'repair' || candidateState.value !== 'ready') return
  const now = state.value
  const sameTarget = before.home === now.home && before.cc === now.cc && before.currentTrust === now.currentTrust &&
    before.primary === now.primary && before.login === now.login && before.active === now.active &&
    before.provider === now.provider && before.endpoint === now.endpoint && before.followArchived === now.followArchived
  if (sameTarget && canRepair.value) {
    const previous = new Map(before.sessions.filter(item => checked.has(item.id)).map(item => [item.id, item]))
    for (const item of now.sessions) {
      const old = previous.get(item.id)
      if (old && old.hits === item.hits && old.title === item.title && old.project === item.project &&
          old.archived === item.archived && old.updatedAt === item.updatedAt) selectedIds.value.add(item.id)
    }
  }
  selectionChanged.value = !sameTarget || checked.size !== selectedIds.value.size
  await nextTick()
  const body = repairList.value?.body
  if (body && !selectionChanged.value) body.scrollTop = repairScroll
}
defineExpose({ returnToRepair })

watch(() => props.view.preview, (preview, previous) => {
  if (preview) {
    if (preview.kind === 'repair') repairScroll = repairList.value?.body?.scrollTop ?? 0
    dialog.value = null
    candidateState.value = 'idle'
    repairDone.value = null
    isRescan.value = false
    scanErrorText.value = ''
    return
  }
  if (previous?.kind === 'repair' && props.view.notice?.kind === 'repair' && canRepair.value) {
    repairDone.value = { sessions: previous.verified.threads, records: previous.verified.repairs }
    // Avoid showing a duplicate toast while the inline repair receipt is visible.
    props.session.dismissNotice()
    void openRepair(true)
  }
})
</script>

<template>
  <h2>{{ t('diagnostics.checks') }}</h2>
  <div class="panel">
    <button type="button" class="row" :disabled="busy" @click="openConnection">
      <Activity class="ico" aria-hidden="true" />
      <span class="grow"><b>{{ t('diagnostics.connection') }}</b></span>
      <span class="right conn-right">
        <ProviderIcon v-if="connectionVerified && state.provider" :kind="state.provider" class="conn-ico" />
        <span>{{ connectionText }}</span>
      </span>
      <ChevronRight class="ico sm chev" aria-hidden="true" />
    </button>
    <div class="row">
      <User class="ico" aria-hidden="true" />
      <span class="grow"><b>{{ t(state.provider === 'custom' ? 'routes.label' : 'identity.source') }}</b></span>
      <span class="right">{{ sourceLabel(state, t) }}</span>
    </div>
  </div>

  <template v-if="state.primary || state.provider === 'custom'">
    <div class="panel repair-entry">
      <button type="button" class="row" :disabled="!canRepair" @click="openRepair(false)">
        <MessageSquare class="ico" aria-hidden="true" />
        <span class="grow">
          <b>{{ t('diagnostics.repair.title') }}</b>
          <small>{{ repairHint }}</small>
        </span>
        <ChevronRight class="ico sm chev" aria-hidden="true" />
      </button>
    </div>
  </template>

  <Transition name="layer">
    <Layer
      v-if="dialog === 'connection'"
      key="connection"
      :icon="Activity"
      :title="t('diagnostics.connection')"
      :close-label="t('nav.close')"
      :locked="busy"
      @close="closeDialog"
    >
      <p v-if="view.error" class="alert" role="alert">{{ view.error }}</p>
      <dl class="facts">
        <div class="fact">
          <dt>{{ t('diagnostics.provider') }}</dt>
          <dd class="conn-dd">
            <ProviderIcon v-if="state.provider" :kind="state.provider" class="conn-ico" />
            <span>{{ providerName }}</span>
          </dd>
        </div>
        <div v-if="connectionVerified && state.provider" class="fact">
          <dt>{{ t('diagnostics.mode') }}</dt>
          <dd>{{ t('diagnostics.direct') }}</dd>
        </div>
        <div v-if="state.provider === 'custom'" class="fact">
          <dt>{{ t('routes.endpoint') }}</dt>
          <dd class="conn-url">
            <span>{{ endpointLabel(state.endpoint, t) || t('identity.unknown') }}</span>
            <small v-if="state.endpoint !== '•••' && state.endpoint.includes('•••')" class="conn-redacted">{{ t('routes.endpointRedacted') }}</small>
          </dd>
        </div>
        <div class="fact">
          <dt>{{ t(state.provider === 'custom' ? 'routes.label' : 'identity.source') }}</dt>
          <dd>{{ sourceLabel(state, t) }}</dd>
        </div>
        <div class="fact">
          <dt>{{ t('routes.active') }}</dt>
          <dd class="account-text">{{ activeAccount }}</dd>
        </div>
      </dl>
      <p v-if="state.provider === 'custom'" class="alert">{{ relayWarningText(providerName, language) }}</p>
    </Layer>

    <Layer
      v-else-if="dialog === 'repair'"
      ref="repairList"
      key="repair"
      :icon="MessageSquare"
      :title="t('diagnostics.repair.title')"
      :close-label="t('nav.close')"
      :locked="repairLocked"
      @close="closeDialog"
    >
      <p v-if="repairDone" class="sub" role="status">
        {{ repairDoneText(repairDone.sessions, repairDone.records, language) }}
      </p>
      <RepairProgress v-if="scanning" :progress="view.repairProgress" :language="language" :t="t" />
      <template v-else-if="rescanFailed">
        <p class="alert" role="alert">{{ t('diagnostics.repair.rescanFailed') }}</p>
      </template>
      <template v-else-if="view.error">
        <p class="alert" role="alert">{{ view.error }}</p>
      </template>
      <template v-else-if="candidateState === 'failed'">
        <p class="alert" role="alert">{{ t('diagnostics.repair.scanFailed') }}</p>
      </template>
      <template v-else-if="candidateState === 'ready'">
        <p v-if="selectionChanged" class="alert" role="status">{{ t('diagnostics.repair.selectionChanged') }}</p>
        <p class="repair-result" role="status">{{ scanSummary }}</p>
        <p v-if="skippedText" class="alert" role="status">{{ skippedText }}</p>
        <div v-if="choices.length" class="panel">
          <label
            v-for="item in choices"
            :key="item.id"
            class="row repair-choice"
            :class="{ chosen: selectedIds.has(item.id) }"
          >
            <MessageSquare class="ico" aria-hidden="true" />
            <SessionLabel :choice="item" :language="language" />
            <span class="right">{{ repairHitsText(item.hits, language) }}</span>
            <input
              v-model="selectedIds"
              type="checkbox"
              :value="item.id"
              :disabled="!canRepair"
            />
          </label>
        </div>
        <p v-if="choices.length" class="sub">{{ t('diagnostics.repair.errorDetail') }}</p>
      </template>
      <template #footer>
        <button type="button" class="action" :class="{ 'repair-close': choices.length }" :disabled="repairLocked" @click="closeDialog">
          {{ t(scanning ? 'preview.cancel' : 'preview.closeOnly') }}
        </button>
        <template v-if="choices.length">
          <button
            v-if="selectedChoiceIds.length < choices.length"
            type="button"
            class="action"
            :class="{ primary: !selectedChoiceIds.length }"
            :disabled="!canRepair"
            @click="session.previewRepair(allChoiceIds)"
          >
            {{ repairAllText(choices.length, language, Boolean(skippedText)) }}
          </button>
          <button
            v-if="selectedChoiceIds.length"
            type="button"
            class="action primary"
            :disabled="!canRepair"
            @click="session.previewRepair(selectedChoiceIds)"
          >
            {{ repairSelectedText(selectedChoiceIds.length, language) }}
          </button>
        </template>
      </template>
    </Layer>
  </Transition>
</template>

<style scoped>
.repair-entry { margin-top: 16px; }
.conn-right { display: inline-flex; align-items: center; justify-content: flex-end; gap: 6px; }
.conn-dd { display: inline-flex; align-items: center; justify-content: flex-end; gap: 6px; }
.conn-ico { width: 15px; height: 15px; color: var(--body); }
.conn-url { overflow-wrap: anywhere; word-break: break-word; }
.conn-redacted { display: block; font-size: 11.5px; color: var(--warn); margin-top: 2px; }
.repair-result { color: var(--ink); font-weight: 550; }
.session-label + .right { flex-shrink: 0; font-size: 13px; color: var(--muted); }
.repair-close { margin-right: auto; }
.repair-choice { cursor: pointer; }
.repair-choice input { width: 18px; height: 18px; flex: none; margin: 0; accent-color: var(--button); cursor: pointer; }
.repair-choice input:focus-visible { outline: 2px solid var(--green); outline-offset: 2px; }
@media (forced-colors: none) {
  .repair-choice input { appearance: none; border: 1.5px solid var(--muted); border-radius: 5px; display: grid; place-items: center; }
  .repair-choice input:checked { background: var(--button); border-color: var(--button); }
  .repair-choice input:checked::before { content: ''; width: 5px; height: 9px; border: solid var(--bg); border-width: 0 2px 2px 0; transform: translateY(-1px) rotate(45deg); }
}
.repair-choice:hover, .repair-choice.chosen { background: var(--shade); }
</style>
