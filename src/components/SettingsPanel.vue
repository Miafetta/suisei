<script setup lang="ts">
import { computed, nextTick, ref, watch } from 'vue'
import { Archive, ArrowUpDown, ChevronRight, FolderOpen, Languages, Monitor, RotateCcw, Shield, ShieldOff, Sun, User, X } from 'lucide-vue-next'
import ChoiceMenu from './ChoiceMenu.vue'
import AccountCatalog from './AccountCatalog.vue'
import TrustOrder from './TrustOrder.vue'
import ProviderIcon from './ProviderIcon.vue'
import RowMenu from './RowMenu.vue'
import TrustedTarget, { trustedTargets } from './TrustedTarget.vue'
import Layer from './Layer.vue'
import type { ResolvedLanguage, Rule, View } from '../contract'
import type { Session } from '../session'
import { accountText, moreActionsLabel, numberText, readOnlyHint, revokeTitleText, workspaceId, type Translate } from '../copy'
import { setTheme, theme } from '../theme'

const props = defineProps<{
  view: View
  session: Session
  t: Translate
  language: ResolvedLanguage
}>()

type SettingsDialog = 'account' | 'trusts' | 'revoke' | 'paths' | null

const state = computed(() => props.view.preview?.before ?? props.view.state)
const busy = computed(() => !props.session.idle(true))
const working = computed(() => state.value.status === 'working')
const changesBlocked = computed(() => !props.session.idle())
const dialog = ref<SettingsDialog>(null)
const trustList = ref<InstanceType<typeof Layer>>()
let trustScroll = 0
const revokeId = ref<string | null>(null)
const clearOnly = ref(false)
const directionCount = computed(() => state.value.trusts.find(t => t.id === revokeId.value)?.transferCount ?? 0)
const currentRule = computed<Rule>(() => state.value.followArchived ? 'follow' : 'fixed')
const allowed = computed(() => state.value.writable && state.value.backup.recovery === 'none' &&
  state.value.status !== 'recovery' && state.value.status !== 'working' && state.value.status !== 'error')
const differentLogin = computed(() => Boolean(state.value.primary && state.value.login.trim()) &&
  state.value.login !== state.value.primary && state.value.provider === 'openai')
const canRebind = computed(() => allowed.value && differentLogin.value)
const targets = computed(() => trustedTargets(state.value, props.t))
const orderStart = ref<HTMLButtonElement>()
const originalOrder = ref<string[] | null>(null)
const draftOrder = ref<string[]>([])
const orderBlocked = computed(() => changesBlocked.value || state.value.backup.recovery !== 'none')
const staleOrder = computed(() => originalOrder.value && (originalOrder.value.length !== targets.value.length ||
  originalOrder.value.some((id, index) => id !== targets.value[index].id)))
const orderChanged = computed(() => originalOrder.value?.some((id, index) => id !== draftOrder.value[index]))
function startOrder() {
  if (orderBlocked.value) return
  originalOrder.value = targets.value.map(item => item.id)
  draftOrder.value = originalOrder.value.slice()
}
function endOrder() {
  originalOrder.value = null
  draftOrder.value = []
  nextTick(() => orderStart.value?.focus({preventScroll:true}))
}
async function applyOrder() {
  if (originalOrder.value && !orderBlocked.value && !staleOrder.value && orderChanged.value &&
    await props.session.orderTrusts(originalOrder.value, draftOrder.value)) endOrder()
}
const revokeTarget = computed(() => targets.value.find(item => item.id === revokeId.value))
const ruleOptions = computed(() => [
  { value: 'fixed', label: props.t('settings.rule.fixedTitle') },
  { value: 'follow', label: props.t('settings.rule.followTitle') },
])
const ruleBlockedReason = computed(() => {
  if (!state.value.writable) return readOnlyHint('archive', state.value, props.t)
  if (state.value.backup.recovery !== 'none' || state.value.status === 'recovery') return props.t('diagnostics.repair.blockedRecovery')
  if (state.value.status === 'working') return props.t('diagnostics.repair.blockedWorking')
  if (state.value.status === 'error') return props.t('hint.error')
  if (!state.value.trusted) return props.t('diagnostics.repair.blockedRule')
  return ''
})
const themeOptions = computed(() => [
  { value: 'system', label: props.t('language.system') },
  { value: 'light', label: props.t('theme.light') },
  { value: 'dark', label: props.t('theme.dark') },
])
const languageOptions = computed(() => [
  { value: 'system', label: props.t('language.system') },
  { value: 'zh', label: props.t('language.zh') },
  { value: 'en', label: props.t('language.en') },
])
const accountHint = computed(() => {
  if (!state.value.writable) return readOnlyHint('account', state.value, props.t)
  if (state.value.status === 'error') return props.t('hint.error')
  if (canRebind.value) return props.t('settings.account.tip')
  if (state.value.status === 'recovery' || state.value.backup.recovery !== 'none') return props.t('diagnostics.repair.blockedRecovery')
  if (sameAccount.value) return props.t('settings.account.bindSame')
  if (working.value && differentLogin.value) return props.t('settings.account.wait')
  return props.t('settings.account.bindHint')
})
const primaryText = computed(() => accountText(state.value, state.value.primary, props.t, 'settings.account.primaryUnknown'))
const loginText = computed(() => accountText(state.value, state.value.login, props.t, 'settings.account.loginUnknown'))
const sameAccount = computed(() => Boolean(state.value.login && state.value.login === state.value.primary))
const missingProfiles = computed(() => targets.value.some(item =>
  item.missingProfile && (item.provider === 'openai' || item.needsOwner)))
