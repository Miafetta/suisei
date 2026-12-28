<script setup lang="ts">
import { computed, nextTick, onBeforeUnmount, onMounted, reactive, ref, watch } from 'vue'
import { Activity, ChevronLeft, ChevronRight, Database, History, House, PanelLeft, Settings, X } from 'lucide-vue-next'
import WindowControls from './components/WindowControls.vue'
import BrandMark from './components/BrandMark.vue'
import ProviderIcon from './components/ProviderIcon.vue'
import StatusArt from './components/StatusArt.vue'
import Overview from './components/Overview.vue'
import SettingsPanel from './components/SettingsPanel.vue'
import DiagnosticsPanel from './components/DiagnosticsPanel.vue'
import Records from './components/Records.vue'
import PreviewSheet from './components/PreviewSheet.vue'
import { emptySnapshot } from './contract'
import { copy, failureMessage, formatNotice, languageOf, messageText, providerDisplayName, systemLanguage } from './copy'
import { createView, Session } from './session'
import { control, desktopAvailable, openDesktop } from './protocol'
import './theme'

const native = desktopAvailable()
const view = reactive(createView(emptySnapshot, native ? 'connecting' : 'offline'))
const session = new Session(view, { send: control })
const language = computed(() => languageOf(view.state, systemLanguage()))
const t = computed(() => copy(language.value))
const locked = computed(() => Boolean(view.busy || view.preview || view.cancelling || view.confirming || view.previewBusy))
const context = computed(() => ({ view, session, t: t.value, language: language.value }))
let stopListening: (() => void) | null = null
let unmounted = false

const tabs = [
  { id: 'home', key: 'nav.home', icon: House },
  { id: 'history', key: 'nav.history', icon: History },
  { id: 'backups', key: 'nav.backups', icon: Database },
  { id: 'diagnose', key: 'nav.diagnostics', icon: Activity },
  { id: 'settings', key: 'nav.settings', icon: Settings },
] as const
type Page = typeof tabs[number]['id']
const trail = ref<{ id: Page; scroll: number }[]>([{ id: 'home', scroll: 0 }])
const step = ref(0)
const page = computed(() => trail.value[step.value].id)
const active = computed(() => tabs.find(tab => tab.id === page.value)!)
const small = matchMedia('(max-width:660px)')
const medium = matchMedia('(max-width:920px)')
const narrow = ref(small.matches)
const compact = ref(medium.matches && !small.matches)
const drawer = ref(false)
const sidebar = ref<HTMLElement>()
const menu = ref<HTMLButtonElement>()
const content = ref<HTMLElement>()
const diagnostics = ref<InstanceType<typeof DiagnosticsPanel>>()
let opener: HTMLElement | null = null
const modalHandlesError = ref(false)
const state = computed(() => view.preview?.before ?? view.state)
const provider = computed(() => providerDisplayName(state.value, t.value))
const inlineError = computed(() => page.value === 'home' && state.value.status === 'error' &&
  view.error === messageText(state.value.message, t.value))
const mac = computed(() => view.mode === 'ready' ? state.value.mac : navigator.platform.startsWith('Mac'))
const expanded = computed(() => narrow.value ? drawer.value : !compact.value)
const iconOnly = computed(() => compact.value && !narrow.value)
const menuLabel = computed(() => narrow.value
  ? t.value(drawer.value ? 'nav.drawerClose' : 'nav.drawerOpen')
  : t.value(expanded.value ? 'nav.collapse' : 'nav.expand'))
const toastText = computed(() => view.notice ? formatNotice(view.notice, language.value) : '')

