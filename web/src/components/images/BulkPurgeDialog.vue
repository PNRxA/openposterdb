<script setup lang="ts">
import { computed, watch } from 'vue'
import { Button } from '@/components/ui/button'
import { Dialog, DialogContent, DialogDescription, DialogHeader, DialogTitle } from '@/components/ui/dialog'
import type { ImageKind } from '@/lib/cacheKey'
import BulkProgress from './BulkProgress.vue'
import { countOf, KINDS, useInvalidateImages } from './kinds'
import { purgeVariant, titlesOf, type DeleteFn } from './operations'
import type { ImageRow } from './rows'
import { useBulkRun } from './useBulkRun'
import { useReturnFocus } from './useReturnFocus'

/** Deletes exactly the selected variants, nothing else of their titles. */
const props = defineProps<{ kind: ImageKind; rows: ImageRow[]; deleteFn: DeleteFn }>()
const emit = defineEmits<{ purged: [message: string] }>()
const open = defineModel<boolean>('open', { required: true })
const returnFocus = useReturnFocus(open)

const invalidate = useInvalidateImages()
const job = useBulkRun()
const { phase, total, finished, failures, stopping, notStarted } = job
const titleCount = computed(() => titlesOf(props.rows).length)

watch(open, (isOpen) => {
  if (isOpen) job.reset()
})
function onOpenChange(value: boolean) {
  if (phase.value !== 'running') open.value = value
}

async function confirm() {
  await job.run(props.rows, async (row) => {
    const message = await purgeVariant(props.deleteFn, row)
    return message === null ? null : { id: row.key, message }
  })
  invalidate(props.kind)
  if (failures.value.length || notStarted.value) return
  open.value = false
  emit('purged', `Purged ${countOf(total.value, props.kind)}.`)
}
</script>

<template>
  <Dialog :open="open" @update:open="onOpenChange">
    <DialogContent class="sm:max-w-md" :show-close-button="phase !== 'running'" @close-auto-focus="returnFocus">
      <DialogHeader>
        <DialogTitle>Purge {{ countOf(rows.length, kind) }}</DialogTitle>
        <DialogDescription v-if="phase !== 'finished'">
          This removes exactly the {{ rows.length === 1 ? 'variant' : `${rows.length} variants` }} you selected, from
          {{ titleCount === 1 ? '1 title' : `${titleCount} titles` }}. Other variants of the same
          {{ titleCount === 1 ? 'title' : 'titles' }} stay cached. Removed {{ KINDS[kind].plural }} regenerate on the next request.
        </DialogDescription>
        <DialogDescription v-else role="status">
          Purged {{ finished - failures.length }} of {{ total }}.<template v-if="failures.length"> These are still cached:</template>
          <template v-if="notStarted"> {{ notStarted }} not started.</template>
        </DialogDescription>
      </DialogHeader>
      <BulkProgress v-if="phase !== 'idle'" verb="Purging:" :running="phase === 'running'" :finished="finished" :total="total" :failures="failures" />
      <div class="flex flex-wrap justify-end gap-2">
        <template v-if="phase === 'idle'">
          <Button variant="outline" @click="open = false">Cancel</Button>
          <Button variant="destructive" @click="confirm">Purge {{ countOf(rows.length, kind) }}</Button>
        </template>
        <Button v-else-if="phase === 'running'" variant="outline" :disabled="stopping" @click="job.stop">
          {{ stopping ? 'Stopping' : 'Stop' }}
        </Button>
        <Button v-else @click="open = false">Close</Button>
      </div>
    </DialogContent>
  </Dialog>
</template>
