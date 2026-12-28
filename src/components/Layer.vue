<script setup lang="ts">
import { type Component, onBeforeUnmount, onMounted, ref } from 'vue'
import { X } from 'lucide-vue-next'

const props = defineProps<{ title: string; icon: Component; subtitle?: string; closeLabel: string; locked?: boolean }>()
const emit = defineEmits<{ close: [] }>()
const dialog = ref<HTMLDialogElement>()
const body = ref<HTMLElement>()
defineExpose({ body })

function requestClose() {
  if (!props.locked) emit('close')
}
function outside(event: MouseEvent) {
  const rect = dialog.value!.getBoundingClientRect()
  if (event.clientX < rect.left || event.clientX > rect.right || event.clientY < rect.top || event.clientY > rect.bottom) requestClose()
}

onMounted(() => dialog.value?.showModal())
onBeforeUnmount(() => {
  const el = dialog.value
  if (!el) return
  // Restore focus immediately, leaving only a non-interactive exit animation.
  el.close()
  el.inert = true
  el.setAttribute('aria-hidden', 'true')
})
</script>

<template>
  <Teleport to="body">
    <dialog ref="dialog" :aria-label="title" @cancel.prevent="requestClose" @click.self="outside">
      <header class="dialog-head">
        <span class="dialog-symbol" aria-hidden="true"><component :is="icon" /></span>
        <h2>{{ title }}</h2>
        <p v-if="subtitle" class="sub">{{ subtitle }}</p>
        <slot name="tools" />
        <button v-if="!$slots.footer && !$slots.tools" class="icon" :aria-label="closeLabel" :disabled="locked" @click="requestClose">
          <X class="ico" aria-hidden="true" />
        </button>
      </header>
      <div ref="body" class="dialog-body dialog-scroll" tabindex="-1" autofocus><slot /></div>
      <footer v-if="$slots.footer" class="dialog-foot actions"><slot name="footer" /></footer>
    </dialog>
  </Teleport>
</template>