const revokeTitle = computed(() => revokeTitleText(
  revokeTarget.value?.hasKnownName && revokeTarget.value.provider !== 'openai' &&
  targets.value.filter(item => item.heading === revokeTarget.value?.heading).length === 1
    ? revokeTarget.value.heading : '',
  props.language,
))
const revokeNote = computed(() => {
  const target = revokeTarget.value
  if (!target?.current) return props.t('settings.trusts.confirmOther')
  return state.value.paused
    ? props.t('settings.trusts.confirmCurrentPaused')
    : props.t('settings.trusts.confirmCurrentActive')
})

function openAccount() { if (!busy.value) dialog.value = 'account' }
function openTrusts() { if (!busy.value) dialog.value = 'trusts' }
function openPaths() { if (!busy.value) dialog.value = 'paths' }
function closeDialog() { if (!busy.value) dialog.value = null }
function askRevoke(id: string) {
  if (changesBlocked.value) return
  trustScroll = trustList.value?.body?.scrollTop ?? 0
  clearOnly.value = false
  revokeId.value = id
  dialog.value = 'revoke'
}
function cancelRevoke() {
  const id = revokeId.value
  revokeId.value = null
  dialog.value = 'trusts'
  nextTick(() => {
    const body = trustList.value?.body
    if (!body) return
    body.scrollTop = trustScroll
    const index = targets.value.findIndex(item => item.id === id)
    const trigger = body.querySelectorAll<HTMLButtonElement>('.row-menu-trigger')[index]
    if (trigger && !trigger.disabled) trigger.focus({ preventScroll: true })
  })
}

function onThemeChange(value: string) {
  if (value !== 'system' && value !== 'light' && value !== 'dark') return
  setTheme(value)
}
async function onRuleChange(value: string) {
  if (value !== 'fixed' && value !== 'follow') return
  if (value === currentRule.value || busy.value || !allowed.value || !state.value.trusted) return
  await props.session.previewRule(value)
}
async function onLanguageChange(value: string) {
  if (value !== 'system' && value !== 'zh' && value !== 'en') return
  if (value === state.value.language || changesBlocked.value) return
  await props.session.language(value)
}
async function toggleAutostart() {
  if (changesBlocked.value) return
  await props.session.autostart(!state.value.autostart)
}
async function bindPrimary() {
  if (busy.value || !canRebind.value) return
  if (await props.session.previewBind()) dialog.value = null
}
async function confirmRevoke() {
  const target = revokeTarget.value
  if (!target || changesBlocked.value) return
  if (await (clearOnly.value ? props.session.revokeTransfers(target.id) : props.session.revoke(target.id))) {
    revokeId.value = null
    dialog.value = null
  }
}
async function pickPath(folder: 'home' | 'cc') {
  if (changesBlocked.value) return
  if (await props.session.pick(folder)) dialog.value = null
}
async function resetPaths() {
  if (changesBlocked.value) return
  if (await props.session.resetPaths()) dialog.value = null
}

