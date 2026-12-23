<script setup lang="ts">
import { computed, shallowRef, watch } from 'vue'
import { Button } from '@/components/ui/button'
import { Dialog, DialogContent, DialogDescription, DialogHeader, DialogTitle } from '@/components/ui/dialog'
import type { ImageKind } from '@/lib/cacheKey'
import BulkProgress from './BulkProgress.vue'
import { KINDS, useInvalidateImages } from './kinds'
import { canRefetch, refetchTitle, titlesOf, type DeleteFn, type FetchFn, type Title } from './operations'
import { cdnNote, type ImageRow } from './rows'
import { useBulkRun } from './useBulkRun'
import { useReturnFocus } from './useReturnFocus'

/** Purges each selected title, then renders it once with the global defaults. */
const props = defineProps<{ kind: ImageKind; rows: ImageRow[]; deleteFn: DeleteFn; fetchFn: FetchFn }>()
const emit = defineEmits<{
  refetched: [message: string]
  /** Ended with these titles still to do. */
  incomplete: [titles: Title[]]
}>()
const open = defineModel<boolean>('open', { required: true })
const returnFocus = useReturnFocus(open)

const invalidate = useInvalidateImages()
const job = useBulkRun()
const { phase, total, finished, stopping } = job

const idOf = (title: Title) => `${title.idType}/${title.titleId}`
const titles = computed(() => titlesOf(props.rows))
const eligible = computed(() => titles.value.filter((title) => canRefetch(props.kind, title)))
const skipped = computed(() => titles.value.filter((title) => !canRefetch(props.kind, title)))
const titleCount = (n: number) => (n === 1 ? '1 title' : `${n} titles`)

/** Title ID to what went wrong, or null once done. Kept over retries. */
const results = shallowRef(new Map<string, string | null>())
const unfinished = computed(() => eligible.value.filter((title) => results.value.get(idOf(title)) !== null))
const failed = computed(() => unfinished.value.filter((title) => results.value.has(idOf(title))))
const failures = computed(() => failed.value.map((title) => ({ id: idOf(title), message: results.value.get(idOf(title))! })))
const notStarted = computed(() => unfinished.value.length - failed.value.length)

watch(open, (isOpen) => {
  if (!isOpen) return
  job.reset()
  results.value = new Map()
})
function onOpenChange(value: boolean) {
  if (phase.value !== 'running') open.value = value
}

async function refetch(title: Title): Promise<string | null> {
  const result = await refetchTitle(props.deleteFn, props.fetchFn, title)
  switch (result.status) {
    case 'done':
      return null
    case 'purge-failed':
      return `Could not be purged, so nothing changed: ${result.error}`
    case 'purge-unknown':
      return `Not known whether it was purged, and no new ${props.kind} was fetched: ${result.error}`
    case 'fetch-failed':
      return `Purged, but the new ${props.kind} could not be fetched: ${result.error}`
  }
}

async function run(targets: Title[]) {
  await job.run(targets, async (title) => {
    const result = await refetch(title)
    results.value = new Map(results.value).set(idOf(title), result)
    return null
  })
  invalidate(props.kind)
  if (unfinished.value.length) {
    emit('incomplete', unfinished.value)
    return
  }
  open.value = false
  emit('refetched', `Refetched ${eligible.value.length === 1 ? idOf(eligible.value[0]!) : titleCount(eligible.value.length)}.`)
}
</script>

<template>
  <Dialog :open="open" @update:open="onOpenChange">
    <DialogContent class="sm:max-w-md" :show-close-button="phase !== 'running'" @close-auto-focus="returnFocus">
      <DialogHeader>
        <DialogTitle>Refetch {{ titleCount(titles.length) }}</DialogTitle>
        <DialogDescription v-if="phase === 'finished'" role="status">
          Refetched {{ eligible.length - unfinished.length }} of {{ eligible.length }}.{{ notStarted ? ` ${notStarted} not started and left as ${notStarted === 1 ? 'it was' : 'they were'}.` : '' }}
        </DialogDescription>
        <DialogDescription v-else-if="eligible.length">
          This removes <strong>every</strong> cached {{ kind }} of
          {{ eligible.length === 1 ? 'this title' : `these ${eligible.length} titles` }}, not only the
          {{ rows.length === 1 ? 'one' : 'ones' }} you picked, then renders one new {{ kind }}
          {{ eligible.length === 1 ? '' : 'for each ' }}with the global default settings. Other variants regenerate when they are next requested.{{ cdnNote(rows) }}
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
          <Button v-if="eligible.length" @click="run(eligible)">Refetch {{ titleCount(eligible.length) }}</Button>
        </template>
        <Button v-else-if="phase === 'running'" variant="outline" :disabled="stopping" @click="job.stop">
          {{ stopping ? 'Stopping' : 'Stop' }}
        </Button>
        <template v-else>
          <Button v-if="failed.length" variant="outline" @click="run(failed)">Retry {{ failed.length }} failed</Button>
          <Button @click="open = false">Close</Button>
        </template>
      </div>
    </DialogContent>
  </Dialog>
</template>
