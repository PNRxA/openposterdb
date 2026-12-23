<script setup lang="ts">
import { Checkbox } from '@/components/ui/checkbox'
import type { ImageKind } from '@/lib/cacheKey'
import ImageThumb from './ImageThumb.vue'
import { KINDS } from './kinds'
import RowActions from './RowActions.vue'
import { fullTime, relativeTime, shortId, type ImageRow } from './rows'

defineProps<{
  kind: ImageKind
  rows: ImageRow[]
  selectedKeys: Set<string>
  thumbFn: (key: string) => Promise<Response>
  imageFn: (key: string) => Promise<Response>
  renderFn: (key: string) => Promise<Response>
  listedAt: number
}>()
const emit = defineEmits<{
  toggle: [key: string, on: boolean]
  view: [row: ImageRow]
  refetch: [row: ImageRow]
  purge: [row: ImageRow]
}>()
</script>

<template>
  <ul
    class="grid grid-cols-2 gap-x-3.5 gap-y-4 md:gap-x-4 md:gap-y-4.5 xl:gap-x-4.5 xl:gap-y-5 wide:gap-x-5 wide:gap-y-8"
    :class="KINDS[kind].wide ? 'md:grid-cols-3 xl:grid-cols-4' : 'md:grid-cols-4 xl:grid-cols-6'"
  >
    <li v-for="row in rows" :key="row.key" class="group relative min-w-0">
      <button
        type="button"
        class="block w-full rounded-sm"
        :class="selectedKeys.has(row.key) && 'outline-2 outline-offset-2 outline-primary'"
        :aria-label="`View ${kind} ${row.titleId}`"
        @click="emit('view', row)"
      >
        <ImageThumb :kind="kind" :cache-key="row.key" :version="row.updatedAt" :in-memory="row.inMemory" :load="thumbFn" :image-fn="imageFn" :render-fn="renderFn" :listed-at="listedAt" class="w-full" />
      </button>
      <!-- Without a pointer to hover with, the bulk bar has the same actions. -->
      <div
        class="absolute top-2 right-2 opacity-0 transition-opacity group-hover:opacity-100 focus-within:opacity-100 has-data-[state=open]:opacity-100 max-lg:hidden"
      >
        <RowActions
          menu-only
          :kind="kind"
          :row="row"
          @view="emit('view', row)"
          @refetch="emit('refetch', row)"
          @purge="emit('purge', row)"
        />
      </div>
      <div class="mt-2.25 flex items-center gap-2 tabular-nums">
        <Checkbox
          :model-value="selectedKeys.has(row.key)"
          :aria-label="`Select ${row.titleId}`"
          class="size-4 after:-inset-3.75"
          @update:model-value="(v) => emit('toggle', row.key, v === true)"
        />
        <span class="min-w-0 font-mono text-sm font-[550] wrap-break-word" :title="row.key">{{ shortId(row) }}</span>
        <span v-if="row.releaseDate" class="ml-auto text-sm text-muted-foreground">{{ row.releaseDate.slice(0, 4) }}</span>
      </div>
      <p class="mt-0.75 flex justify-between gap-2 text-xs text-muted-foreground">
        <span>{{ row.size ?? '—' }}</span>
        <span :title="fullTime(row.updatedAt)">{{ relativeTime(row.updatedAt) }}</span>
      </p>
    </li>
  </ul>
</template>
