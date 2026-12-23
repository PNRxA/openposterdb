<script setup lang="ts">
import { computed, nextTick, ref, shallowRef, useTemplateRef, watch } from 'vue'
import { keepPreviousData, useQuery, useQueryClient } from '@tanstack/vue-query'
import { ChevronLeft, ChevronRight, Download, EllipsisVertical, RefreshCw, Trash2 } from 'lucide-vue-next'
import type { ImageListFn, ImageListParams, ImageListResponse } from '@/lib/api'
import type { ImageKind } from '@/lib/cacheKey'
import { ADMIN_STATS_KEY, useAdminStats } from '@/lib/useAdminStats'
import PageHeader from '@/components/PageHeader.vue'
import RefreshButton from '@/components/RefreshButton.vue'
import { Button } from '@/components/ui/button'
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuTrigger,
} from '@/components/ui/dropdown-menu'
import BulkBar from '@/components/images/BulkBar.vue'
import BulkPurgeDialog from '@/components/images/BulkPurgeDialog.vue'
import ClearAllDialog from '@/components/images/ClearAllDialog.vue'
import FetchDialog from '@/components/images/FetchDialog.vue'
import ImageGrid from '@/components/images/ImageGrid.vue'
import ImageTable from '@/components/images/ImageTable.vue'
import ImageToolbar from '@/components/images/ImageToolbar.vue'
import ListNotice from '@/components/images/ListNotice.vue'
import ListSkeleton from '@/components/images/ListSkeleton.vue'
import PreviewDialog, { type PreviewTarget } from '@/components/images/PreviewDialog.vue'
import PurgeDialog from '@/components/images/PurgeDialog.vue'
import RefetchDialog from '@/components/images/RefetchDialog.vue'
import { KINDS, kindTotal, listKey } from '@/components/images/kinds'
import type { DeleteFn, FetchFn, Title } from '@/components/images/operations'
import { toRow, type ImageRow } from '@/components/images/rows'
import { PAGE_SIZE, useImageListState } from '@/components/images/useImageListState'
import { useMenuAction } from '@/components/images/useMenuAction'
import { focusPageHeading } from '@/components/images/useReturnFocus'
import { useSelection } from '@/components/images/useSelection'

const props = defineProps<{
  kind: ImageKind
  listFn: ImageListFn
  imageFn: (key: string) => Promise<Response>
  thumbFn: (key: string) => Promise<Response>
  renderFn: (key: string) => Promise<Response>
  fetchFn: FetchFn
  deleteFn: DeleteFn
  clearAllFn: () => Promise<Response>
}>()

const info = KINDS[props.kind]
const { state, params, update, setSearch, clearFilters, filterCount, isFiltered } = useImageListState(props.kind)

const { data, dataUpdatedAt, isPending, isFetching, isError, isPlaceholderData, refetch } = useQuery<ImageListResponse>({
  queryKey: computed(() => [...listKey(props.kind), params.value]),
  queryFn: async ({ queryKey }) => {
    const res = await props.listFn(queryKey[2] as ImageListParams)
    if (!res.ok) throw new Error(`Failed to fetch ${info.plural}`)
    return res.json()
  },
  // Rows of the last page stay up until the next ones are in.
  placeholderData: keepPreviousData,
})

const rows = computed(() => data.value?.items.map((item) => toRow(props.kind, item)) ?? [])

// A purged or refetched row takes the focus inside it along when it goes.
const list = useTemplateRef('list')
watch(rows, async () => {
  if (!list.value?.contains(document.activeElement)) return
  await nextTick()
  if (!document.activeElement || document.activeElement === document.body) focusPageHeading()
})
const totalPages = computed(() => Math.max(1, Math.ceil((data.value?.total ?? 0) / PAGE_SIZE)))

// The page can stop existing, e.g. after purging everything on the last one.
watch([data, isPlaceholderData], () => {
  if (data.value && !isPlaceholderData.value && state.value.page > totalPages.value) {
    update({ page: totalPages.value }, { replace: true })
  }
})

const toolbar = useTemplateRef('toolbar')
function resetFilters() {
  toolbar.value?.resetSearch()
  clearFilters()
}

const { data: stats } = useAdminStats()
const queryClient = useQueryClient()
function refresh() {
  void refetch()
  void queryClient.invalidateQueries({ queryKey: ADMIN_STATS_KEY })
}
/** Everything cached of this kind, regardless of filters. */
const cachedTotal = computed(() =>
  isFiltered.value || isPlaceholderData.value || !data.value ? kindTotal(stats.value, props.kind) : data.value.total,
)
const range = computed(() => {
  if (!data.value) return ''
  const first = (data.value.page - 1) * PAGE_SIZE + 1
  return `${first.toLocaleString()} to ${(first + rows.value.length - 1).toLocaleString()} of ${data.value.total.toLocaleString()}`
})

