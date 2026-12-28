<script setup lang="ts">
import { computed, ref } from 'vue'
import type { Component } from 'vue'
import {
  Archive, CircleAlert, ShieldCheck, Eye, LockOpen, MessageCircle, Pause, Play, RefreshCw, RotateCcw, UserPlus, UserRound,
} from 'lucide-vue-next'
import StatusArt from './StatusArt.vue'
import ProviderIcon from './ProviderIcon.vue'
import Layer from './Layer.vue'
import ApiConsent from './ApiConsent.vue'
import AccountCatalog from './AccountCatalog.vue'
import RepairProgress from './RepairProgress.vue'
import type { ApiChoice, ResolvedLanguage, View, WireSnapshot } from '../contract'
import type { Session } from '../session'
import {
  accountText, dateText, deferredTitleText, destinations, messageText, pendingTitleText, profileDisplay,
  syncWaitingText, type Translate,
} from '../copy'

const props = defineProps<{
  view: View
  session: Session
  t: Translate
  language: ResolvedLanguage
}>()

type ArtMode = 'ok' | 'working' | 'pause' | 'setup' | 'confirm' | 'conflict' | 'recover'
type ActionKind = 'sync' | 'pause' | 'resume' | 'bind' | 'enable' | 'recover' | 'refresh' | 'accounts' | 'provider'

interface HomeAction {
  kind: ActionKind
  label: string
  icon: Component
  primary: boolean
  disabled?: boolean
  spin?: boolean
}

interface HomeContent {
  art: ArtMode
  title: string
  hint: string
  actions: HomeAction[]
}

interface RouteRow {
  key: string
  icon: Component
  title: string
  sub: string
  name: string
  email: string
  providerKind?: 'openai' | 'custom' | null
  providerLabel?: string
  detail?: string
  workspace?: string
}

const s = computed(() => props.view.preview?.before ?? props.view.state)
const writeOpen = ref(false)
const accountsOpen = ref(false)
const api = ref<ApiChoice>()
const enabling = ref(false)
const busy = computed(() => Boolean(props.view.busy) || props.view.previewBusy ||
  props.view.confirming || props.view.cancelling || enabling.value || Boolean(props.view.syncProgress))
const syncRun = computed(() => props.view.preview ? null : props.view.syncProgress)

const lastSyncText = computed(() => {
  const raw = s.value.lastSync
  if (!raw) return ''
  return dateText(raw, props.language)
})
const syncedHint = computed(() => lastSyncText.value
  ? `${props.t('meta.lastSync')} ${lastSyncText.value}`
  : '')

