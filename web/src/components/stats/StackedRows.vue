<script setup lang="ts">
import { computed, useTemplateRef, watch } from 'vue'
import { barLength, pointTotal, segments, type ChartPoint, type ChartSeries } from './chart'

const props = defineProps<{
  points: ChartPoint[]
  series: ChartSeries[]
  active: number | null
  /** In pixels; 0 while unknown. */
  width: number
  /** Text after each total. */
  details?: string[]
  format?: (value: number) => string
}>()
const emit = defineEmits<{ pick: [index: number]; anchor: [at: { x: number; y: number }] }>()

const scale = computed(() => props.width / Math.max(1, ...props.points.map(barLength)))
const rows = computed(() => props.points.map((point) => segments(point.values, scale.value)))

function totalText(point: ChartPoint) {
  const total = pointTotal(point, props.series)
  return props.format ? props.format(total) : total.toLocaleString()
}

const list = useTemplateRef('list')
watch(
  () => props.active,
  (index) => {
    const row = index === null ? undefined : (list.value?.children[index] as HTMLElement | undefined)
    if (row) emit('anchor', { x: 0, y: row.offsetTop + row.offsetHeight })
  },
)
</script>

<template>
  <ul ref="list">
    <li
      v-for="(point, i) in points"
      :key="point.title"
      class="rounded-sm py-2"
      :class="active === i && 'bg-foreground/6'"
      @pointermove="emit('pick', i)"
      @pointerdown="emit('pick', i)"
    >
      <div class="flex items-baseline gap-3 text-sm">
        <span class="mr-auto">{{ point.label }}</span>
        <span class="font-[550] tabular-nums">{{ totalText(point) }}</span>
        <span v-if="details" class="min-w-24 text-right text-muted-foreground tabular-nums">{{ details[i] }}</span>
      </div>
      <div class="relative mt-1.5 h-2.5">
        <span
          v-for="(segment, s) in rows[i]"
          :key="segment.index"
          class="absolute inset-y-0 forced-color-adjust-none"
          :class="s === rows[i]!.length - 1 && 'rounded-r-[4px]'"
          :style="{ left: `${segment.start}px`, width: `${segment.size}px`, background: series[segment.index]!.color }"
        />
      </div>
    </li>
  </ul>
</template>
