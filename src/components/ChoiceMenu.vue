<script setup lang="ts">
import { computed, nextTick, ref, useId, watch, type CSSProperties } from 'vue'
import { Check, ChevronDown } from 'lucide-vue-next'

const props = defineProps<{
  label: string
  value: string
  options: readonly { value: string; label: string }[]
  disabled?: boolean
}>()
const emit = defineEmits<{ change: [value: string] }>()

const listId = useId()
const triggerEl = ref<HTMLButtonElement>()
const menuEl = ref<HTMLElement>()
const menuStyle = ref<CSSProperties>({})
const above = ref(false)
const selectedIndex = computed(() => props.options.findIndex(option => option.value === props.value))
const active = ref(-1)
const open = computed(() => active.value >= 0)

function close() { active.value = -1 }

function hidePopup(el: Element) {
  el.setAttribute('inert', '')
  el.setAttribute('aria-hidden', 'true')
}

async function show(index: number) {
  if (props.disabled || !props.options.length) return
  triggerEl.value?.focus({ preventScroll: true })
  active.value = Math.max(0, index)
  menuStyle.value = { visibility: 'hidden' }
  await nextTick()
  if (!open.value || !menuEl.value || !triggerEl.value) return

  // The popup lives outside the scrolling panel so its rounded edges cannot clip options.
  const anchor = triggerEl.value.getBoundingClientRect()
  const { offsetWidth: width, offsetHeight: height } = menuEl.value
  const left = Math.max(8, Math.min(anchor.right, window.innerWidth - 8) - width)
  const below = anchor.bottom + 6
  const caption = document.querySelector('.titlebar')?.getBoundingClientRect().bottom ?? 0
  const roomAbove = anchor.top - 6 - caption - 8
  const roomBelow = window.innerHeight - 8 - below
  above.value = height > roomBelow && roomAbove > roomBelow
  const space = above.value ? roomAbove : roomBelow
  const [first, second] = menuEl.value.querySelectorAll<HTMLElement>('.choice-option')
  const step = second ? second.offsetTop - first.offsetTop : 0
  // Leave a whole number of options visible when the popup has to scroll.
  const maxHeight = step && height > space
    ? Math.max(step, height - Math.ceil((height - space) / step) * step)
    : space
  const top = above.value ? anchor.top - 6 - Math.min(height, maxHeight) : below
  menuStyle.value = { left: left + 'px', top: top + 'px', maxHeight: maxHeight + 'px' }
  await nextTick()
  revealActive()
}

function revealActive() {
  const menu = menuEl.value
  const item = menu?.children[active.value] as HTMLElement | undefined
  if (!menu || !item) return
  const inset = (menu.firstElementChild as HTMLElement).offsetTop
  const end = item.offsetTop + item.offsetHeight + inset
  if (item.offsetTop - inset < menu.scrollTop) menu.scrollTop = item.offsetTop - inset
  else if (end > menu.scrollTop + menu.clientHeight) menu.scrollTop = end - menu.clientHeight
}

function choose(index: number) {
  if (!open.value) return
  const option = props.options[index]
  close()
  if (!props.disabled && option && option.value !== props.value) emit('change', option.value)
}

function onKeydown(event: KeyboardEvent) {
  const { key } = event
  if (key === 'Tab') return close()
  if (key === 'Escape' && open.value) {
    event.preventDefault()
    event.stopPropagation()
    return close()
  }
  if (!['Enter', ' ', 'Home', 'End', 'ArrowUp', 'ArrowDown'].includes(key)) return
  event.preventDefault()
  const count = props.options.length
  if (!count || props.disabled) return
  const edge = key === 'Home' ? 0 : key === 'End' ? count - 1 : null
  if (!open.value) return show(edge ?? selectedIndex.value)
  if (key === 'Enter' || key === ' ') return choose(active.value)
  active.value = edge ?? (active.value + (key === 'ArrowUp' ? -1 : 1) + count) % count
  revealActive()
}

function outside(event: Event) {
  const target = event.target
  if (target instanceof Node && (triggerEl.value?.contains(target) || menuEl.value?.contains(target))) return
  close()
}

