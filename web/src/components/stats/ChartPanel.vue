<script setup lang="ts">
import { computed, ref, useId, useTemplateRef, watch } from 'vue'
import { useElementSize } from '@vueuse/core'
import { barLength, pointTotal, type ChartPoint, type ChartSeries } from './chart'
import StackedColumns from './StackedColumns.vue'
import StackedRows from './StackedRows.vue'
import StatsPanel from './StatsPanel.vue'

/**
 * A stacked bar chart with its legend, tooltip and table. Pointers and the
 * arrow keys pick a bar; the tooltip then lists all of its values.
 */
const props = defineProps<{
  title: string
  note?: string
  series: ChartSeries[]
  points: ChartPoint[]
  /** What a point is, e.g. "Day". Heads the first column of the table. */
  pointName: string
  /** Shown in place of the chart when all values are zero. */
  emptyText: string
  /** Bars run to the right, each with its name and total. For a handful of points. */
  horizontal?: boolean
  /** Text after the total of a horizontal bar. */
  rowDetails?: string[]
  /** Scale up to at least this, for charts that are read side by side. */
  max?: number
  /** Text of a value, for units. The axis also passes its largest value. */
  format?: (value: number, max?: number) => string
}>()

const text = (value: number) => (props.format ? props.format(value) : value.toLocaleString())

const plotId = useId()
const asTable = ref(false)
const plot = useTemplateRef<HTMLElement>('plot')
const { width } = useElementSize(plot)

const empty = computed(() => props.points.every((point) => !barLength(point)))

const active = ref<number | null>(null)
/** Where the active bar is, in pixels from the plot's top left corner. */
const anchor = ref({ x: 0, y: 0 })
/** The arrow keys are in use, so screen readers need to hear the values. */
const byKeyboard = ref(false)
const point = computed(() => (active.value === null ? undefined : props.points[active.value]))
watch(() => props.points, () => (active.value = null))

const readout = computed(() => {
  if (!point.value || !byKeyboard.value) return ''
  const { title, values } = point.value
  const list = props.series.map((s, i) => `${s.label} ${text(values[i]!)}`)
  if (list.length > 1) list.unshift(`Total ${text(pointTotal(point.value, props.series))}`)
  return `${title}: ${list.join(', ')}`
})

function pick(index: number | null) {
  byKeyboard.value = false
  active.value = index
}

/** Lifting a finger counts as leaving too. A tapped bar stays picked until the next tap elsewhere. */
function onPointerLeave(event: PointerEvent) {
  if (event.pointerType !== 'touch') pick(null)
}

function onKeydown(event: KeyboardEvent) {
  if (event.ctrlKey || event.metaKey || event.altKey) return
  if (event.key === 'Escape') {
    active.value = null
    return
  }
  const last = props.points.length - 1
  const from = active.value
  const next = {
    ArrowRight: from === null ? 0 : Math.min(last, from + 1),
    ArrowDown: from === null ? 0 : Math.min(last, from + 1),
    ArrowLeft: from === null ? last : Math.max(0, from - 1),
    ArrowUp: from === null ? last : Math.max(0, from - 1),
    Home: 0,
    End: last,
  }[event.key]
  if (next === undefined) return
  event.preventDefault()
  byKeyboard.value = true
  active.value = next
}

/**
 * Beside the bar, on the side with more room. Where that is too narrow, it is
 * moved over the bar to stay within the panel; 100% is the tooltip's own width.
 */
const tooltipStyle = computed(() => {
  const { x, y } = anchor.value
  if (props.horizontal) return { top: `${y}px`, left: `${x}px` }
  const toLeft = x > width.value / 2
  const left = toLeft ? x - 14 : x + 14
  return {
    top: `${y}px`,
    left: `${left}px`,
    transform: toLeft ? `translateX(max(-100%, ${-left}px))` : `translateX(min(0px, ${width.value - left}px - 100%))`,
  }
})
</script>

