<script setup lang="ts">
import { computed } from 'vue'
import { ArrowDown, ArrowUp } from 'lucide-vue-next'
import { Checkbox } from '@/components/ui/checkbox'
import { Table, TableBody, TableCell, TableHead, TableHeader, TableRow } from '@/components/ui/table'
import type { ImageKind } from '@/lib/cacheKey'
import ImageThumb from './ImageThumb.vue'
import { KINDS } from './kinds'
import RowActions from './RowActions.vue'
import { fullTime, isoDay, relativeTime, type ImageRow } from './rows'
import type { SortField, SortOrder } from './useImageListState'

const props = defineProps<{
  kind: ImageKind
  rows: ImageRow[]
  selectedKeys: Set<string>
  allState: boolean | 'indeterminate'
  sort: SortField
  order: SortOrder
  thumbFn: (key: string) => Promise<Response>
  imageFn: (key: string) => Promise<Response>
  renderFn: (key: string) => Promise<Response>
  listedAt: number
}>()
const emit = defineEmits<{
  toggle: [key: string, on: boolean]
  toggleAll: [on: boolean]
  sort: [sort: SortField, order: SortOrder]
  view: [row: ImageRow]
  refetch: [row: ImageRow]
  purge: [row: ImageRow]
}>()

const wide = computed(() => KINDS[props.kind].wide)

// Columns appear as the space allows: size joins the badges column on tablets
// for 16:9 images, and everything sits under the ID on phones.
const col = {
  type: 'max-[87.5rem]:hidden',
  release: 'max-[87.5rem]:hidden',
  created: 'max-wide:hidden',
}
const sizeCol = computed(() => (wide.value ? 'max-xl:hidden' : 'max-md:hidden'))

const sortable = [
  { field: 'created', label: 'Created', class: col.created },
  { field: 'updated', label: 'Updated', class: 'max-md:hidden' },
] as const

function ariaSort(field: SortField) {
  if (props.sort !== field) return undefined
  return props.order === 'asc' ? 'ascending' : 'descending'
}
function sortBy(field: SortField) {
  emit('sort', field, props.sort === field && props.order === 'desc' ? 'asc' : 'desc')
}
</script>

<template>
  <div class="max-md:bleed-x max-md:border-t">
    <Table>
      <TableHeader class="max-md:hidden">
        <TableRow>
          <TableHead class="w-8 pr-2.5! pl-3.5">
            <Checkbox
              :model-value="allState"
              aria-label="Select all on this page"
              @update:model-value="(v) => emit('toggleAll', v === true)"
            />
          </TableHead>
          <TableHead class="w-0">{{ kind.charAt(0).toUpperCase() + kind.slice(1) }}</TableHead>
          <TableHead>ID</TableHead>
          <TableHead :class="col.type">Type</TableHead>
          <TableHead class="w-full">Badges</TableHead>
          <TableHead :class="sizeCol">Size</TableHead>
          <TableHead :class="col.release">Release date</TableHead>
          <TableHead v-for="c in sortable" :key="c.field" :class="c.class" :aria-sort="ariaSort(c.field)">
            <button
              type="button"
              class="inline-flex h-10 items-center gap-1 rounded-sm hover:text-foreground max-lg:h-11"
              @click="sortBy(c.field)"
            >
              {{ c.label }}
              <component
                :is="order === 'asc' ? ArrowUp : ArrowDown"
                v-if="sort === c.field"
                class="size-3.5"
                aria-hidden="true"
              />
            </button>
          </TableHead>
          <TableHead><span class="sr-only">Actions</span></TableHead>
        </TableRow>
      </TableHeader>
      <TableBody>
        <TableRow
          v-for="row in rows"
          :key="row.key"
          class="cursor-pointer wide:text-base"
          :data-state="selectedKeys.has(row.key) ? 'selected' : undefined"
          @click="emit('view', row)"
        >
          <TableCell class="w-8 pl-4 md:pr-2.5! md:pl-3.5" @click.stop>
            <Checkbox
              :model-value="selectedKeys.has(row.key)"
              :aria-label="`Select ${row.titleId}`"
              @update:model-value="(v) => emit('toggle', row.key, v === true)"
            />
          </TableCell>
          <TableCell class="max-md:pl-3.5">
            <ImageThumb
              :kind="kind"
              :cache-key="row.key"
              :version="row.updatedAt"
              :in-memory="row.inMemory"
              :load="thumbFn"
              :image-fn="imageFn"
              :render-fn="renderFn"
              :listed-at="listedAt"
              :class="wide ? 'w-32 xl:w-37.25 wide:w-42.75' : 'w-14 wide:w-16'"
            />
          </TableCell>
          <TableCell class="whitespace-normal max-md:w-full max-md:px-1 md:min-w-25">
            <div class="font-mono text-md font-[550] md:text-sm wide:text-md" :title="row.key">{{ row.titleId }}</div>
            <div class="mt-0.5 md:hidden">
              <p class="text-sm leading-tight text-foreground-soft">{{ row.badges ?? '—' }}</p>
              <p class="mt-0.5 text-xs text-muted-foreground">Updated {{ relativeTime(row.updatedAt) }}</p>
            </div>
          </TableCell>
          <TableCell :class="col.type">{{ row.idType || '—' }}</TableCell>
          <TableCell class="whitespace-normal max-md:hidden md:min-w-36">
            <div>{{ row.badges ?? '—' }}</div>
            <div v-if="row.badgeDetail" class="text-xs text-muted-foreground wide:text-sm" :class="wide && 'max-xl:hidden'">
              {{ row.badgeDetail }}
            </div>
            <div v-if="wide && row.size" class="text-xs text-muted-foreground xl:hidden">
              {{ [row.size, row.width].filter(Boolean).join(', ') }}
            </div>
          </TableCell>
          <TableCell :class="sizeCol">
            <div>{{ row.size ?? '—' }}</div>
            <div v-if="row.width" class="text-xs text-muted-foreground wide:text-sm">{{ row.width }}</div>
          </TableCell>
          <TableCell :class="col.release">{{ row.releaseDate || '—' }}</TableCell>
          <TableCell :class="col.created">{{ isoDay(row.createdAt) }}</TableCell>
          <TableCell class="max-md:hidden" :title="fullTime(row.updatedAt)">{{ relativeTime(row.updatedAt) }}</TableCell>
          <TableCell class="pr-1.5 text-right max-md:pl-0 xl:pr-3.5" @click.stop>
            <RowActions
              :kind="kind"
              :row="row"
              @view="emit('view', row)"
              @refetch="emit('refetch', row)"
              @purge="emit('purge', row)"
            />
          </TableCell>
        </TableRow>
      </TableBody>
    </Table>
  </div>
</template>