watch(() => props.disabled, disabled => { if (disabled) close() })
watch(open, (visible, _, cleanup) => {
  if (!visible) return
  document.addEventListener('pointerdown', outside, true)
  window.addEventListener('scroll', outside, true)
  window.addEventListener('resize', close)
  window.addEventListener('blur', close)
  cleanup(() => {
    document.removeEventListener('pointerdown', outside, true)
    window.removeEventListener('scroll', outside, true)
    window.removeEventListener('resize', close)
    window.removeEventListener('blur', close)
  })
})
</script>

<template>
  <button ref="triggerEl" type="button" class="choice-trigger" role="combobox" :aria-label="label"
    :aria-expanded="open" aria-haspopup="listbox" :aria-controls="open ? listId : undefined"
    :aria-activedescendant="open ? `${listId}-${active}` : undefined" :disabled="disabled"
    @mousedown.left="open && $event.preventDefault()"
    @click="open ? close() : show(selectedIndex)" @keydown="onKeydown" @blur="close">
    <span>{{ options[selectedIndex]?.label ?? value }}</span>
    <ChevronDown :size="15" aria-hidden="true" />
  </button>
  <Teleport to="body">
    <Transition name="choice-pop" @before-leave="hidePopup">
      <div v-if="open" :id="listId" ref="menuEl" class="choice-popup" :class="{ 'is-above': above }" role="listbox"
        :aria-label="label" :style="menuStyle" @mousedown.prevent>
        <div v-for="(option, index) in options" :key="option.value" :id="`${listId}-${index}`"
          class="choice-option" role="option" :aria-selected="option.value === value"
          :class="{ active: index === active }" @pointermove="active = index" @click="choose(index)">
          <span>{{ option.label }}</span>
          <Check v-if="option.value === value" :size="15" aria-hidden="true" />
        </div>
      </div>
    </Transition>
  </Teleport>
</template>

<style scoped>
.choice-trigger,.choice-option{font-size:13px;line-height:1.45;border-radius:9px;color:var(--body)}
.choice-trigger{max-width:60%;min-height:32px;gap:6px;padding:5px 7px 5px 10px}
.choice-trigger:hover:not(:disabled),.choice-trigger[aria-expanded=true]{background:var(--shade);color:var(--ink)}
.choice-trigger:focus-visible{outline:1.5px solid var(--muted);outline-offset:1px}
.choice-trigger svg{color:var(--muted);transition:transform .16s var(--ease-out),color .12s var(--ease-out)}
.choice-trigger:hover svg,.choice-trigger[aria-expanded=true] svg{color:var(--body)}
.choice-trigger[aria-expanded=true] svg{transform:rotate(180deg)}
.choice-trigger span,.choice-option span{white-space:nowrap;overflow:hidden;text-overflow:ellipsis}
.choice-popup{
  position:fixed;z-index:10;width:max-content;min-width:152px;max-width:min(280px,100vw - 16px);
  max-height:calc(100dvh - 16px);padding:6px;overflow:auto;overscroll-behavior:contain;
  border-radius:15px;border:1px solid var(--line);color:var(--body);background:var(--bg);
  box-shadow:0 8px 28px #0000001a,0 2px 6px #0000000a;transform-origin:top right;
}
.choice-popup.is-above{transform-origin:bottom right}
:root[data-theme=dark] .choice-popup{background:var(--shade);border-color:var(--edge);box-shadow:0 8px 30px #0004}
.choice-option{display:flex;align-items:center;justify-content:space-between;gap:16px;padding:8px 10px;cursor:pointer;user-select:none;transition:background-color .11s var(--ease-out),color .11s var(--ease-out)}
.choice-option+.choice-option{margin-top:2px}
.choice-option.active{background:var(--hover);color:var(--ink);outline:2px solid var(--focus);outline-offset:-2px}
.choice-option[aria-selected=true]{color:var(--ink);font-weight:500}
@media(prefers-reduced-motion:no-preference){
  .choice-pop-enter-active{transition:opacity .13s var(--ease-out),transform .16s var(--ease-out)}
  .choice-pop-leave-active{transition:opacity .1s var(--ease-out),transform .12s var(--ease-out)}
  .choice-pop-enter-from,.choice-pop-leave-to{opacity:0;transform:translateY(-4px) scale(.97)}
  .is-above.choice-pop-enter-from,.is-above.choice-pop-leave-to{transform:translateY(4px) scale(.97)}
}
</style>
