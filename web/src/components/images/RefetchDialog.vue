<script setup lang="ts">
import { computed, watch } from 'vue'
import { Button } from '@/components/ui/button'
import { Dialog, DialogContent, DialogDescription, DialogHeader, DialogTitle } from '@/components/ui/dialog'
import type { ImageKind } from '@/lib/cacheKey'
import BulkProgress from './BulkProgress.vue'
import { KINDS, useInvalidateImages } from './kinds'
import { canRefetch, refetchTitle, titlesOf, type DeleteFn, type FetchFn, type Title } from './operations'
import type { ImageRow } from './rows'
import { useBulkRun } from './useBulkRun'
import { useReturnFocus } from './useReturnFocus'

/** Purges each selected title, then renders it once with the global defaults. */
const props = defineProps<{ kind: ImageKind; rows: ImageRow[]; deleteFn: DeleteFn; fetchFn: FetchFn }>()
const emit = defineEmits<{ refetched: [message: string] }>()
const open = defineModel<boolean>('open', { required: true })
const returnFocus = useReturnFocus(open)

const invalidate = useInvalidateImages()
const job = useBulkRun()
const { phase, total, finished, failures, stopping, notStarted } = job

const idOf = (title: Title) => `${title.idType}/${title.titleId}`
const titles = computed(() => titlesOf(props.rows))
const eligible = computed(() => titles.value.filter((title) => canRefetch(props.kind, title)))
const skipped = computed(() => titles.value.filter((title) => !canRefetch(props.kind, title)))
const titleCount = (n: number) => (n === 1 ? '1 title' : `${n} titles`)

watch(open, (isOpen) => {
  if (isOpen) job.reset()
})
function onOpenChange(value: boolean) {
  if (phase.value !== 'running') open.value = value
}

async function confirm() {
  await job.run(eligible.value, async (title) => {
    const result = await refetchTitle(props.deleteFn, props.fetchFn, title)
    if (result.status === 'done') return null
    return {
      id: idOf(title),
      message:
        result.status === 'purge-failed'
          ? `Could not be purged, so nothing changed: ${result.error}`
          : `Purged, but the new ${props.kind} could not be fetched: ${result.error}`,
    }
  })
  invalidate(props.kind)
  if (failures.value.length || notStarted.value) return
  open.value = false
  emit('refetched', `Refetched ${total.value === 1 ? idOf(eligible.value[0]!) : titleCount(total.value)}.`)
}
</script>

<template>
  <Dialog :open="open" @update:open="onOpenChange">
    <DialogContent class="sm:max-w-md" :show-close-button="phase !== 'running'" @close-auto-focus="returnFocus">
      <DialogHeader>
        <DialogTitle>Refetch {{ titleCount(titles.length) }}</DialogTitle>
        <DialogDescription v-if="phase === 'finished'" role="status">
          Refetched {{ finished - failures.length }} of {{ total }}.<template v-if="notStarted"> {{ notStarted }} not started and left as they were.</template>
        </DialogDescription>
        <DialogDescription v-else-if="eligible.length">
          This removes <strong>every</strong> cached {{ kind }} of
          {{ eligible.length === 1 ? 'this title' : `these ${eligible.length} titles` }}, not only the
          {{ rows.length === 1 ? 'one' : 'ones' }} you picked, then renders one new {{ kind }}
          {{ eligible.length === 1 ? '' : 'for each ' }}with the global default settings. Other variants regenerate when they are next requested.
        </DialogDescription>
        <DialogDescription v-else>
          The server can't fetch {{ KINDS[kind].plural }} by {{ titles.length === 1 ? 'this ID' : 'these IDs' }}, so nothing will be changed.
          You can still purge {{ rows.length === 1 ? 'it' : 'them' }}.
        </DialogDescription>
      </DialogHeader>
      <template v-if="phase === 'idle'">
        <ul v-if="eligible.length" class="max-h-40 overflow-y-auto rounded-md border bg-muted p-2.5 font-mono text-xs break-all">
          <li v-for="title in eligible" :key="idOf(title)">{{ idOf(title) }}</li>
        </ul>
        <p v-if="skipped.length" class="text-sm text-muted-foreground">
          <template v-if="eligible.length">Skipped, because the server can't fetch by {{ skipped.length === 1 ? 'this ID' : 'these IDs' }}: </template>
          <span class="font-mono text-xs break-all">{{ skipped.map(idOf).join(', ') }}</span>
        </p>
      </template>
      <BulkProgress v-if="phase !== 'idle'" verb="Refetching:" :running="phase === 'running'" :finished="finished" :total="total" :failures="failures" />
      <div class="flex flex-wrap justify-end gap-2">
        <template v-if="phase === 'idle'">
          <Button variant="outline" @click="open = false">{{ eligible.length ? 'Cancel' : 'Close' }}</Button>
          <Button v-if="eligible.length" @click="confirm">Refetch {{ titleCount(eligible.length) }}</Button>
        </template>
        <Button v-else-if="phase === 'running'" variant="outline" :disabled="stopping" @click="job.stop">
          {{ stopping ? 'Stopping' : 'Stop' }}
        </Button>
        <Button v-else @click="open = false">Close</Button>
      </div>
    </DialogContent>
  </Dialog>
</template>
