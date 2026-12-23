<script setup lang="ts">
import { ref } from 'vue'
import { useClipboard } from '@vueuse/core'
import { Check, Copy } from 'lucide-vue-next'
import { Button } from '@/components/ui/button'

const props = withDefaults(defineProps<{ text: string; label?: string }>(), { label: 'Copy' })

// `legacy` because the clipboard API is missing on plain-HTTP servers.
const { copy, copied } = useClipboard({ legacy: true })
const failed = ref(false)

async function onClick() {
  failed.value = false
  try {
    await copy(props.text)
  } catch {
    failed.value = true
  }
}
</script>

<template>
  <Button type="button" @click="onClick">
    <component :is="copied ? Check : Copy" aria-hidden="true" />
    <!-- Both labels share a cell so the button keeps its width. -->
    <span class="grid justify-items-center *:[grid-area:1/1]" aria-live="polite">
      <span :class="(copied || failed) && 'invisible'">{{ label }}</span>
      <span v-if="copied">Copied</span>
      <span v-else-if="failed">Copy failed</span>
    </span>
  </Button>
</template>