watch(() => props.view.preview, preview => {
  if (!preview) return
  dialog.value = null
  revokeId.value = null
})
</script>

<template>
  <h2>{{ t('settings.sync') }}</h2>
  <div class="panel">
    <template v-if="state.primary || state.catalog">
      <button type="button" class="row" :disabled="busy" @click="openAccount">
        <User class="ico" aria-hidden="true" />
        <span class="grow">
          <b>{{ t(state.catalog ? 'catalog.title' : 'settings.account.primary') }}</b>
          <small class="account-text"><template v-if="state.catalog && state.primary">{{ t('settings.account.primary') }}　</template>{{ primaryText }}</small>
        </span>
        <ChevronRight class="ico sm chev" aria-hidden="true" />
      </button>
      <div v-if="state.primary" class="row">
        <Archive class="ico" aria-hidden="true" />
        <span class="grow">
          <b>{{ t('routes.archive') }}</b>
          <small v-if="ruleBlockedReason">{{ ruleBlockedReason }}</small>
        </span>
        <ChoiceMenu
          :label="t('routes.archive')"
          :value="currentRule"
          :options="ruleOptions"
          :disabled="busy || !allowed || !state.trusted"
          @change="onRuleChange"
        />
      </div>
      <button type="button" class="row" :disabled="busy" @click="openTrusts">
        <Shield class="ico" aria-hidden="true" />
        <span class="grow"><b>{{ t('settings.trusts.title') }}</b></span>
        <span class="right">{{ numberText(state.trusts.length, language) }}</span>
        <ChevronRight class="ico sm chev" aria-hidden="true" />
      </button>
    </template>
    <div v-else class="row">
      <User class="ico" aria-hidden="true" />
      <span class="grow">
        <b>{{ t('settings.account.primaryUnknown') }}</b>
        <small>{{ t('settings.unbound') }}</small>
      </span>
    </div>
  </div>

  <h2>{{ t('settings.general') }}</h2>
  <p v-if="working" class="sub" role="status">{{ t('settings.changesBlocked') }}</p>
  <div class="panel">
    <div class="row">
      <Sun class="ico" aria-hidden="true" />
      <span class="grow"><b>{{ t('settings.theme') }}</b></span>
      <ChoiceMenu :label="t('settings.theme')" :value="theme" :options="themeOptions" @change="onThemeChange" />
    </div>
    <div class="row">
      <Languages class="ico" aria-hidden="true" />
      <span class="grow"><b>{{ t('settings.language.title') }}</b></span>
      <ChoiceMenu
        :label="t('settings.language.title')"
        :value="state.language"
        :options="languageOptions"
        :disabled="changesBlocked"
        @change="onLanguageChange"
      />
    </div>
    <button type="button" class="row" role="switch" :aria-checked="state.autostart" :disabled="changesBlocked" @click="toggleAutostart">
      <Monitor class="ico" aria-hidden="true" />
      <span class="grow"><b>{{ t('settings.autostart.title') }}</b></span>
      <span class="switch" :class="{ on: state.autostart }" aria-hidden="true" />
    </button>
    <button type="button" class="row" :disabled="busy" @click="openPaths">
      <FolderOpen class="ico" aria-hidden="true" />
      <span class="grow"><b>{{ t('settings.paths.title') }}</b></span>
      <ChevronRight class="ico sm chev" aria-hidden="true" />
    </button>
  </div>

  <AccountCatalog v-if="dialog === 'account' && state.catalog" :view="view" :session="session" :t="t" @close="closeDialog" />
  <Transition name="layer">
    <Layer
      v-if="dialog === 'account' && !state.catalog"
      key="account"
      :icon="User"
      :subtitle="accountHint"
      :title="t('settings.account.title')"
      :close-label="t('nav.close')"
      :locked="busy"
      @close="closeDialog"
    >
      <p v-if="view.error" class="alert" role="alert">{{ view.error }}</p>
      <dl class="facts">
        <div class="fact">
          <dt>{{ t('settings.account.primary') }}</dt>
          <dd class="account-text">
            {{ primaryText }}
            <small v-if="workspaceId(state.primary)">{{ t('identity.workspace') }} {{ workspaceId(state.primary) }}</small>
          </dd>
        </div>
        <div v-if="!sameAccount" class="fact">
          <dt>{{ t('settings.account.login') }}</dt>
          <dd class="account-text">
            {{ loginText }}
            <small v-if="workspaceId(state.login)">{{ t('identity.workspace') }} {{ workspaceId(state.login) }}</small>
          </dd>
        </div>
      </dl>
      <p class="sub">{{ t('settings.account.local') }}</p>
      <template v-if="canRebind || (working && differentLogin)" #footer>
        <button type="button" class="action" :disabled="busy" @click="closeDialog">{{ t('preview.cancel') }}</button>
        <button type="button" class="action primary" :disabled="busy || !canRebind" @click="bindPrimary">{{ t('settings.account.bind') }}</button>
      </template>
    </Layer>

    <Layer
      v-else-if="dialog === 'trusts'"
      ref="trustList"
      key="trusts"
      :icon="Shield"
      :subtitle="t(working ? 'settings.changesBlocked' : originalOrder ? 'sort.hint' : 'settings.trusts.desc')"
      :title="t('settings.trusts.title')"
      :close-label="t('nav.close')"
      :locked="busy"
      @close="originalOrder ? endOrder() : closeDialog()"
    >
      <template #tools>
        <template v-if="originalOrder">
          <button type="button" class="order-tool cancel" :disabled="busy" @click="endOrder">{{ t('preview.cancel') }}</button>
          <button type="button" class="action primary order-tool finish" :disabled="orderBlocked || !!staleOrder || !orderChanged" @click="applyOrder">{{ t('sort.finish') }}</button>
        </template>
        <template v-else>
          <button v-if="targets.length > 1" ref="orderStart" type="button" class="order-tool start" :disabled="orderBlocked" @click="startOrder">
            <ArrowUpDown class="ico sm" aria-hidden="true" />{{ t('sort.start') }}
          </button>
          <button class="icon" type="button" :aria-label="t('nav.close')" :disabled="busy" @click="closeDialog"><X class="ico" aria-hidden="true" /></button>
        </template>
      </template>
      <p v-if="view.error" class="alert" role="alert">{{ view.error }}</p>
      <template v-if="originalOrder">
        <p v-if="staleOrder" class="alert" role="alert">{{ t('sort.changed') }}</p>
        <TrustOrder v-model="draftOrder" :items="targets" :t="t" :disabled="orderBlocked || !!staleOrder" />
        <p class="sub">{{ t('sort.note') }}</p>
      </template>
      <div v-else-if="state.trusts.length" class="panel flat-list">
        <div
          v-for="item in targets"
          :key="item.id"
          class="row trust-row"
        >
          <span class="trust-icon">
            <ProviderIcon v-if="item.provider" :kind="item.provider" />
            <Shield v-else class="ico" aria-hidden="true" />
          </span>
          <span class="grow">
            <TrustedTarget :item="item" :t="t" />
          </span>
          <RowMenu
            :tooltip="t('settings.trusts.more')"
            :label="moreActionsLabel(item.heading, language, item.actionDetail)"
            :action-label="t('settings.trusts.revoke')"
            :disabled="changesBlocked"
            @select="askRevoke(item.id)"
          />
        </div>
      </div>
      <p v-else class="sub">{{ t('settings.trusts.empty') }}</p>
      <template v-if="!originalOrder">
        <p v-if="missingProfiles" class="sub">{{ t('identity.checkAccounts') }}</p>
        <p class="sub">{{ t('settings.trusts.scopeDetail') }}</p>
        <p v-if="targets.some(item => item.provider === 'custom')" class="sub">{{ t('preview.apiKeyNote') }}</p>
      </template>
    </Layer>

    <Layer
      v-else-if="dialog === 'revoke'"
      key="revoke"
      :icon="ShieldOff"
      :title="clearOnly ? t('transfer.clear') : revokeTitle"
      :close-label="t('nav.close')"
      :locked="busy"
      @close="cancelRevoke"
    >
      <p v-if="view.error" class="alert" role="alert">{{ view.error }}</p>
      <div v-if="revokeTarget" class="facts trust-revoke-target">
        <span class="trust-icon">
          <ProviderIcon v-if="revokeTarget.provider" :kind="revokeTarget.provider" />
          <Shield v-else class="ico" aria-hidden="true" />
        </span>
        <TrustedTarget :item="revokeTarget" :t="t" detailed />
      </div>
      <label v-if="directionCount" class="row">
        <span class="grow"><b>{{ t('transfer.clear') }}</b><small>{{ t('transfer.savedCount') }} {{ directionCount }}</small></span>
        <input type="checkbox" v-model="clearOnly" :disabled="changesBlocked" />
      </label>
      <p class="alert">{{ clearOnly ? t('transfer.clearNote') : revokeNote }}</p>
      <p v-if="!clearOnly && revokeTarget?.provider === 'custom' && view.state.providerTrusted !== undefined" class="sub">{{ t('api.revokeOwner') }}</p>
      <p v-if="working" class="sub" role="status">{{ t('settings.changesBlocked') }}</p>
      <template #footer>
        <button type="button" class="action" :disabled="busy" @click="cancelRevoke">{{ t('preview.cancel') }}</button>
        <button type="button" class="action primary destructive" :disabled="changesBlocked || !revokeTarget || (clearOnly && !directionCount)" @click="confirmRevoke">{{ t(clearOnly ? 'transfer.clear' : 'settings.trusts.confirming') }}</button>
      </template>
    </Layer>

    <Layer
      v-else-if="dialog === 'paths'"
      key="paths"
      :icon="FolderOpen"
      :title="t('settings.paths.title')"
      :close-label="t('nav.close')"
      :locked="busy"
      @close="closeDialog"
    >
      <p v-if="view.error" class="alert" role="alert">{{ view.error }}</p>
      <p class="sub" role="status">{{ t(working ? 'settings.changesBlocked' : 'settings.paths.desc') }}</p>
      <div class="panel">
        <button type="button" class="row" :disabled="changesBlocked" @click="pickPath('home')">
          <FolderOpen class="ico" aria-hidden="true" />
          <span class="grow"><b>{{ t('settings.paths.home') }}</b><small>{{ state.home || t('settings.paths.unknown') }}</small></span>
          <span class="right">{{ t('settings.paths.pick') }}</span>
          <ChevronRight class="ico sm chev" aria-hidden="true" />
        </button>
        <button type="button" class="row" :disabled="changesBlocked" @click="pickPath('cc')">
          <FolderOpen class="ico" aria-hidden="true" />
          <span class="grow"><b>{{ t('settings.paths.cc') }}</b><small>{{ state.cc || t('settings.paths.unknown') }}</small></span>
          <span class="right">{{ t('settings.paths.pick') }}</span>
          <ChevronRight class="ico sm chev" aria-hidden="true" />
        </button>
      </div>
      <button type="button" class="action" :disabled="changesBlocked" @click="resetPaths">
        <RotateCcw class="ico sm" aria-hidden="true" />{{ t('settings.paths.reset') }}
      </button>
    </Layer>
  </Transition>
</template>

<style scoped>
.order-tool {position:absolute;left:14px;top:13px;padding:5px 10px;min-height:32px;font-size:13px;font-weight:500;line-height:1.4;border-radius:9px;gap:6px}
.order-tool.start {color:var(--body);background:var(--shade)}
.order-tool.start:hover:not(:disabled) {background:var(--hover)}
.order-tool.finish {left:auto;right:14px}
@media(max-height:560px) {
  .order-tool {top:7px;left:9px}
  .order-tool.finish {left:auto;right:9px}
  :global(.dialog-head:has(.order-tool) h2) {padding-inline:48px}
}
@media(max-width:455px) and (max-height:560px) {
  :global(.dialog-head:has(.order-tool) h2) {padding-inline:0;margin-top:34px}
}
.trust-row { align-items: center; gap: 12px; }
.trust-icon { display: grid; place-items: center; width: 22px; height: 22px; flex: none; color: var(--body); }
.trust-revoke-target { display: flex; align-items: flex-start; gap: 12px; padding: 12px 14px; border-radius: 13px; background: var(--shade); }
</style>
