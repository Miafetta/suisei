<script setup lang="ts">
import { computed } from 'vue'
import { ShieldCheck, ShieldOff } from 'lucide-vue-next'
import type { ApiChoice, View } from '../contract'
import type { Session } from '../session'
import type { Translate } from '../copy'
import Layer from './Layer.vue'
import ProviderIcon from './ProviderIcon.vue'

const props = defineProps<{ view: View; session: Session; t: Translate; api: ApiChoice }>()
const emit = defineEmits<{ close: [] }>()
const busy = computed(() => !props.session.idle(true))
const valid = computed(() => {
  const s = props.view.state
  return s.writable && s.status !== 'recovery' && s.backup.recovery === 'none' &&
    s.catalog?.providers.some(p => p.key === props.api.key && p.trusted === props.api.trusted &&
      p.endpoint === props.api.endpoint && (p.trusted || (p.current && p.available)))
})
async function decide() {
  if (!busy.value && valid.value && await props.session.providerDecision(props.api.key, !props.api.trusted)) emit('close')
}
</script>

<template>
  <Layer :icon="api.trusted ? ShieldOff : ShieldCheck" :title="t(api.trusted ? 'api.revoke' : 'api.review')"
    :close-label="t('nav.close')" :locked="busy" @close="emit('close')">
    <p v-if="view.error || !valid" class="alert" role="alert">{{ view.error || t('api.stale') }}</p>
    <div class="facts row">
      <ProviderIcon kind="custom" />
      <span class="grow"><b>{{ api.name || t('routes.routeCustom') }}</b><small>{{ api.endpoint }}</small></span>
    </div>
    <p>{{ t(api.trusted ? 'api.revokeNote' : 'api.grantNote') }}</p>
    <p v-if="!api.trusted" class="sub">{{ t('preview.apiKeyNote') }}</p>
    <template #footer>
      <p v-if="!api.trusted" class="sub note">{{ t('api.noSync') }}</p>
      <button type="button" class="action" :disabled="busy" @click="emit('close')">{{ t('preview.cancel') }}</button>
      <button type="button" class="action primary" :class="{ destructive: api.trusted }" :disabled="busy || !valid" @click="decide">
        {{ t(api.trusted ? 'api.revoke' : 'api.grant') }}
      </button>
    </template>
  </Layer>
</template>

<style scoped>
.note { flex: 0 0 100%; }
.grow { overflow-wrap: anywhere; }
</style>
