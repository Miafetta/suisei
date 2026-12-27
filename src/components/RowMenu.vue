<script setup lang="ts">
import { nextTick, ref, useId, watch, type CSSProperties } from 'vue'
import { MoreHorizontal } from 'lucide-vue-next'

const props = defineProps<{
  label: string
  tooltip: string
  actionLabel: string
  disabled?: boolean
}>()
const emit = defineEmits<{ select: [] }>()

const menuId = useId()
const triggerEl = ref<HTMLButtonElement>()
const menuEl = ref<HTMLElement>()
const itemEl = ref<HTMLButtonElement>()
const teleportTarget = ref<string | HTMLElement>('body')
const menuStyle = ref<CSSProperties>({})
const open = ref(false)
const above = ref(false)

function close(restoreFocus = false) {
  if (!open.value) return
  open.value = false
  if (restoreFocus) {
    nextTick(() => triggerEl.value?.focus({ preventScroll: true }))
  }
}

function hidePopup(el: Element) {
  el.setAttribute('inert', '')
  el.setAttribute('aria-hidden', 'true')
}

async function show() {
  if (props.disabled) return
  // Render inside the active modal dialog's top layer so the dialog never covers the menu.
  teleportTarget.value = triggerEl.value?.closest('dialog') ?? 'body'
  open.value = true
  menuStyle.value = { visibility: 'hidden' }
  await nextTick()
  if (!open.value || !menuEl.value || !triggerEl.value) return
  const anchor = triggerEl.value.getBoundingClientRect()
  const { offsetWidth: width, offsetHeight: height } = menuEl.value
  const left = Math.max(8, Math.min(anchor.right, window.innerWidth - 8) - width)
  const below = anchor.bottom + 6
  const top = below + height <= window.innerHeight - 8 ? below : Math.max(8, anchor.top - height - 6)
  above.value = top < anchor.top
  menuStyle.value = { left: `${left}px`, top: `${top}px` }
  await nextTick()
  itemEl.value?.focus({ preventScroll: true })
}

function onTriggerKeydown(event: KeyboardEvent) {
  if (event.key === 'Escape' && open.value) {
    event.preventDefault()
    event.stopPropagation()
    close(true)
    return
  }
  if (['Enter', ' ', 'ArrowDown', 'ArrowUp'].includes(event.key)) {
    event.preventDefault()
    event.stopPropagation()
    if (open.value) close(true)
    else void show()
  }
}

function onMenuKeydown(event: KeyboardEvent) {
  if (event.key === 'Escape') {
    event.preventDefault()
    event.stopPropagation()
    close(true)
    return
  }
  if (event.key === 'Tab') {
    close(false)
    const trigger = triggerEl.value
    const dialog = trigger?.closest('dialog')
    if (!trigger || !dialog) return trigger?.focus({ preventScroll: true })
    // WebKit can skip buttons when tabbing out of a teleported menu on macOS.
    const buttons = Array.from(dialog.querySelectorAll<HTMLButtonElement>('button:enabled:not([role="menuitem"])'))
    const index = buttons.indexOf(trigger)
    if (index < 0) return
    event.preventDefault()
    buttons[(index + (event.shiftKey ? -1 : 1) + buttons.length) % buttons.length].focus()
    return
  }
  if (['ArrowDown', 'ArrowUp', 'Home', 'End'].includes(event.key)) {
    event.preventDefault()
    itemEl.value?.focus({ preventScroll: true })
  }
}

function choose() {
  if (props.disabled) return
  close(true)
  emit('select')
}

function outside(event: Event) {
  const target = event.target
  if (target instanceof Node && (triggerEl.value?.contains(target) || menuEl.value?.contains(target))) return
  close(false)
}

function onResizeOrBlur() {
  close(false)
}