function resize() {
  narrow.value = small.matches
  compact.value = medium.matches && !small.matches
  drawer.value = false
}
function toggleNav() {
  if (!narrow.value) { compact.value = !compact.value; return }
  drawer.value = !drawer.value
  nextTick(() => {
    if (drawer.value) sidebar.value?.querySelector<HTMLButtonElement>('[aria-current=page]')?.focus()
    else menu.value?.focus()
  })
}
function onSidebarKey(event: KeyboardEvent) {
  if (!drawer.value) return
  if (event.key === 'Escape') toggleNav()
  if (event.key !== 'Tab') return
  const buttons = sidebar.value?.querySelectorAll<HTMLButtonElement>('button:not(:disabled)')
  if (!buttons?.length) return
  const first = buttons[0], last = buttons[buttons.length - 1]
  if (event.shiftKey && document.activeElement === first) { event.preventDefault(); last.focus() }
  if (!event.shiftKey && document.activeElement === last) { event.preventDefault(); first.focus() }
}
function navigate(id: Page) {
  if (id !== page.value) {
    trail.value[step.value].scroll = content.value?.scrollTop ?? 0
    trail.value.splice(step.value + 1, trail.value.length, { id, scroll: 0 })
    step.value++
  }
  focusContent()
}
function travel(delta: -1 | 1) {
  trail.value[step.value].scroll = content.value?.scrollTop ?? 0
  step.value += delta
  focusContent(trail.value[step.value].scroll)
}
function focusContent(scroll = 0) {
  drawer.value = false
  nextTick(() => {
    if (content.value) { content.value.scrollTop = scroll; content.value.focus({preventScroll:true}) }
  })
}

async function cancelPreview() {
  const preview = view.preview
  if (await session.cancel() && preview?.kind === 'repair' && preview.verified.repairs) {
    await diagnostics.value?.returnToRepair(preview.before)
  }
}

// A disabled trigger loses focus before the native dialog can remember it.
watch(locked, async pending => {
  if (pending) {
    opener = document.activeElement instanceof HTMLElement ? document.activeElement : null
    return
  }
  const trigger = opener
  opener = null
  await nextTick()
  if (locked.value || !trigger || trigger === document.body) return
  const active = document.activeElement
  if (active && active !== document.body && !active.closest('dialog:not([open])')) return
  const target = trigger.isConnected && !trigger.matches(':disabled') ? trigger : content.value
  target?.focus({ preventScroll: true })
})
watch(page, current => { if (current !== 'diagnose') modalHandlesError.value = false })
watch(language, lang => { document.documentElement.lang = lang === 'zh' ? 'zh-CN' : 'en' }, { immediate: true })
watch(() => view.notice, (notice, _, cleanup) => {
  if (!notice) return
  if (notice.kind === 'primary' || notice.kind === 'bind' || (notice.kind === 'paths' && notice.reset) || (notice.kind === 'revoked' && notice.current)) {
    navigate('home')
  }
  const timer = window.setTimeout(() => session.dismissNotice(), 3600)
  cleanup(() => window.clearTimeout(timer))
})
small.addEventListener('change', resize)
medium.addEventListener('change', resize)
onBeforeUnmount(() => {
  small.removeEventListener('change', resize)
  medium.removeEventListener('change', resize)
})

async function connect() {
  if (!native) return
  stopListening?.()
  stopListening = null
  view.mode = 'connecting'
  view.connectionError = ''
  try {
    const stop = await openDesktop(snapshot => session.accept(snapshot), counts => session.acceptSyncProgress(counts))
    if (unmounted) { stop(); return }
    stopListening = stop
    view.mode = 'ready'
  } catch (cause) {
    if (unmounted) return
    view.mode = 'failed'
    const reason = failureMessage(cause, language.value, 'connect')
    view.connectionError = [t.value('error.unknown'), t.value('connect.failedBody')].includes(reason) ? '' : reason
  }
}

onMounted(() => { if (native) void connect() })
onBeforeUnmount(() => { unmounted = true; stopListening?.(); stopListening = null })
</script>

