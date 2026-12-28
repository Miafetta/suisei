<script lang="ts">
import type { TrustEntry, WireSnapshot } from '../contract'
import { endpointLabel, profileDisplay, workspaceId, type Translate } from '../copy'

// Legacy on-disk title pattern used only as a fallback when no exact provider record matches.
const stored = /^(openai|custom) · #[\w-]{8} · ((?:[\w.-]+|\[[a-f\d:.]+\])(?::\d{1,5})?) · (user-[\w-]{6} · ws-[\w-]{6}) → (user-[\w-]{6} · ws-[\w-]{6}) · (fixed|follow)$/

function cleanLabel(raw: string): string {
  const label = raw.trim()
  const length = Array.from(label).length
  if (!label || length > 48 || /\p{Cc}/u.test(raw)) return ''
  if (length > 24 && !/[\s\u3400-\u9fff]/.test(label)) return ''
  if (label.includes('/') || label.includes('\\') || /[?#→]|(?:user|ws)-[A-Za-z0-9_-]{4,}/.test(label)) return ''
  if (/^(?:openai|custom) · /.test(label)) return ''
  return label
}

export interface TrustedTargetView {
  id: string
  provider: '' | 'openai' | 'custom'
  heading: string
  endpoint: string
  host: string
  endpointNote: string
  account: string
  workspace: string
  archive: string
  current: boolean
  primary: boolean
  needsOwner: boolean
  needsWorkspace: boolean
  needsRule: boolean
  missingProfile: boolean
  hasKnownName: boolean
  actionDetail: string
  ordinal?: string
}

function parseEntry(entry: TrustEntry, state: WireSnapshot, t: Translate): TrustedTargetView {
  let provider: '' | 'openai' | 'custom' = entry.provider || ''
  let providerName = (entry.providerName || '').trim()
  let endpoint = endpointLabel((entry.endpoint || '').trim(), t)
  let host = (entry.host || '').trim()
  let primary = (entry.primary || '').trim()
  let active = (entry.active || '').trim()
  let rule: '' | 'fixed' | 'follow' = entry.rule || ''

  const match = stored.exec(entry.title)
  if (match) {
    if (!provider) provider = match[1] as 'openai' | 'custom'
    if (!host && !endpoint) host = match[2].replace(/:(443|80)$/, '')
    if (!primary) primary = match[3]
    if (!active) active = match[4]
    if (!rule) rule = match[5] as 'fixed' | 'follow'
  }

  let heading = ''
  let endpointNote = ''
  let hasKnownName = false
  if (provider === 'openai') {
    heading = t('routes.routeOpenai')
    endpoint = ''
    hasKnownName = true
  } else if (provider === 'custom') {
    heading = providerName || t('routes.routeCustom')
    hasKnownName = Boolean(providerName)
    if (!endpoint) {
      endpointNote = host ? `${host} · ${t('settings.trusts.missingUrl')}` : t('settings.trusts.missingUrl')
    }
  } else {
    const cleaned = cleanLabel(entry.title)
    heading = cleaned || t('settings.trusts.saved')
    hasKnownName = Boolean(cleaned)
  }

  const profile = profileDisplay(state, active)
  const account = profile?.text || t('identity.missing')
  let archive = ''
  if (rule) {
    archive = t(rule === 'follow' ? 'settings.trusts.follow' : 'settings.trusts.fixed')
    const pinnedProfile = rule === 'fixed' && primary && primary !== active ? profileDisplay(state, primary) : null
    if (pinnedProfile) archive += ' · ' + pinnedProfile.name
  }

  const current = Boolean(entry.current || (state.currentTrust && entry.id === state.currentTrust))
  return {
    id: entry.id,
    provider,
    heading,
    endpoint,
    host,
    endpointNote,
    account: active || provider === 'openai' ? account : '',
    primary: provider === 'openai' && Boolean(active && active === state.primary),
    needsOwner: provider === 'custom' && state.providerTrusted !== undefined,
    needsWorkspace: false,
    needsRule: false,
    workspace: workspaceId(active),
    archive,
    current,
    missingProfile: !profile,
    hasKnownName,
    actionDetail: '',
  }
}

export function trustedTargets(state: WireSnapshot, t: Translate): TrustedTargetView[] {
  const resolved = state.trusts.map(entry => parseEntry(entry, state, t))
  // List rows and their screen-reader actions use the same distinguishing details.
  const byHeading = new Map<string, number[]>()
  resolved.forEach((item, idx) => {
    const list = byHeading.get(item.heading)
    if (list) list.push(idx)
    else byHeading.set(item.heading, [idx])
  })
  const isZh = t('settings.trusts.current') === '当前'
  for (const indices of byHeading.values()) {
    if (indices.length < 2) continue
    const parts = new Map<number, string[]>()
    for (const idx of indices) parts.set(idx, [])
    const addLayer = (valueOf: (item: TrustedTargetView) => string, show?: (item: TrustedTargetView) => void) => {
      const grouped = new Map<string, number[]>()
      for (const idx of indices) {
        const current = parts.get(idx)!.join(' · ')
        const list = grouped.get(current)
        if (list) list.push(idx)
        else grouped.set(current, [idx])
      }
      for (const dupes of grouped.values()) {
        if (dupes.length < 2) continue
        const values = dupes.map(idx => valueOf(resolved[idx]))
        if (new Set(values).size <= 1) continue
        dupes.forEach((idx, pos) => {
          show?.(resolved[idx])
          if (values[pos]) parts.get(idx)!.push(values[pos])
        })
      }
    }
    addLayer(item => item.endpoint || item.host)
    addLayer(item => item.account, item => { item.needsOwner = true })
    addLayer(item => item.workspace ? `${t('identity.workspace')} ${item.workspace}` : '', item => {
      item.needsOwner = true
      item.needsWorkspace = true
    })
    addLayer(item => item.archive, item => { item.needsRule = true })
    addLayer(item => item.primary ? t('settings.account.primary') : '')
    addLayer(item => item.current ? t('settings.trusts.current') : '')

    // Final readable ordinal fallback if two legacy entries still collide identically.
    const seen = new Map<string, number[]>()
    for (const idx of indices) {
      const text = parts.get(idx)!.join(' · ')
      const list = seen.get(text)
      if (list) list.push(idx)
      else seen.set(text, [idx])
    }
    for (const dupes of seen.values()) {
      if (dupes.length < 2) continue
      dupes.forEach((idx, pos) => {
        const ordinal = isZh ? `第 ${pos + 1} 项` : `Item ${pos + 1}`
        resolved[idx].ordinal = ordinal
        parts.get(idx)!.push(ordinal)
      })
    }
    for (const idx of indices) {
      resolved[idx].actionDetail = parts.get(idx)!.join(' · ')
    }
  }
  return resolved
}
</script>

<script setup lang="ts">
import { computed } from 'vue'
import type { Translate as CopyTranslate } from '../copy'

const props = defineProps<{
  item: TrustedTargetView
  t: CopyTranslate
  detailed?: boolean
}>()
const currentLabel = computed(() => props.t('settings.trusts.current'))
const showWorkspace = computed(() => (props.detailed || props.item.needsWorkspace) && props.item.workspace)
</script>

<template>
  <span class="trusted-target">
    <span class="trusted-head">
      <b>{{ item.heading }}</b>
      <span v-if="item.ordinal" class="primary-tag">{{ item.ordinal }}</span>
      <span v-if="item.primary" class="primary-tag">{{ t('settings.account.primary') }}</span>
      <span v-if="item.current" class="trust-badge">{{ currentLabel }}</span>
    </span>
    <small v-if="item.endpoint" class="trust-url">{{ item.endpoint }}</small>
    <small v-if="item.endpoint && item.endpoint.includes('•••')" class="trust-url trust-redacted">{{ t('routes.endpointRedacted') }}</small>
    <small v-else-if="!item.endpoint && item.endpointNote" class="trust-url trust-note">{{ item.endpointNote }}</small>
    <small v-if="item.account && (item.provider !== 'custom' || item.needsOwner || detailed)" class="trust-account">
      <template v-if="item.provider === 'custom'">{{ t('settings.trusts.owner') }} · </template>{{ item.account }}<template v-if="showWorkspace"> · {{ t('identity.workspace') }} <span class="account-workspace">{{ item.workspace }}</span></template>
    </small>
    <small v-if="(item.needsRule || detailed) && item.archive" class="trust-archive">{{ item.archive }}</small>
  </span>
</template>

<style scoped>
.trusted-target { display: block; min-width: 0; overflow-wrap: anywhere; }
.trusted-head { display: inline-flex; flex-wrap: wrap; align-items: center; gap: 7px; min-width: 0; max-width: 100%; }
.trusted-head b { font-size: 14px; font-weight: 550; color: var(--ink); overflow-wrap: anywhere; }
.primary-tag { font-size: 12px; color: var(--muted); }
.trust-badge {
  display: inline-flex; align-items: center; padding: 1px 8px; border-radius: 999px;
  font-size: 11.5px; font-weight: 500; line-height: 1.5;
  color: var(--green); background: color-mix(in srgb, var(--green) 12%, transparent);
}
:root[data-theme=light] .trust-badge { color: color-mix(in srgb, var(--green) 84%, var(--ink)); }
.trust-url { color: var(--muted); font-size: 13px; overflow-wrap: anywhere; word-break: break-word; }
.trust-note { font-style: normal; }
.trust-redacted { color: var(--warn); font-size: 11.5px; }
.trust-account { color: var(--muted); font-size: 13px; overflow-wrap: anywhere; }
.trust-archive { color: var(--muted); font-size: 12px; }
</style>
