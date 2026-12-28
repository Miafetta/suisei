<script setup lang="ts">
import { computed } from 'vue'
import ProviderIcon from './ProviderIcon.vue'
import type { ResolvedLanguage, WireSnapshot } from '../contract'
import { accountText, destinations, numberText, syncTotalText, syncWaitingText, type Translate } from '../copy'

const props = defineProps<{
  snapshot: WireSnapshot
  t: Translate
  language: ResolvedLanguage
  waitingOnly: boolean
  showNoop: boolean
  ownershipOnly?: boolean
}>()

const routes = computed(() => destinations(props.snapshot, props.t))
const activeAccount = computed(() => accountText(props.snapshot, routes.value.active.id, props.t))
const archiveAccount = computed(() => accountText(props.snapshot, routes.value.archive.id, props.t))
const activeCount = computed(() => numberText(Math.max(0, props.snapshot.threads - props.snapshot.archives), props.language))
const archivedCount = computed(() => numberText(props.snapshot.archives, props.language))
const sourceNote = computed(() => {
  if (props.snapshot.login || !props.snapshot.primary) return ''
  if (props.snapshot.source === 'last') return props.t('identity.lastNote')
  if (props.snapshot.source === 'primary') return props.t('identity.primaryNote')
  return ''
})
const hasChanges = computed(() => Boolean(props.snapshot.threads || props.snapshot.files || props.snapshot.rows))
</script>

<template>
  <dl class="facts">
    <div class="fact">
      <dt>{{ t('preview.target') }}</dt>
      <dd>
        <span class="impact-provider">
          <ProviderIcon v-if="routes.active.provider" :kind="routes.active.provider" class="impact-provider-ico" />
          <span>{{ routes.active.route }}</span>
        </span>
        <small v-if="routes.active.endpoint" class="impact-url">{{ routes.active.endpoint }}</small>
        <small v-if="routes.active.endpoint && routes.active.endpoint.includes('•••')" class="impact-redacted">{{ t('routes.endpointRedacted') }}</small>
      </dd>
    </div>
    <div class="fact">
      <dt>{{ t('routes.active') }}</dt>
      <dd class="account-text">
        {{ activeAccount }}
        <small v-if="routes.active.workspace">{{ t('identity.workspace') }} {{ routes.active.workspace }}</small>
        <small v-if="sourceNote">{{ sourceNote }}</small>
      </dd>
    </div>
    <div class="fact">
      <dt>{{ t('routes.archive') }}</dt>
      <dd class="account-text">
        {{ archiveAccount }}
        <small v-if="routes.archive.workspace">{{ t('identity.workspace') }} {{ routes.archive.workspace }}</small>
        <small>{{ routes.archive.pinned ? `${t('settings.rule.fixedTitle')} · ${routes.archive.route}` : t('routes.follow') }}</small>
      </dd>
    </div>
  </dl>
  <div v-if="hasChanges || showNoop || waitingOnly" class="impact" aria-live="polite">
    <b v-if="waitingOnly">{{ t('preview.busyOnly') }}</b>
    <template v-else-if="hasChanges">
      <b>{{ syncTotalText(snapshot.threads, language) }}</b>
      <span class="detail">{{ t('stats.active') }} {{ activeCount }} · {{ t('stats.archived') }} {{ archivedCount }}</span>
      <small>
        <template v-if="snapshot.busy">{{ syncWaitingText(snapshot.threads, snapshot.busy, snapshot.busyTitles, language, 'preview') }}{{ language === 'en' ? ' ' : '' }}</template>
        <template v-if="!ownershipOnly && (snapshot.threads > snapshot.busy || snapshot.files || snapshot.rows)">{{ t('preview.safeNote') }}</template>
      </small>
    </template>
    <b v-else>{{ t('preview.noop') }}</b>
  </div>
</template>

<style scoped>
.impact-provider { display: inline-flex; align-items: center; justify-content: flex-end; gap: 6px; font-weight: 500; color: var(--ink); }
.impact-provider-ico { width: 15px; height: 15px; color: var(--body); }
.impact-url { color: var(--muted); font-size: 12px; overflow-wrap: anywhere; word-break: break-word; }
.impact-redacted { color: var(--warn); font-size: 11.5px; }
</style>