<template>
  <a v-if="view.mode === 'ready'" class="skip" href="#content">{{ t('nav.skip') }}</a>
  <header v-if="native" class="titlebar" :class="{mac}" data-tauri-drag-region="deep">
    <template v-if="view.mode === 'ready'">
      <button id="menuToggle" ref="menu" class="icon" :title="menuLabel" :aria-label="menuLabel"
        aria-controls="sidebar" :aria-expanded="expanded" @click="toggleNav" @keydown.esc="drawer && toggleNav()">
        <X v-if="drawer" class="ico" aria-hidden="true"/>
        <PanelLeft v-else class="ico" aria-hidden="true"/>
      </button>
      <button class="icon" :title="t('nav.back')" :aria-label="t('nav.back')"
        :disabled="locked || !step" @click="travel(-1)"><ChevronLeft class="ico" aria-hidden="true"/></button>
      <button class="icon" :title="t('nav.forward')" :aria-label="t('nav.forward')"
        :disabled="locked || step === trail.length - 1" @click="travel(1)"><ChevronRight class="ico" aria-hidden="true"/></button>
      <span class="provider" :class="{warning:state.status==='error'||state.status==='recovery'}">
        <span v-if="!state.provider || state.status === 'error' || state.status === 'recovery'" class="led" aria-hidden="true"></span>
        <ProviderIcon v-if="state.provider" :kind="state.provider" class="provider-ico"/>
        <span class="provider-name">{{ provider }}</span>
      </span>
    </template>
    <span class="grow"></span>
    <WindowControls v-if="!mac" :t="t" @error="view.error = $event"/>
  </header>

  <div v-if="view.mode === 'ready'" class="workspace" :class="{compact, drawer}">
    <div id="scrim" aria-hidden="true" @click="drawer && toggleNav()"></div>
    <aside id="sidebar" :key="narrow ? 'drawer' : 'panel'" ref="sidebar"
      :inert="narrow && !drawer" :aria-hidden="narrow && !drawer" @keydown="onSidebarKey">
      <div class="brand" data-tauri-drag-region="deep">
        <BrandMark/><span>Suisei</span>
      </div>
      <nav :aria-label="t('nav.primary')">
        <button v-for="tab in tabs" :key="tab.id" class="nav"
          :title="iconOnly ? t(tab.key) : undefined"
          :aria-label="iconOnly ? t(tab.key) : undefined"
          :aria-current="page === tab.id ? 'page' : undefined" :disabled="locked" @click="navigate(tab.id)">
          <component :is="tab.icon" class="ico" aria-hidden="true"/><span class="label">{{ t(tab.key) }}</span>
        </button>
      </nav>
    </aside>
    <main :inert="drawer || undefined">
      <div v-if="view.error && !view.preview && !inlineError && !modalHandlesError" role="alert" class="problem">
        <span>{{ view.error }}</span>
        <button class="icon" :aria-label="t('nav.close')" @click="session.dismissError()"><X class="ico sm"/></button>
      </div>
      <p v-else-if="!state.backup.error && state.backup.free > 0 && state.backup.free < 1024 ** 3" class="problem" role="status">{{ t('disk.warning') }}</p>
      <div ref="content" id="content" tabindex="-1">
        <Overview v-if="page==='home'" v-bind="context"/>
        <section v-else class="page" :class="page" :key="page">
          <h1>{{ t(active.key) }}</h1>
          <Records v-if="page==='history'||page==='backups'" :page="page" v-bind="context"/>
          <SettingsPanel v-else-if="page==='settings'" v-bind="context"/>
          <DiagnosticsPanel v-else ref="diagnostics" v-bind="context" @suppress-global-error="modalHandlesError = $event"/>
        </section>
      </div>
      <Transition name="toast">
        <div v-if="view.notice && !view.preview && toastText" id="toast" role="status">{{ toastText }}</div>
      </Transition>
    </main>
    <Transition name="layer">
      <PreviewSheet v-if="view.preview" v-bind="context" :preview="view.preview" @cancel="cancelPreview"/>
    </Transition>
  </div>
  <main v-else class="connection" role="status">
    <section>
      <StatusArt :mode="view.mode === 'connecting' ? 'working' : 'conflict'"/>
      <template v-if="view.mode==='offline'">
        <h1>{{ t('browser.offlineTitle') }}</h1><p>{{ t('browser.offlineBody') }}</p>
      </template>
      <template v-else-if="view.mode==='connecting'">
        <h1>{{ t('connect.loadingTitle') }}</h1>
      </template>
      <template v-else>
        <h1>{{ t('connect.failedTitle') }}</h1><p>{{ view.connectionError || t(mac ? 'connect.failedMac' : 'connect.failedBody') }}</p>
        <button class="action primary" @click="connect">{{ t('connect.retry') }}</button>
      </template>
    </section>
  </main>
</template>
