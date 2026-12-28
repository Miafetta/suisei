<script setup lang="ts">
import { computed, nextTick, onBeforeUnmount, onMounted, ref, watch } from 'vue'
import { GripVertical, Shield } from 'lucide-vue-next'
import type { TrustedTargetView } from './TrustedTarget.vue'
import TrustedTarget from './TrustedTarget.vue'
import ProviderIcon from './ProviderIcon.vue'
import type { Translate } from '../copy'

const props = defineProps<{ items: TrustedTargetView[]; disabled: boolean; t: Translate }>()
const order = defineModel<string[]>({ required: true })
const panel = ref<HTMLElement>()
const rows = computed(() => {
  const byId = new Map(props.items.map(item => [item.id, item]))
  return order.value.map(id => byId.get(id)).filter((item): item is TrustedTargetView => !!item)
})
const announce = ref('')
const drag = ref<{ id: string; pointer: number; offset: number; y: number; initial: string[] }>()
const disabled = computed(() => props.disabled || rows.value.length !== order.value.length)
let frame = 0
const handles = () => panel.value?.querySelectorAll<HTMLButtonElement>('.grip')
function focus(index: number) {
  nextTick(() => {
    const handle = handles()?.[index]
    handle?.focus({ preventScroll: true })
    handle?.closest('.trust-row')?.scrollIntoView({ block: 'nearest' })
  })
}
function label(item: TrustedTargetView) {
  return [props.t('sort.move'), item.heading, item.actionDetail].filter(Boolean).join(' ')
}
function move(from: number, to: number) {
  if (disabled.value || from === to || from < 0 || to < 0 || to >= order.value.length) return
  const next = order.value.slice()
  next.splice(to, 0, ...next.splice(from, 1))
  order.value = next
}
function keyMove(event: KeyboardEvent, index: number) {
  if (disabled.value || drag.value) return
  const positions: Record<string, number> = { ArrowUp: index - 1, ArrowDown: index + 1, Home: 0, End: order.value.length - 1 }
  const to = positions[event.key]
  if (to === undefined) return
  event.preventDefault()
  if (to < 0 || to >= rows.value.length) return
  announce.value = label(rows.value[index]) + ' ' + (to + 1) + ' / ' + rows.value.length
  move(index, to)
  focus(to)
}

// Capture on the stable list. Vue can move individual rows without losing the pointer.
function start(event: PointerEvent, id: string) {
  if (drag.value || disabled.value || !event.isPrimary || event.button !== 0 || !panel.value) return
  const row = (event.currentTarget as HTMLElement).closest<HTMLElement>('.trust-row')!
  event.preventDefault()
  panel.value.setPointerCapture(event.pointerId)
  drag.value = { id, pointer: event.pointerId, offset: event.clientY - row.getBoundingClientRect().top,
    y: event.clientY, initial: order.value.slice() }
  frame = requestAnimationFrame(position)
}

function position() {
  const d = drag.value
  const list = panel.value
  if (!d || !list) return
  const scroll = list.closest<HTMLElement>('.dialog-scroll')!
  const bounds = scroll.getBoundingClientRect()
  const change = Math.max(0, d.y - bounds.bottom + 28) - Math.max(0, bounds.top + 28 - d.y)
  if (change) scroll.scrollTop += Math.max(-14, Math.min(14, change / 3))
  const from = order.value.indexOf(d.id)
  const row = list.children[from] as HTMLElement
  if (!row) return stop(false)
  // Offset positions are independent of the floating row's transform. Account for wrapped rows.
  const y = d.y - list.getBoundingClientRect().top - d.offset
  let to = from
  for (const [i, node] of Array.from(list.children).entries()) {
    const item = node as HTMLElement
    const mid = item.offsetTop + item.offsetHeight / 2
    if (i < from && y < mid) to = Math.min(to, i)
    if (i > from && y + row.offsetHeight > mid) to = Math.max(to, i)
  }
  if (from !== to) move(from, to)
  nextTick(() => {
    if (!drag.value || !panel.value) return
    const top = Math.max(3, Math.min(y, list.clientHeight - row.offsetHeight))
    row.style.setProperty('--shift', (top - row.offsetTop) + 'px')
    list.style.setProperty('--insert', row.offsetTop + 'px')
  })
  frame = requestAnimationFrame(position)
}
function stop(commit: boolean, event?: PointerEvent) {
  const d = drag.value
  if (!d || (event && event.pointerId !== d.pointer)) return
  if (event && commit) {
    d.y = event.clientY
    cancelAnimationFrame(frame)
    position()
  }
  cancelAnimationFrame(frame)
  drag.value = undefined
  panel.value?.querySelector<HTMLElement>('.moving')?.style.removeProperty('--shift')
  if (panel.value?.hasPointerCapture(d.pointer)) panel.value.releasePointerCapture(d.pointer)
  if (!commit) order.value = d.initial
  focus(order.value.indexOf(d.id))
}
function cancelDrag() { stop(false) }
watch(disabled, value => { if (value) cancelDrag() })
onMounted(() => {
  handles()?.[0]?.focus({preventScroll: true})
  window.addEventListener('blur', cancelDrag)
})
onBeforeUnmount(() => {
  cancelAnimationFrame(frame)
  window.removeEventListener('blur', cancelDrag)
})
</script>

<template>
  <div ref="panel" class="panel flat-list ordering" :class="{ dragging: drag }"
    @pointermove="e => { if (drag && e.pointerId === drag.pointer) drag.y = e.clientY }"
    @pointerup="stop(true, $event)" @pointercancel="stop(false, $event)" @lostpointercapture="stop(false, $event)">
    <div v-for="(item, i) in rows" :key="item.id" class="row trust-row" :class="{ moving: drag?.id === item.id }">
      <span class="trust-icon">
        <ProviderIcon v-if="item.provider" :kind="item.provider" />
        <Shield v-else class="ico" aria-hidden="true" />
      </span>
      <span class="grow"><TrustedTarget :item="item" :t="t" /></span>
      <button class="icon grip" type="button" :disabled="disabled"
        :aria-label="label(item) + ' ' + (i + 1) + ' / ' + rows.length" :title="t('sort.hint')"
        aria-keyshortcuts="ArrowUp ArrowDown Home End" @pointerdown="start($event, item.id)" @keydown="keyMove($event, i)">
        <GripVertical class="ico" aria-hidden="true" />
      </button>
    </div>
  </div>
  <span class="announce" role="status">{{ announce }}</span>
</template>

<style scoped>
.ordering {position:relative;overflow:visible;overflow-anchor:none;user-select:none}
.trust-icon {display:grid;place-items:center;width:22px;height:22px;flex:none;color:var(--body)}
.grip {width:32px;height:32px;border-radius:9px;color:var(--muted);cursor:grab;touch-action:none}
.grip:focus-visible {outline-color:var(--green)}
.dragging,.moving .grip {cursor:grabbing}
.moving .grip {color:var(--ink);background:var(--hover)}
.moving {transform:translateY(var(--shift,0));z-index:1;background:var(--surface);border-radius:12px;box-shadow:0 7px 20px #0002,0 1px 4px #0001}
.ordering .moving:before {display:none}
.dragging:after {content:"";position:absolute;top:var(--insert);left:0;right:0;height:3px;border-radius:4px;background:var(--green)}
.announce {position:absolute;clip-path:inset(100%);width:1px;height:1px;overflow:hidden}
</style>