const home = computed<HomeContent>(() => {
  const state = s.value
  const tt = props.t
  const refresh = (): HomeAction => ({ kind: 'refresh', label: tt('nav.refresh'), icon: RefreshCw, primary: true })
  const viewPreview = (): HomeAction => ({ kind: 'sync', label: tt('actions.preview'), icon: Eye, primary: true })
  const accounts = (primary = false): HomeAction => ({
    kind: 'accounts', label: tt(primary ? 'catalog.choose' : 'catalog.title'), icon: UserRound, primary,
  })
  const reviewAccounts = () => state.catalog && !state.primary ? [accounts()] : []
  const recoveryPending = state.status === 'recovery' || state.backup.recovery !== 'none' || Boolean(state.backup.token)

  // Recovery outranks every other snapshot state; even conflicts expose only the read-only review.
  if (recoveryPending) {
    if (state.backup.recovery === 'conflict') {
      return {
        art: 'conflict', title: tt('home.conflict'), hint: tt('diagnostics.recovery.conflict'),
        actions: [{ kind: 'recover', label: tt('home.checkConflict'), icon: CircleAlert, primary: true }],
      }
    }
    return {
      art: 'recover', title: tt('status.recovery'), hint: tt('hint.recovery'),
      actions: state.mac && !state.writable
        ? [{ kind: 'enable', label: tt('actions.enableWrites'), icon: LockOpen, primary: true }]
        : [{ kind: 'recover', label: tt('diagnostics.recovery.open'), icon: RotateCcw, primary: true }],
    }
  }

  if (state.status === 'error') {
    const autoRetry = !state.paused && state.trusted && state.writable
    return {
      art: 'conflict', title: tt('status.error'),
      hint: messageText(state.message, tt, { autoRetry }) || tt('hint.error'),
      actions: [refresh(), ...reviewAccounts()],
    }
  }

  // macOS stays read-only until the separate explicit opt-in, including during setup.
  if (!state.writable) {
    if (state.mac) {
      return {
        art: 'conflict', title: tt('status.readonly'), hint: tt('hint.readonly'),
        actions: [{ kind: 'enable', label: tt('actions.enableWrites'), icon: LockOpen, primary: true }, ...reviewAccounts()],
      }
    }
    return { art: 'conflict', title: tt('status.readonly'), hint: tt('hint.readonly'), actions: [refresh()] }
  }
  if (state.status === 'readonly') {
    return { art: 'conflict', title: tt('status.readonly'), hint: tt('hint.readonly'), actions: [refresh()] }
  }

  if (syncRun.value || state.status === 'working') {
    const checking = syncRun.value?.phase === 'check'
    return {
      art: 'working', title: tt(checking ? 'sync.progress.check' : 'status.working'),
      hint: !checking && state.busy > 0 ? syncWaitingText(state.threads, state.busy, state.busyTitles, props.language, 'running') : '',
      actions: [],
    }
  }

  const setupMessage = messageText(state.message, tt)
  const setupIssue = Boolean(setupMessage) && !['primary_required', 'api_trusted', 'api_revoked'].includes(state.message)
  if (state.status === 'setup' || !state.primary) {
    if (state.primary) {
      return { art: 'conflict', title: tt('status.setup'), hint: setupIssue ? setupMessage : tt('hint.setup'), actions: [refresh()] }
    }
    if (setupIssue) {
      return { art: 'conflict', title: tt('status.error'), hint: setupMessage, actions: [refresh(), ...reviewAccounts()] }
    }
    if (state.catalog) {
      const available = state.catalog.accounts.some(a => a.selectable)
      return {
        art: 'setup', title: tt('catalog.choose'), hint: tt(available ? 'catalog.setup' : 'catalog.empty'),
        actions: available ? [accounts(true)] : [accounts(), refresh()],
      }
    }
    const hint = state.login.trim() ? tt('setup.bindHint') : tt('hint.setup')
    if (state.login.trim()) {
      return {
        art: 'setup', title: tt('status.setup'), hint,
        actions: [{ kind: 'bind', label: tt('settings.account.bindFirst'), icon: UserPlus, primary: true }],
      }
    }
    return { art: 'setup', title: tt('status.setup'), hint, actions: [refresh()] }
  }

  if (state.provider === 'custom' && state.catalog?.migrationFailed && !state.providerTrusted) {
    return { art: 'conflict', title: tt('api.importFailed'), hint: tt('api.importRetry'), actions: [refresh()] }
  }
  if (state.provider === 'custom' && state.providerTrusted === false) {
    const current = state.catalog?.providers.some(p => p.current && p.available && !p.trusted)
    return { art: 'confirm', title: tt('api.review'), hint: tt('api.required'),
      actions: current ? [{ kind: 'provider', label: tt('api.review'), icon: ShieldCheck, primary: true }] : [refresh()] }
  }
  if (state.transfers?.length && !state.currentTrust) {
    return { art: 'confirm', title: tt('owner.review'), hint: tt('owner.note'), actions: [viewPreview()] }
  }
  if (state.transfers?.length) {
    return { art: 'confirm', title: tt('transfer.title'), hint: tt(state.message === 'ownership_saved' ? 'owner.saved' : 'transfer.hint'), actions: [viewPreview()] }
  }
  if (state.provider === 'custom' && state.providerTrusted && !state.trusted) {
    return { art: 'confirm', title: tt('api.ownerTitle'), hint: tt('api.ownerHint'), actions: [viewPreview()] }
  }
  if (!state.trusted) {
    // Rust may report an untrusted target as waiting, paused or confirm; none may resume directly.
    const paused = state.paused || state.status === 'paused'
    const title = paused ? tt('status.paused') : state.status === 'waiting' ? tt('status.waiting') : tt('status.confirm')
    const approval = tt(state.catalog && !state.trusts.length ? 'catalog.approval' : 'hint.pausedUntrusted')
    const hint = paused
      ? (state.provider === 'custom'
        ? `${approval}${props.language === 'en' ? ' ' : ''}${tt('scope.context')}`
        : approval)
      : tt('hint.waiting')
    return { art: 'confirm', title, hint, actions: [viewPreview()] }
  }

  if (state.status === 'paused' || state.paused) {
    const hint = state.provider === 'custom' ? tt('scope.context') : tt('hint.paused')
    return {
      art: 'pause', title: tt('status.paused'), hint,
      actions: [{ kind: 'resume', label: tt('actions.resume'), icon: Play, primary: true }],
    }
  }

  const regularActions = (): HomeAction[] => [
    { kind: 'sync', label: tt('home.syncNow'), icon: RefreshCw, primary: true },
    { kind: 'pause', label: tt('actions.pause'), icon: Pause, primary: false },
  ]
  if (state.busy > 0) {
    return {
      art: 'pause', title: deferredTitleText(state.busy, props.language),
      hint: syncWaitingText(state.threads, state.busy, state.busyTitles, props.language, 'waiting'),
      actions: regularActions(),
    }
  }
  if (state.status === 'synced') {
    return { art: 'ok', title: tt('status.synced'), hint: syncedHint.value, actions: regularActions() }
  }
  return {
    art: 'working',
    title: pendingTitleText(state.threads, props.language),
    hint: tt('hint.ready'),
    actions: regularActions(),
  }
})

