<script setup lang="ts">
import { nextTick, onBeforeUnmount, onMounted, ref } from 'vue'
import { Check, Copy } from 'lucide-vue-next'
import { Button } from '@/components/ui/button'

/** The one time a new key is shown in full. */
const props = defineProps<{ name: string; value: string }>()
defineEmits<{ dismiss: [] }>()

const code = ref<HTMLElement>()
const box = ref<HTMLElement>()
const copied = ref(false)
const failed = ref(false)
let timer: ReturnType<typeof setTimeout> | undefined

async function copy() {
  clearTimeout(timer)
  failed.value = false
  copied.value = false
  try {
    await navigator.clipboard.writeText(props.value)
    copied.value = true
  } catch {
    // The clipboard API needs HTTPS, which many home servers do not have.
    getSelection()?.selectAllChildren(code.value!)
    copied.value = document.execCommand?.('copy') ?? false
    failed.value = !copied.value
  }
  if (copied.value) timer = setTimeout(() => (copied.value = false), 2000)
}

onMounted(async () => {
  await nextTick()
  box.value?.scrollIntoView?.({ block: 'nearest' })
})
onBeforeUnmount(() => clearTimeout(timer))
</script>

<template>
  <div ref="box" data-testid="new-key" class="mt-4 rounded-md border border-primary bg-tint p-3.5 md:mt-5 md:px-4.5 md:py-4">
    <p role="status" class="wrap-anywhere">
      <b class="font-[650]">Copy the key for {{ name }} now.</b> It will not be shown again.
    </p>
    <div class="mt-3 flex flex-wrap gap-2.5 md:flex-nowrap md:items-start">
      <code
        ref="code"
        class="min-h-11 min-w-0 flex-1 basis-full rounded-md border border-input bg-background px-3 py-2.75 font-mono text-xs wrap-anywhere select-all md:basis-0 md:text-sm lg:min-h-9 lg:py-1.75"
      >{{ value }}</code>
      <Button variant="outline" class="max-md:flex-1" @click="copy">
        <Check v-if="copied" class="text-success" />
        <Copy v-else />
        {{ copied ? 'Copied' : 'Copy key' }}
      </Button>
      <Button variant="outline" class="max-md:flex-1" @click="$emit('dismiss')">Dismiss</Button>
    </div>
    <p v-if="failed" role="alert" class="mt-2 text-sm text-destructive">Could not copy. The key is selected, copy it by hand.</p>
  </div>
</template>
