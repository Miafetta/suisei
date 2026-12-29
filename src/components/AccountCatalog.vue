<script setup lang="ts">
import { computed, ref } from 'vue'
import { Check, ShieldCheck, UserRound } from 'lucide-vue-next'
import type { AccountChoice, ApiChoice, View } from '../contract'
import { workspaceId, type Translate } from '../copy'
import type { Session } from '../session'
import ApiConsent from './ApiConsent.vue'
import Layer from './Layer.vue'
import ProviderIcon from './ProviderIcon.vue'

const props = defineProps<{ view: View; session: Session; t: Translate }>()
const emit = defineEmits<{ close: [] }>()
const state = computed(() => props.view.state)
const catalog = computed(() => state.value.catalog)
const selected = ref('')
const pendingApi = ref<ApiChoice>()
const choice = computed(() => catalog.value?.accounts.find(a => a.key === selected.value && a.selectable && !a.primary))
const busy = computed(() => !props.session.idle(true))
const blocked = computed(() => {
  const s = state.value
  if (s.backup.recovery !== 'none' || s.status === 'recovery') return props.t('diagnostics.repair.blockedRecovery')
  if (s.status === 'working') return props.t('settings.account.wait')
  if (!s.writable) return props.t('hint.readonly')
  if (!s.catalog?.accounts.some(a => a.selectable) && !s.provider) return props.t('catalog.direct')
  return ''
})
const hint = computed(() => {
  if (blocked.value) return blocked.value
  if (selected.value && !choice.value) return props.t('catalog.changed')
  if (state.value.provider === 'custom') return props.t('catalog.relay')
  return props.t(state.value.primary && choice.value ? 'catalog.change' : 'catalog.hint')
})
function name(a: AccountChoice, index: number) {
  if (a.name || a.email) return a.name || a.email
  const user = /^user-([\w-]{6}) /.exec(a.label)?.[1]
  return user ? props.t('routes.routeOpenai') + ' ' + user : props.t('catalog.unknown') + ' ' + (index + 1)
}
async function save() {
  if (!choice.value || blocked.value || busy.value) return
  if (await props.session.selectPrimary(choice.value.key)) emit('close')
}
</script>

<template>
  <ApiConsent v-if="pendingApi" :api="pendingApi" :view="view" :session="session" :t="t" @close="pendingApi = undefined" />
  <Layer v-else :icon="UserRound" :title="t('catalog.title')" :subtitle="t('catalog.subtitle')"
    :close-label="t('nav.close')" :locked="busy" @close="emit('close')">
    <p v-if="view.error" class="alert" role="alert">{{ view.error }}</p>
    <p v-if="catalog?.migrationFailed" class="alert" role="alert">{{ t('api.importFailed') }} {{ t('api.importRetry') }}</p>
    <p v-if="catalog?.incomplete" class="alert" role="status">{{ t('catalog.partial') }}</p>
    <h3>{{ t('catalog.accounts') }}</h3>
    <div v-if="catalog?.accounts.length" class="panel flat-list account-list">
      <button v-for="(account, index) in catalog.accounts" :key="account.key" type="button" class="row account-row"
        :aria-pressed="choice?.key === account.key" :disabled="busy || !!blocked || !account.selectable || account.primary"
        @click="selected = account.key">
        <ProviderIcon kind="openai" />
        <span class="grow">
          <span class="identity-line">
            <b>{{ name(account, index) }}</b>
            <span v-if="account.primary" class="primary-label">{{ t('settings.account.primary') }}</span>
            <span v-if="account.current" class="current">{{ t('settings.trusts.current') }}</span>
          </span>
          <small v-if="account.label">
            <template v-if="account.email && account.name && account.name !== account.email">{{ account.email }} · </template>
            {{ t('identity.workspace') }} <span class="account-workspace">{{ workspaceId(account.label) }}</span>
          </small>
          <small v-else>{{ t('catalog.recheck') }}</small>
          <small v-if="account.primary && !account.selectable">{{ t('catalog.retained') }}</small>
        </span>
        <span v-if="account.label" class="trust-state">
          <ShieldCheck v-if="account.trusted" class="ico sm" aria-hidden="true" />{{ t(account.trusted ? 'catalog.verified' : 'catalog.untrusted') }}
        </span>
        <span class="choice" aria-hidden="true"><Check v-if="choice?.key === account.key" class="ico sm" /></span>
      </button>
    </div>
    <p v-else class="sub">{{ t('catalog.empty') }}</p>
    <h3>{{ t('catalog.providers') }}</h3>
    <div v-if="catalog?.providers.length" class="panel flat-list">
      <div v-for="api in catalog.providers" :key="api.key" class="row api-row">
        <ProviderIcon kind="custom" />
        <span class="grow">
          <span class="identity-line"><b>{{ api.name || t('routes.routeCustom') }}</b>
            <span v-if="api.current" class="current">{{ t('settings.trusts.current') }}</span>
          </span>
          <small>{{ api.endpoint || t('catalog.unsupported') }}</small>
          <small v-if="api.trusted && api.authorized !== undefined">{{ t(api.authorized ? 'api.syncGranted' : 'api.syncPending') }}</small>
        </span>
        <span v-if="api.available" class="trust-state">
          <ShieldCheck v-if="api.trusted" class="ico sm" aria-hidden="true" />{{ t(api.trusted ? 'catalog.verified' : 'catalog.untrusted') }}
        </span>
        <button v-if="api.authorized !== undefined && (api.trusted || api.current)" type="button" class="action"
          :disabled="busy || !!blocked || (!api.trusted && catalog.migrationFailed)" @click="pendingApi = api">{{ t(api.trusted ? 'api.manage' : 'api.review') }}</button>
      </div>
    </div>
    <p v-else class="sub">{{ t('catalog.noApi') }}</p>
    <p class="sub">{{ t('catalog.info') }}</p>
    <template #footer>
      <p class="selection-note sub" role="status">{{ hint }}</p>
      <button type="button" class="action" :disabled="busy" @click="emit('close')">{{ t('preview.cancel') }}</button>
      <button type="button" class="action primary" :disabled="busy || !!blocked || !choice" @click="save">{{ t('catalog.save') }}</button>
    </template>
  </Layer>
</template>

<style scoped>
.identity-line,.trust-state,.current {display:flex;align-items:center;gap:7px}
.identity-line {flex-wrap:wrap;line-height:1.45;row-gap:3px}
.grow {overflow-wrap:anywhere}
.primary-label,.trust-state {font-size:12px;color:var(--muted)}
.current {background:color-mix(in srgb,var(--green) 12%,transparent);color:color-mix(in srgb,var(--green) 84%,var(--ink));padding:1px 8px;border-radius:99px;font-size:11.5px;font-weight:500}
.trust-state {gap:4px;max-width:27%;text-align:right}
.account-list .account-row:disabled {opacity:1}
.account-row[aria-pressed=true] {background:color-mix(in srgb,var(--green) 8%,var(--surface));border-radius:10px}
.choice {width:17px;height:17px;border-radius:50%;display:grid;place-items:center;flex:none}
.account-row:enabled .choice {border:1.5px solid var(--edge)}
.account-row[aria-pressed=true] .choice {background:var(--green);border-color:var(--green);color:var(--bg)}
.choice .ico {width:12px;height:12px;stroke-width:2.6}
.selection-note {flex:1 0 100%;line-height:1.55;text-align:left}
@media(max-height:560px){.selection-note{font-size:12px}}
</style>