function accountLines(snapshot: WireSnapshot, id: string, fallback: string) {
  const profile = profileDisplay(snapshot, id)
  if (profile) return { name: profile.name, email: profile.name === profile.email ? '' : profile.email }
  return { name: id ? accountText(snapshot, id, props.t) : fallback, email: '' }
}

const routes = computed<RouteRow[]>(() => {
  const state = s.value
  const tt = props.t
  if (!state.primary) {
    return [{
      key: 'official-login', icon: UserRound, title: tt('identity.current'), sub: '',
      ...accountLines(state, state.login, tt('identity.none')),
      providerKind: state.provider === 'openai' ? 'openai' : null,
      providerLabel: state.provider === 'openai' ? tt('routes.routeOpenai') : '',
    }]
  }

  const route = destinations(state, tt)
  const activeSub = state.source === 'last'
    ? tt('identity.last')
    : state.source === 'primary' ? tt('identity.primary') : tt('home.follow')
  const archiveSub = state.followArchived ? tt('routes.follow') : tt('routes.fixed')

  return [
    {
      key: 'active', icon: MessageCircle, title: tt('routes.active'), sub: activeSub,
      workspace: route.active.workspace,
      ...accountLines(state, route.active.id, tt('identity.unknown')),
      providerKind: route.active.provider || null,
      providerLabel: route.active.provider ? route.active.route : '',
      detail: route.active.provider === 'custom' ? route.active.endpoint : '',
    },
    {
      key: 'archive', icon: Archive, title: tt('routes.archive'), sub: archiveSub,
      workspace: route.archive.workspace,
      ...accountLines(state, route.archive.id, tt('identity.unknown')),
      providerKind: route.archive.provider || null,
      providerLabel: route.archive.pinned && state.provider === 'custom'
        ? route.archive.route
        : (route.archive.provider === 'custom' && state.followArchived ? route.archive.route : ''),
      detail: route.archive.provider === 'custom' && state.followArchived ? route.active.endpoint : '',
    },
  ]
})

function run(kind: ActionKind) {
  if (busy.value) return
  switch (kind) {
    case 'sync': void props.session.previewSync(); break
    case 'pause': void props.session.pause(); break
    case 'resume': void props.session.resume(); break
    case 'bind': void props.session.previewBind(); break
    case 'provider': api.value = s.value.catalog?.providers.find(p => p.current && !p.trusted); break
    case 'accounts': accountsOpen.value = true; break
    case 'enable': writeOpen.value = true; break
    case 'recover': props.session.openRecovery(); break
    case 'refresh': void props.session.refresh(); break
  }
}

function closeWriteLayer() {
  if (!busy.value) writeOpen.value = false
}

async function confirmWrites() {
  if (busy.value) return
  enabling.value = true
  try {
    const enabled = await props.session.enableWrites()
    if (enabled) await props.session.refresh()
  } finally {
    enabling.value = false
    writeOpen.value = false
  }
}
</script>