watch(() => props.disabled, disabled => { if (disabled) close(false) })
watch(open, (visible, _, cleanup) => {
  if (!visible) return
  const list = triggerEl.value?.closest('.dialog-scroll')
  const top = list?.scrollTop, left = list?.scrollLeft
  function onScroll(event: Event) {
    // A scroll queued before the click can arrive after the popup opens.
    if (list && event.target === list && list.scrollTop === top && list.scrollLeft === left) return
    outside(event)
  }
  document.addEventListener('pointerdown', outside, true)
  window.addEventListener('scroll', onScroll, true)
  window.addEventListener('resize', onResizeOrBlur)
  window.addEventListener('blur', onResizeOrBlur)
  cleanup(() => {
    document.removeEventListener('pointerdown', outside, true)
    window.removeEventListener('scroll', onScroll, true)
    window.removeEventListener('resize', onResizeOrBlur)
    window.removeEventListener('blur', onResizeOrBlur)
  })
})
</script>

<template>
  <button
    ref="triggerEl"
    type="button"
    class="row-menu-trigger icon"
    :aria-label="label"
    :title="tooltip"
    aria-haspopup="menu"
    :aria-expanded="open"
    :aria-controls="open ? menuId : undefined"
    :disabled="disabled"
    @click="open ? close(true) : show()"
    @keydown="onTriggerKeydown"
  >
    <MoreHorizontal class="ico sm" aria-hidden="true" />
  </button>
  <Teleport :to="teleportTarget">
    <Transition name="choice-pop" @before-leave="hidePopup">
      <div
        v-if="open"
        :id="menuId"
        ref="menuEl"
        class="row-menu-popup"
        :class="{ 'is-above': above }"
        role="menu"
        :aria-label="label"
        :style="menuStyle"
        @keydown="onMenuKeydown"
      >
        <button
          ref="itemEl"
          type="button"
          class="row-menu-item danger"
          role="menuitem"
          @click="choose"
        >
          {{ actionLabel }}
        </button>
      </div>
    </Transition>
  </Teleport>
</template>

<style scoped>
.row-menu-trigger { width: 32px; height: 32px; border-radius: 9px; color: var(--muted); flex: none; }
.row-menu-trigger:hover:not(:disabled),
.row-menu-trigger[aria-expanded=true] { background: var(--hover); color: var(--ink); }
.row-menu-trigger:focus-visible { outline: 2px solid var(--green); outline-offset: 1px; }
.row-menu-popup {
  position: fixed; z-index: 20; width: max-content; min-width: 132px; max-width: min(240px, 100vw - 16px);
  padding: 5px; border-radius: 13px; border: 1px solid var(--line); color: var(--body); background: var(--bg);
  box-shadow: 0 8px 28px #0000001a, 0 2px 6px #0000000a; transform-origin: top right;
}
.row-menu-popup.is-above { transform-origin: bottom right; }
:root[data-theme=dark] .row-menu-popup { background: var(--shade); border-color: var(--edge); box-shadow: 0 8px 30px #0004; }
.row-menu-item {
  width: 100%; justify-content: flex-start; padding: 8px 11px; border-radius: 9px;
  font-size: 13px; line-height: 1.4; color: var(--body); white-space: nowrap;
}
.row-menu-item:hover, .row-menu-item:focus-visible { background: var(--hover); color: var(--ink); outline: none; }
.row-menu-item.danger:hover, .row-menu-item.danger:focus-visible { color: var(--warn); background: var(--warn-bg); }
@media (prefers-reduced-motion: no-preference) {
  .choice-pop-enter-active { transition: opacity .13s var(--ease-out), transform .16s var(--ease-out); }
  .choice-pop-leave-active { transition: opacity .1s var(--ease-out), transform .12s var(--ease-out); }
  .choice-pop-enter-from, .choice-pop-leave-to { opacity: 0; transform: translateY(-4px) scale(.97); }
  .is-above.choice-pop-enter-from, .is-above.choice-pop-leave-to { transform: translateY(4px) scale(.97); }
}
</style>
