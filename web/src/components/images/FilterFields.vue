<script setup lang="ts">
import { computed } from 'vue'
import { Label } from '@/components/ui/label'
import { Select, SelectContent, SelectItem, SelectTrigger, SelectValue } from '@/components/ui/select'
import { IMAGE_SIZE_LABELS, type ImageKind } from '@/lib/cacheKey'
import { sizesFor } from './kinds'
import {
  ID_TYPES,
  UPDATED_WITHIN,
  type IdType,
  type ImageListState,
  type SortField,
  type SortOrder,
  type UpdatedWithin,
} from './useImageListState'

const props = defineProps<{
  kind: ImageKind
  state: ImageListState
  /** Full-width fields with a label above, for the filter dialog. */
  stacked?: boolean
}>()
const emit = defineEmits<{ change: [patch: Partial<ImageListState>] }>()

const ID_TYPE_LABELS: Record<IdType, string> = { imdb: 'IMDb', tmdb: 'TMDb', tvdb: 'TVDB' }
const UPDATED_LABELS: Record<UpdatedWithin, string> = {
  1: 'Last 24 hours',
  7: 'Last 7 days',
  30: 'Last 30 days',
  90: 'Last 90 days',
}
const SORT_OPTIONS = [
  { value: 'updated:desc', label: 'Last updated' },
  { value: 'updated:asc', label: 'First updated' },
  { value: 'created:desc', label: 'Last created' },
  { value: 'created:asc', label: 'First created' },
  { value: 'release_date:desc', label: 'Latest release' },
  { value: 'release_date:asc', label: 'Earliest release' },
]

const fields = computed(() => [
  {
    id: 'id-type',
    label: 'ID type',
    value: props.state.idType ?? 'all',
    options: [
      { value: 'all', label: 'All' },
      ...ID_TYPES.map((value) => ({ value: value as string, label: ID_TYPE_LABELS[value] })),
    ],
    patch: (v: string) => ({ idType: v === 'all' ? null : (v as IdType) }),
  },
  {
    id: 'size',
    label: 'Size',
    value: props.state.size ?? 'all',
    options: [
      { value: 'all', label: 'All' },
      ...sizesFor(props.kind).map((value) => ({ value: value as string, label: IMAGE_SIZE_LABELS[value] })),
    ],
    patch: (v: string) => ({ size: v === 'all' ? null : (v as ImageListState['size']) }),
  },
  {
    id: 'updated',
    label: 'Updated',
    value: String(props.state.updatedWithin ?? 'all'),
    options: [
      { value: 'all', label: 'Any time' },
      ...UPDATED_WITHIN.map((days) => ({ value: String(days), label: UPDATED_LABELS[days] })),
    ],
    patch: (v: string) => ({ updatedWithin: v === 'all' ? null : (Number(v) as UpdatedWithin) }),
  },
  {
    id: 'sort',
    label: 'Sort',
    value: `${props.state.sort}:${props.state.order}`,
    options: SORT_OPTIONS,
    patch: (v: string) => {
      const [sort, order] = v.split(':') as [SortField, SortOrder]
      return { sort, order }
    },
  },
])
</script>

<template>
  <div v-for="field in fields" :key="field.id" :class="stacked && 'grid gap-1.5'">
    <Label v-if="stacked" :for="`filter-${kind}-${field.id}`">{{ field.label }}</Label>
    <Select
      :model-value="field.value"
      @update:model-value="(v) => emit('change', field.patch(String(v)))"
    >
      <SelectTrigger
        :id="stacked ? `filter-${kind}-${field.id}` : undefined"
        :class="stacked && 'w-full'"
        :aria-label="stacked ? undefined : field.label"
        :data-testid="`${stacked ? 'dialog-' : ''}filter-${field.id}`"
      >
        <span v-if="!stacked" class="font-medium text-muted-foreground">{{ field.label }}</span>
        <SelectValue />
      </SelectTrigger>
      <SelectContent>
        <SelectItem v-for="option in field.options" :key="option.value" :value="option.value">
          {{ option.label }}
        </SelectItem>
      </SelectContent>
    </Select>
  </div>
</template>