const { keys, selected, allState, clear, toggle, toggleAll, retain } = useSelection(rows, () => JSON.stringify(params.value))

/** Outcome of the last purge, refetch or clear. Survives a change of page: these can cause one. */
const message = ref('')
watch(() => JSON.stringify({ ...params.value, page: 1 }), () => (message.value = ''))

const previewOpen = ref(false)
const previewTarget = shallowRef<PreviewTarget | null>(null)
function openPreview(target: PreviewTarget) {
  previewTarget.value = target
  previewOpen.value = true
}

const { choose, onClosed } = useMenuAction()

const fetchOpen = ref(false)
const clearAllOpen = ref(false)

const purgeOpen = ref(false)
const purgeRow = shallowRef<ImageRow | null>(null)
function openPurge(row: ImageRow) {
  message.value = ''
  purgeRow.value = row
  purgeOpen.value = true
}

// Dialogs work on a copy: the selection may change under them when rows refresh.
const bulkRows = shallowRef<ImageRow[]>([])
const bulkPurgeOpen = ref(false)
const refetchOpen = ref(false)
const refetchingSelection = ref(false)
function openBulkPurge() {
  message.value = ''
  bulkRows.value = selected.value
  bulkPurgeOpen.value = true
}
function openRefetch(targets: ImageRow[], fromSelection = false) {
  message.value = ''
  refetchingSelection.value = fromSelection
  bulkRows.value = targets
  refetchOpen.value = true
}
function onBulkDone(text: string) {
  message.value = text
  clear()
}
function onRefetched(text: string) {
  if (refetchingSelection.value) onBulkDone(text)
  else message.value = text
}
function onRefetchIncomplete(titles: Title[]) {
  if (!refetchingSelection.value) return
  retain((row) => titles.some((title) => title.idType === row.idType && title.titleId === row.titleId))
}
function onCleared(text: string) {
  message.value = text
  update({ page: 1 }, { replace: true })
}
function openClearAll() {
  message.value = ''
  clearAllOpen.value = true
}
</script>

