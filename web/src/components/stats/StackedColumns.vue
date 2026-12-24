<script setup lang="ts">
import { computed, watch } from 'vue'
import { pointTotal, segments, type ChartPoint, type ChartSeries } from './chart'
import { axisLabel, axisTicks } from './format'

const props = defineProps<{
  points: ChartPoint[]
  series: ChartSeries[]
  active: number | null
  /** Of the whole chart in pixels; 0 while unknown. */
  width: number
  max?: number
}>()
const emit = defineEmits<{ pick: [index: number]; anchor: [at: { x: number; y: number }] }>()

const HEIGHT = 176
/** Room for the values of the vertical axis. */
const GUTTER = 44
/** Least distance between two labels of the horizontal axis. */
const LABEL_WIDTH = 60

const ticks = computed(() => axisTicks(Math.max(props.max ?? 0, ...props.points.map(pointTotal))))
const top = computed(() => ticks.value[ticks.value.length - 1]!)
const scale = computed(() => HEIGHT / top.value)

const band = computed(() => Math.max(0, props.width - GUTTER) / props.points.length)
const columns = computed(() => props.points.map((point) => segments(point.values, scale.value)))

/** Every nth label, counted from the end: the latest one matters most. */
const labels = computed(() => {
  const count = props.points.length
  const step = Math.max(1, Math.ceil(LABEL_WIDTH / (band.value || LABEL_WIDTH)))
  return props.points.flatMap((point, i) => {
    if ((count - 1 - i) % step) return []
    // Narrow bands leave no room to center the last label under its bar.
    const atEnd = i === count - 1 && band.value < LABEL_WIDTH
    return [{ text: point.label, atEnd, left: `${((i + 0.5) / count) * 100}%` }]
  })
})

watch(
  () => [props.active, props.width],
  () => {
    if (props.active !== null) emit('anchor', { x: GUTTER + (props.active + 0.5) * band.value, y: 0 })
  },
)

function onPointer(event: PointerEvent) {
  const box = (event.currentTarget as HTMLElement).getBoundingClientRect()
  if (!box.width) return
  const index = Math.floor(((event.clientX - box.left) / box.width) * props.points.length)
  emit('pick', Math.min(props.points.length - 1, Math.max(0, index)))
}
</script>

<template>
  <div class="pt-2 text-xs text-muted-foreground tabular-nums">
    <div class="relative" :style="{ height: `${HEIGHT}px` }">
      <div
        v-for="tick in ticks"
        :key="tick"
        class="absolute inset-x-0 flex items-center"
        :style="{ bottom: `${tick * scale}px` }"
      >
        <span class="absolute right-full -mr-9 leading-none">{{ axisLabel(tick, top) }}</span>
        <span class="ml-11 h-px flex-1" :class="tick ? 'bg-border' : 'bg-input'" />
      </div>
      <div
        class="absolute inset-y-0 right-0 flex"
        :style="{ left: `${GUTTER}px` }"
        data-testid="columns"
        @pointermove="onPointer"
        @pointerdown="onPointer"
      >
        <div
          v-for="(column, i) in columns"
          :key="i"
          class="relative flex-1"
          :class="active === i && 'bg-foreground/6'"
        >
          <span
            v-for="(segment, s) in column"
            :key="segment.index"
            class="absolute left-1/2 w-[min(1.5rem,calc(100%-clamp(1px,28%,8px)))] -translate-x-1/2 forced-color-adjust-none"
            :class="s === column.length - 1 && band >= 8 && 'rounded-t-[min(4px,25%)]'"
            :style="{ bottom: `${segment.start}px`, height: `${segment.size}px`, background: series[segment.index]!.color }"
            data-testid="segment"
          />
        </div>
      </div>
    </div>
    <div class="relative mt-1.5 h-5" :style="{ marginLeft: `${GUTTER}px` }">
      <span
        v-for="label in labels"
        :key="label.left"
        class="absolute whitespace-nowrap"
        :class="label.atEnd ? 'right-0' : '-translate-x-1/2'"
        :style="label.atEnd ? undefined : { left: label.left }"
      >{{ label.text }}</span>
    </div>
  </div>
</template>
