<script setup lang="ts">
import { ref, watch } from 'vue'
import { Loader2 } from 'lucide-vue-next'
import { Button } from '@/components/ui/button'
import { Dialog, DialogContent, DialogDescription, DialogHeader, DialogTitle } from '@/components/ui/dialog'
import type { PurgeScope } from '@/lib/api'
import type { ImageKind } from '@/lib/cacheKey'
import { useInvalidateImages } from './kinds'
import { readError, type DeleteFn } from './operations'
import { cdnNote, type ImageRow } from './rows'
import { useReturnFocus } from './useReturnFocus'

/** Purge from one row: that exact variant, or every variant of its title. */
const props = defineProps<{ kind: ImageKind; row: ImageRow | null; deleteFn: DeleteFn }>()
const emit = defineEmits<{ purged: [message: string] }>()
const open = defineModel<boolean>('open', { required: true })
const returnFocus = useReturnFocus(open)

const invalidate = useInvalidateImages()
const loading = ref<PurgeScope | null>(null)
const error = ref('')
watch(open, (isOpen) => {
  if (isOpen) error.value = ''
})

async function confirm(scope: PurgeScope) {
  const row = props.row
  if (!row || loading.value) return
  loading.value = scope
  error.value = ''
  try {
    const res = await props.deleteFn(row.idType, scope === 'variant' ? row.value : row.titleId, scope)
    if (!res.ok) {
      error.value = await readError(res)
      return
    }
    open.value = false
    emit(
      'purged',
      scope === 'variant' ? `Purged one ${props.kind} of ${row.titleId}.` : `Purged every ${props.kind} of ${row.titleId}.`,
    )
    invalidate(props.kind)
  } catch (e) {
    error.value = e instanceof Error ? e.message : 'Purge failed'
  } finally {
    loading.value = null
  }
}
</script>

<template>
  <Dialog v-model:open="open">
    <DialogContent class="sm:max-w-md" @close-auto-focus="returnFocus">
      <DialogHeader>
        <DialogTitle>Purge {{ kind }}</DialogTitle>
        <DialogDescription>
          Remove just this one cached {{ kind }} variant, or every variant of
          this title? Anything removed is regenerated on the next request.{{ cdnNote(row ? [row] : []) }}
        </DialogDescription>
      </DialogHeader>
      <div class="space-y-1 rounded-md border bg-muted p-2.5 font-mono text-xs break-all">
        <p><span class="text-muted-foreground">this variant: </span>{{ row?.key }}</p>
        <p><span class="text-muted-foreground">entire title: </span>{{ row?.idType }}/{{ row?.titleId }}</p>
      </div>
      <p v-if="error" role="alert" class="text-sm text-destructive">{{ error }}</p>
      <div class="flex flex-wrap justify-end gap-2">
        <Button variant="outline" :disabled="!!loading" @click="open = false">Cancel</Button>
        <Button variant="destructive-outline" :disabled="!!loading" @click="confirm('variant')">
          <Loader2 v-if="loading === 'variant'" class="animate-spin" />
          This variant
        </Button>
        <Button variant="destructive" :disabled="!!loading" @click="confirm('title')">
          <Loader2 v-if="loading === 'title'" class="animate-spin" />
          Entire title
        </Button>
      </div>
    </DialogContent>
  </Dialog>
</template>