<template>
  <!-- Fills the page so the footer sits at the bottom of short lists; -mb-8 cancels the layout's bottom padding. -->
  <div class="-mb-8 flex flex-1 flex-col">
    <PageHeader :title="info.title">
      <template v-if="cachedTotal !== undefined" #detail>
        <span data-testid="cached-total">{{ cachedTotal.toLocaleString() }} cached</span>
      </template>
      <template #actions>
        <Button variant="destructive-outline" class="max-md:hidden" @click="openClearAll">
          <Trash2 />
          Clear {{ info.plural }}
        </Button>
        <div class="contents max-md:hidden">
          <RefreshButton :fetching="isFetching" @refresh="refresh" />
        </div>
        <Button :aria-label="`Fetch ${kind}`" @click="fetchOpen = true">
          <Download />
          <span>Fetch<span class="max-md:hidden">&nbsp;{{ kind }}</span></span>
        </Button>
        <DropdownMenu :modal="false">
          <DropdownMenuTrigger as-child>
            <Button variant="ghost" size="icon" class="-mr-2.5 md:hidden" aria-label="More actions">
              <EllipsisVertical />
            </Button>
          </DropdownMenuTrigger>
          <DropdownMenuContent @close-auto-focus="onClosed">
            <DropdownMenuItem :disabled="isFetching" @select="refresh"><RefreshCw />Refresh</DropdownMenuItem>
            <DropdownMenuItem variant="destructive" @select="choose(openClearAll)"><Trash2 />Clear {{ info.plural }}</DropdownMenuItem>
          </DropdownMenuContent>
        </DropdownMenu>
      </template>
    </PageHeader>

    <ImageToolbar
      ref="toolbar"
      :kind="kind"
      :state="state"
      :filter-count="filterCount"
      :is-filtered="isFiltered"
      @search="setSearch"
      @change="(patch) => update(patch)"
      @clear="resetFilters"
    />

    <p role="status" class="text-sm text-muted-foreground" :class="message && 'pb-3'" data-testid="list-message">{{ message }}</p>

    <BulkBar
      v-if="selected.length"
      :count="selected.length"
      @clear="clear"
      @refetch="openRefetch(selected, true)"
      @purge="openBulkPurge"
    />

    <div v-if="isError && data" role="alert" class="mb-3 flex items-center gap-3 rounded-md border border-destructive/40 px-3.5 py-1.5 text-sm">
      <span>Could not refresh {{ info.plural }}. These rows may be out of date.</span>
      <Button variant="outline" size="sm" class="ml-auto" @click="refetch()">Try again</Button>
    </div>

    <ListSkeleton v-if="isPending" :kind="kind" :view="state.view" />
    <ListNotice v-else-if="!data" role="alert" :title="`Could not load ${info.plural}.`">
      Check that the server is running, then try again.
      <template #actions><Button variant="outline" :disabled="isFetching" @click="refetch()">Try again</Button></template>
    </ListNotice>
    <ListNotice v-else-if="!rows.length && isFiltered" :title="`No ${info.plural} match these filters.`">
      <template #actions><Button variant="outline" @click="resetFilters">Clear filters</Button></template>
    </ListNotice>
    <ListNotice v-else-if="!rows.length && !data.total" :title="`No ${info.plural} cached yet.`">
      They appear here once they have been requested. You can also fetch one by its ID.
    </ListNotice>
    <!-- The scroll margin keeps a control reached with Tab clear of the sticky bars. -->
    <div
      v-else
      ref="list"
      :aria-busy="isPlaceholderData"
      class="transition-opacity [&_button]:scroll-my-20"
      :class="isPlaceholderData && 'opacity-60'"
      data-testid="image-rows"
    >
      <ImageGrid
        v-if="state.view === 'grid'"
        :class="{ 'md:pt-3.5': selected.length }"
        :kind="kind"
        :rows="rows"
        :selected-keys="keys"
        :thumb-fn="thumbFn"
        :image-fn="imageFn"
        :render-fn="renderFn"
        :listed-at="dataUpdatedAt"
        @toggle="toggle"
        @view="openPreview"
        @refetch="(row) => openRefetch([row])"
        @purge="openPurge"
      />
      <ImageTable
        v-else
        :kind="kind"
        :rows="rows"
        :selected-keys="keys"
        :all-state="allState"
        :sort="state.sort"
        :order="state.order"
        :thumb-fn="thumbFn"
        :image-fn="imageFn"
        :render-fn="renderFn"
        :listed-at="dataUpdatedAt"
        @toggle="toggle"
        @toggle-all="toggleAll"
        @sort="(sort, order) => update({ sort, order })"
        @view="openPreview"
        @refetch="(row) => openRefetch([row])"
        @purge="openPurge"
      />
    </div>

    <nav
      v-if="rows.length"
      aria-label="Pagination"
      class="bleed-x page-x sticky bottom-0 mt-auto flex h-16 shrink-0 items-center gap-2.5 bg-background text-sm text-muted-foreground tabular-nums max-md:border-t"
      :class="{ 'max-md:hidden': selected.length }"
    >
      <!-- Phones: on two lines and without the noun, so that millions fit. -->
      <div class="flex min-w-0 flex-1 md:items-center md:justify-between md:gap-2.5 max-md:flex-col">
        <p class="truncate" aria-live="polite">{{ range }}<span class="max-md:hidden">{{ ` ${data?.total === 1 ? kind : info.plural}` }}</span></p>
        <span class="whitespace-nowrap">Page {{ state.page.toLocaleString() }} of {{ totalPages.toLocaleString() }}</span>
      </div>
      <Button
        variant="outline"
        size="icon-sm"
        class="text-foreground"
        aria-label="Previous page"
        :disabled="state.page <= 1"
        @click="update({ page: state.page - 1 })"
      >
        <ChevronLeft />
      </Button>
      <Button
        variant="outline"
        size="icon-sm"
        class="text-foreground"
        aria-label="Next page"
        :disabled="state.page >= totalPages"
        @click="update({ page: state.page + 1 })"
      >
        <ChevronRight />
      </Button>
    </nav>

    <PreviewDialog v-model:open="previewOpen" :kind="kind" :target="previewTarget" :image-fn="imageFn" :render-fn="renderFn" />
    <FetchDialog v-model:open="fetchOpen" :kind="kind" :fetch-fn="fetchFn" @fetched="openPreview" />
    <ClearAllDialog
      v-model:open="clearAllOpen"
      :kind="kind"
      :total="cachedTotal"
      :filtered="isFiltered"
      :rows="rows"
      :clear-all-fn="clearAllFn"
      @cleared="onCleared"
    />
    <PurgeDialog v-model:open="purgeOpen" :kind="kind" :row="purgeRow" :delete-fn="deleteFn" @purged="(m) => (message = m)" />
    <BulkPurgeDialog v-model:open="bulkPurgeOpen" :kind="kind" :rows="bulkRows" :delete-fn="deleteFn" @purged="onBulkDone" />
    <RefetchDialog
      v-model:open="refetchOpen"
      :kind="kind"
      :rows="bulkRows"
      :delete-fn="deleteFn"
      :fetch-fn="fetchFn"
      @refetched="onRefetched"
      @incomplete="onRefetchIncomplete"
    />
  </div>
</template>