<template>
  <StatsPanel :title="title" :note="note">
    <template v-if="!empty" #actions>
      <button
        type="button"
        class="relative text-sm font-[550] text-primary hover:underline after:absolute after:-inset-x-2 after:-inset-y-3"
        :aria-label="`Show ${title.charAt(0).toLowerCase()}${title.slice(1)} as a ${asTable ? 'chart' : 'table'}`"
        @click="asTable = !asTable"
      >{{ asTable ? 'Chart' : 'Table' }}</button>
    </template>

    <p v-if="empty" class="py-2 text-sm text-muted-foreground">{{ emptyText }}</p>

    <!-- Scrolls inside, so it can be reached with the keyboard. -->
    <div v-else-if="asTable" tabindex="0" role="region" :aria-label="title" class="max-h-80 overflow-auto">
      <table class="w-full text-sm tabular-nums">
        <thead>
          <tr class="text-muted-foreground">
            <th scope="col" class="sticky top-0 bg-background py-1.5 pr-3 text-left font-medium">{{ pointName }}</th>
            <th v-if="series.length > 1" scope="col" class="sticky top-0 bg-background py-1.5 pl-3 text-right font-medium">Total</th>
            <th v-for="s in series" :key="s.label" scope="col" class="sticky top-0 bg-background py-1.5 pl-3 text-right font-medium">{{ s.label }}</th>
          </tr>
        </thead>
        <tbody>
          <tr v-for="p in points" :key="p.title" class="border-t">
            <th scope="row" class="py-1.5 pr-3 text-left font-normal whitespace-nowrap">{{ p.title }}</th>
            <td v-if="series.length > 1" class="py-1.5 pl-3 text-right font-[550]">{{ text(pointTotal(p, series)) }}</td>
            <td v-for="(value, i) in p.values" :key="i" class="py-1.5 pl-3 text-right">{{ text(value) }}</td>
          </tr>
        </tbody>
      </table>
    </div>

    <template v-else>
      <ul v-if="series.length > 1" class="mb-3 flex flex-wrap gap-x-4 gap-y-1 text-sm text-muted-foreground" aria-label="Legend">
        <li v-for="s in series" :key="s.label" class="flex items-center gap-1.5">
          <span class="size-2.5 rounded-[2px] forced-color-adjust-none" :style="{ background: s.color }" aria-hidden="true" />
          {{ s.label }}
        </li>
      </ul>
      <div
        ref="plot"
        tabindex="0"
        role="group"
        aria-roledescription="chart"
        :aria-label="title"
        :aria-describedby="plotId"
        class="relative touch-pan-y rounded-sm"
        data-testid="plot"
        @keydown="onKeydown"
        @pointerleave="onPointerLeave"
        @blur="pick(null)"
      >
        <component
          :is="horizontal ? StackedRows : StackedColumns"
          :points="points"
          :series="series"
          :active="active"
          :width="width"
          :max="max"
          :format="format"
          :details="rowDetails"
          aria-hidden="true"
          @pick="pick"
          @anchor="(at: { x: number; y: number }) => (anchor = at)"
        />
        <p :id="plotId" class="sr-only">Use the arrow keys to read the bars one by one, or the table button to list them all.</p>
        <p class="sr-only" aria-live="polite">{{ readout }}</p>
        <div
          v-if="point"
          class="pointer-events-none absolute z-20 w-max max-w-60 rounded-md border bg-popover px-3 py-2 text-sm text-popover-foreground shadow-md"
          :style="tooltipStyle"
          aria-hidden="true"
          data-testid="chart-tooltip"
        >
          <p class="text-muted-foreground">{{ point.title }}</p>
          <dl class="grid grid-cols-[auto_1fr] gap-x-2.5 tabular-nums">
            <template v-if="series.length > 1">
              <dd class="text-right font-[650]">{{ text(pointTotal(point, series)) }}</dd>
              <dt>Total</dt>
            </template>
            <template v-for="(s, i) in series" :key="s.label">
              <dd class="text-right font-[650]">{{ text(point.values[i]!) }}</dd>
              <dt class="flex items-center gap-1.5 text-muted-foreground">
                <span v-if="series.length > 1" class="h-0.5 w-2.5 forced-color-adjust-none" :style="{ background: s.color }" />
                {{ s.label }}
              </dt>
            </template>
          </dl>
        </div>
      </div>
    </template>
  </StatsPanel>
</template>
