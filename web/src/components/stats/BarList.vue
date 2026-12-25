<script setup lang="ts">
import { computed, ref } from 'vue'
import StatsPanel from './StatsPanel.vue'

export interface BarItem {
  key: string
  label: string
  value: number
  /** Replaces the value's text. */
  text?: string
  /** Muted text after the value, such as a share. */
  detail?: string
}

/** Ranked bars with every value written out, so they need neither tooltip nor table. */
const props = defineProps<{
  title: string
  note?: string
  items: BarItem[]
  emptyText: string
  /** With more items than this, the rest is summed up as "Other" until asked for. */
  limit?: number
  /** Describes the sum of what is folded into "Other". */
  otherDetail?: (value: number) => string
  /** The value of a full bar. Default: the largest one. */
  max?: number
  /** The items are the top of a longer list: leave the rest out instead of adding it up. */
  topList?: boolean
  /** CSS color of the bars. */
  color?: string
  /** For IDs. */
  mono?: boolean
}>()

const expanded = ref(false)
// Folding one single item would save nothing.
const foldable = computed(() => props.limit !== undefined && props.items.length > props.limit + 1)
const rows = computed<BarItem[]>(() => {
  if (!foldable.value || expanded.value) return props.items
  if (props.topList) return props.items.slice(0, props.limit)
  const rest = props.items.slice(props.limit)
  const value = rest.reduce((sum, item) => sum + item.value, 0)
  return [
    ...props.items.slice(0, props.limit),
    { key: ' other', label: `Other (${rest.length})`, value, detail: props.otherDetail?.(value) },
  ]
})
// "Other" can outgrow the first bar.
const full = computed(() => props.max ?? Math.max(1, ...rows.value.map((row) => row.value)))
</script>

<template>
  <StatsPanel :title="title" :note="note">
    <p v-if="!items.length" class="py-2 text-sm text-muted-foreground">{{ emptyText }}</p>
    <ul v-else class="grid grid-cols-[minmax(0,1fr)_auto_auto] gap-x-3 gap-y-2.5">
      <li v-for="row in rows" :key="row.key" class="col-span-full grid grid-cols-subgrid items-baseline gap-y-1 text-sm">
        <span class="wrap-anywhere" :class="mono && 'font-mono'">{{ row.label }}</span>
        <span class="text-right font-[550] tabular-nums" :class="!row.detail && 'col-span-2'">{{ row.text ?? row.value.toLocaleString() }}</span>
        <span v-if="row.detail" class="text-right whitespace-nowrap text-muted-foreground tabular-nums">{{ row.detail }}</span>
        <div class="col-span-full h-1.5" aria-hidden="true">
          <div
            v-if="row.value"
            class="h-full min-w-0.5 rounded-r-[3px] forced-color-adjust-none"
            :class="row.key === ' other' ? 'bg-control' : 'bg-chart-1'"
            :style="{ width: `${(row.value / full) * 100}%`, background: color }"
          />
        </div>
      </li>
    </ul>
    <button
      v-if="foldable"
      type="button"
      class="relative mt-3 text-sm font-[550] text-primary hover:underline after:absolute after:-inset-x-2 after:-inset-y-3"
      :aria-label="`${expanded ? 'Show fewer' : `Show all ${items.length}`}: ${title}`"
      :aria-expanded="expanded"
      @click="expanded = !expanded"
    >{{ expanded ? 'Show fewer' : `Show all ${items.length}` }}</button>
  </StatsPanel>
</template>
