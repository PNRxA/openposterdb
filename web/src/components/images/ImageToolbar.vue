<script setup lang="ts">
import { onScopeDispose, ref, watch } from 'vue'
import { LayoutGrid, List, Search, SlidersHorizontal } from 'lucide-vue-next'
import SegmentedControl from '@/components/SegmentedControl.vue'
import { Button } from '@/components/ui/button'
import { Dialog, DialogContent, DialogDescription, DialogHeader, DialogTitle } from '@/components/ui/dialog'
import { Input } from '@/components/ui/input'
import type { ImageKind } from '@/lib/cacheKey'
import FilterFields from './FilterFields.vue'
import { KINDS } from './kinds'
import { MAX_QUERY_LENGTH, type ImageListState, type ListViewMode } from './useImageListState'
import { useReturnFocus } from './useReturnFocus'

const props = defineProps<{
  kind: ImageKind
  state: ImageListState
  filterCount: number
  isFiltered: boolean
}>()
const emit = defineEmits<{
  search: [q: string]
  change: [patch: Partial<ImageListState>]
  clear: []
}>()

const SEARCH_DELAY = 300
const VIEWS = [
  { value: 'list', label: 'List', icon: List },
  { value: 'grid', label: 'Grid', icon: LayoutGrid },
] as const

const search = ref(props.state.q)
let timer: ReturnType<typeof setTimeout> | undefined

function commit() {
  clearTimeout(timer)
  emit('search', search.value.trim())
}
function onInput(value: string | number) {
  search.value = String(value)
  clearTimeout(timer)
  timer = setTimeout(commit, SEARCH_DELAY)
}
// Back, forward and "Clear filters" change the URL from outside. The input's
// own commits come back trimmed, which must not eat a space being typed.
watch(
  () => props.state.q,
  (q) => {
    if (q !== search.value.trim()) {
      clearTimeout(timer)
      search.value = q
    }
  },
)
onScopeDispose(() => clearTimeout(timer))

/** Drops what was typed, also when it was not searched for yet. */
function resetSearch() {
  clearTimeout(timer)
  search.value = ''
}
defineExpose({ resetSearch })

const filtersOpen = ref(false)
const returnFocus = useReturnFocus(filtersOpen)
</script>

<template>
  <div role="search" class="flex items-center gap-2 pb-3 md:gap-2.5 md:pb-3.5">
    <div class="relative min-w-0 flex-1 xl:mr-auto xl:max-w-75">
      <Search
        class="pointer-events-none absolute top-1/2 left-3 size-4.25 -translate-y-1/2 text-muted-foreground"
        aria-hidden="true"
      />
      <Input
        type="search"
        :model-value="search"
        :maxlength="MAX_QUERY_LENGTH"
        placeholder="Find an ID"
        aria-label="Find an ID"
        autocomplete="off"
        autocapitalize="off"
        spellcheck="false"
        class="pl-9.25"
        data-testid="image-search"
        @update:model-value="onInput"
        @keydown.enter="commit"
      />
    </div>

    <div class="hidden items-center gap-2.5 xl:flex">
      <FilterFields :kind="kind" :state="state" @change="(patch) => emit('change', patch)" />
    </div>
    <Button
      variant="outline"
      class="relative max-md:w-11 max-md:px-0 xl:hidden"
      :aria-label="filterCount ? `Filters, ${filterCount} active` : 'Filters'"
      @click="filtersOpen = true"
    >
      <SlidersHorizontal />
      <span class="max-md:hidden">Filters</span>
      <span
        v-if="filterCount"
        class="grid size-5 place-items-center rounded-full bg-primary text-xs leading-none text-primary-foreground max-md:absolute max-md:-top-1.5 max-md:-right-1.5"
      >{{ filterCount }}</span>
    </Button>

    <SegmentedControl
      :model-value="state.view"
      :options="VIEWS"
      compact
      aria-label="View"
      data-testid="view"
      class="shrink-0 lg:h-9"
      @update:model-value="(view?: ListViewMode) => view && emit('change', { view })"
    />

    <Dialog v-model:open="filtersOpen">
      <DialogContent class="sm:max-w-sm" @close-auto-focus="returnFocus">
        <DialogHeader>
          <DialogTitle>Filters</DialogTitle>
          <DialogDescription class="sr-only">Changes apply to the {{ KINDS[kind].plural }} list right away.</DialogDescription>
        </DialogHeader>
        <div class="grid gap-4">
          <FilterFields stacked :kind="kind" :state="state" @change="(patch) => emit('change', patch)" />
          <div class="flex justify-end gap-2">
            <Button variant="outline" :disabled="!isFiltered" @click="emit('clear')">Clear filters</Button>
            <Button @click="filtersOpen = false">Done</Button>
          </div>
        </div>
      </DialogContent>
    </Dialog>
  </div>
</template>
