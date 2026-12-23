<script setup lang="ts">
import { ref, watch } from 'vue'
import { Loader2 } from 'lucide-vue-next'
import { Button } from '@/components/ui/button'
import { Dialog, DialogContent, DialogDescription, DialogHeader, DialogTitle } from '@/components/ui/dialog'
import type { ImageKind } from '@/lib/cacheKey'
import { countOf, KINDS, useInvalidateImages } from './kinds'
import { clearProblem, problemOf } from './operations'
import { CDN_KEEPS_COPIES, cdnNote, type ImageRow } from './rows'
import { useReturnFocus } from './useReturnFocus'

const props = defineProps<{
  kind: ImageKind
  /** Every cached image of this kind, whatever the current filters. */
  total?: number
  /** The page behind shows only part of them. */
  filtered?: boolean
  /** The rows on the page: they tell whether a CDN has copies. */
  rows?: ImageRow[]
  clearAllFn: () => Promise<Response>
}>()
const emit = defineEmits<{ cleared: [message: string] }>()
const open = defineModel<boolean>('open', { required: true })
const returnFocus = useReturnFocus(open)

const invalidate = useInvalidateImages()
const loading = ref(false)
const error = ref('')
watch(open, (isOpen) => {
  if (isOpen) error.value = ''
})
// Stays open while it runs, so the result is not lost.
function onOpenChange(value: boolean) {
  if (!loading.value) open.value = value
}

async function confirm() {
  if (loading.value) return
  loading.value = true
  error.value = ''
  try {
    const res = await props.clearAllFn()
    if (!res.ok) {
      error.value = clearProblem(await problemOf(res))
      return
    }
    const body = await res.json().catch(() => ({}))
    const n: number = body.meta_deleted ?? 0
    open.value = false
    const message = `Cleared ${n.toLocaleString()} cached ${n === 1 ? props.kind : KINDS[props.kind].plural}.`
    emit('cleared', body.external_cache_only ? `${message} ${CDN_KEEPS_COPIES}` : message)
    invalidate(props.kind)
  } catch (e) {
    error.value = clearProblem({ error: e instanceof Error ? e.message : 'Clear failed', unknown: true })
  } finally {
    loading.value = false
  }
}
</script>

<template>
  <Dialog :open="open" @update:open="onOpenChange">
    <DialogContent class="sm:max-w-sm" :show-close-button="!loading" @close-auto-focus="returnFocus">
      <DialogHeader>
        <DialogTitle>Clear {{ KINDS[kind].plural }}</DialogTitle>
        <DialogDescription>
          Remove <strong>all</strong> cached {{ KINDS[kind].plural }}<template v-if="total !== undefined"> ({{ countOf(total, kind) }})</template><template v-if="filtered">,
          including any hidden by the current filters</template>? Other image types are unaffected. They regenerate on the next request.{{ cdnNote(rows ?? []) }}
        </DialogDescription>
      </DialogHeader>
      <p v-if="error" role="alert" class="text-sm text-destructive">{{ error }}</p>
      <div class="flex flex-wrap justify-end gap-2">
        <Button variant="outline" :disabled="loading" @click="open = false">Cancel</Button>
        <!-- Not `disabled` while it runs: with nothing left to focus, Tab would leave the dialog. -->
        <Button variant="destructive" class="aria-disabled:opacity-50" :aria-disabled="loading" @click="confirm">
          <Loader2 v-if="loading" class="animate-spin" />
          Clear {{ KINDS[kind].plural }}
        </Button>
      </div>
    </DialogContent>
  </Dialog>
</template>