<template>
  <section class="home" :class="{ 'has-progress': syncRun }">
    <ApiConsent v-if="api" :api="api" :view="view" :session="session" :t="t" @close="api = undefined" />
    <AccountCatalog v-else-if="accountsOpen" :view="view" :session="session" :t="t" @close="accountsOpen = false" />
    <div class="home-inner page">
      <div class="status">
        <StatusArt :mode="home.art" />
        <div class="status-summary" aria-live="polite">
          <div :key="home.title" class="status-copy">
            <h1>{{ home.title }}</h1>
            <p v-if="home.hint" :role="s.status === 'error' ? 'alert' : undefined">{{ home.hint }}</p>
          </div>
        </div>
        <RepairProgress v-if="syncRun" class="home-progress" :progress="syncRun" :language="language" :t="t" compact/>
        <div v-if="home.actions.length" class="actions">
          <button
            v-for="action in home.actions"
            :key="action.kind + action.label"
            type="button"
            class="action"
            :class="{ primary: action.primary, spin: action.spin }"
            :disabled="busy || action.disabled"
            @click="run(action.kind)"
          >
            <component :is="action.icon" class="ico" aria-hidden="true" />
            <span>{{ action.label }}</span>
          </button>
        </div>
      </div>

      <section v-if="(s.primary || s.login) && (s.provider || s.status !== 'error')" class="routes">
        <h2 v-if="s.primary">{{ !s.trusted && s.provider && s.status !== 'recovery' && s.backup.recovery === 'none' ? t('home.destinationsNext') : t('routes.label') }}</h2>
        <div class="panel">
          <div v-for="row in routes" :key="row.key" class="row">
            <span class="tile">
              <component :is="row.icon" class="ico" aria-hidden="true" />
            </span>
            <span class="grow">
              <b>{{ row.title }}</b>
              <small v-if="row.sub">{{ row.sub }}</small>
            </span>
            <span class="right">
              <strong class="account-name">{{ row.name }}</strong>
              <span v-if="row.email" class="account-email">{{ row.email }}</span>
              <span v-if="row.workspace" class="account-email">{{ t('identity.workspace') }} {{ row.workspace }}</span>
              <span v-if="row.providerLabel || row.detail" class="route-target">
                <span v-if="row.providerLabel" class="route-provider-line">
                  <ProviderIcon v-if="row.providerKind" :kind="row.providerKind" class="route-target-ico" />
                  <span>{{ row.providerLabel }}</span>
                </span>
                <span v-if="row.detail" class="route-target-url">{{ row.detail }}</span>
                <span v-if="row.detail && row.detail.includes('•••')" class="route-target-redacted">{{ t('routes.endpointRedacted') }}</span>
              </span>
            </span>
          </div>
        </div>
      </section>
    </div>

    <Transition name="layer">
      <Layer
        v-if="writeOpen"
      :icon="LockOpen"
        :title="t('dialog.writeTitle')"
        :close-label="t('nav.close')"
        :locked="busy"
        @close="closeWriteLayer"
      >
        <p>{{ t('dialog.writeBody') }}</p>
        <template #footer>
          <button type="button" class="action" :disabled="busy" @click="closeWriteLayer">{{ t('preview.cancel') }}</button>
          <button type="button" class="action primary" :class="{ spin: busy }" :disabled="busy" @click="confirmWrites">
            <RefreshCw v-if="busy" class="ico" aria-hidden="true" />
            <LockOpen v-else class="ico" aria-hidden="true" />
            <span>{{ t('dialog.writeConfirm') }}</span>
          </button>
        </template>
      </Layer>
    </Transition>
  </section>
</template>

<style scoped>
.status .home-progress { width: min(100%, 360px); margin: 8px 0 0; gap: 4px; }
.status .home-progress :deep(.repair-progress-head) { justify-content: flex-start; font-size: 14px; margin-bottom: 8px; }
.route-target { display: flex; flex-direction: column; align-items: flex-end; gap: 2px; margin-top: 4px; font-size: 12.5px; color: var(--muted); font-weight: 400; text-align: right; max-width: 100%; }
.route-provider-line { display: inline-flex; align-items: center; justify-content: flex-end; gap: 5px; max-width: 100%; color: var(--body); }
.route-target-ico { width: 15px; height: 15px; flex: none; color: var(--body); }
.route-target-url { font-size: 12px; color: var(--muted); overflow-wrap: anywhere; word-break: break-word; max-width: 100%; }
.route-target-redacted { font-size: 11.5px; color: var(--warn); }
@media (max-width: 460px) {
  .route-target { align-items: flex-start; text-align: left; }
  .route-provider-line { justify-content: flex-start; }
}
@media (max-height: 720px) {
  .home.has-progress .home-inner { padding-bottom: 24px; }
}
@media (max-height: 560px) {
  .home.has-progress .home-inner { padding-bottom: 8px; }
  .status .home-progress { margin-top: 5px; }
}
</style>
