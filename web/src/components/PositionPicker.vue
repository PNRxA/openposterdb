<script setup lang="ts">
import { computed, ref, useAttrs } from 'vue'
import { POSITIONS, positionName } from '@/lib/positions'

defineOptions({ inheritAttrs: false })

const props = withDefaults(
  defineProps<{
    disabled?: boolean
    /** Print the chosen position's name beside the pad. */
    showName?: boolean
  }>(),
  { showName: true },
)

const model = defineModel<string>()

const attrs = useAttrs()
const testId = computed(() => attrs['data-testid'] as string | undefined)

const pad = ref<HTMLElement>()
// With no known value, the first cell still has to be reachable by Tab.
const tabStop = computed(() =>
  POSITIONS.some((p) => p.value === model.value) ? model.value : POSITIONS[0].value,
)

const STEPS: Record<string, readonly [row: number, col: number]> = {
  ArrowUp: [-1, 0],
  ArrowDown: [1, 0],
  ArrowLeft: [0, -1],
  ArrowRight: [0, 1],
}

/** Arrow keys move in the direction pressed, jumping over the empty middle cell. */
function onKeydown(event: KeyboardEvent) {
  const step = STEPS[event.key]
  if (!step || props.disabled || event.ctrlKey || event.metaKey || event.altKey) return
  event.preventDefault()
  const from = POSITIONS.find((p) => p.value === tabStop.value)!
  let row: number = from.row
  let col: number = from.col
  for (;;) {
    row += step[0]
    col += step[1]
    if (row < 1 || row > 3 || col < 1 || col > 3) return
    const next = POSITIONS.find((p) => p.row === row && p.col === col)
    if (!next) continue
    model.value = next.value
    pad.value?.querySelector<HTMLElement>(`[data-position="${next.value}"]`)?.focus()
    return
  }
}
</script>

<template>
  <div class="inline-flex items-center gap-3.5" data-slot="position-picker">
    <span
      v-if="showName && model"
      class="text-sm text-muted-foreground"
      aria-hidden="true"
      :data-testid="testId && `${testId}-name`"
    >{{ positionName(model) }}</span>
    <div
      ref="pad"
      v-bind="$attrs"
      role="radiogroup"
      :aria-disabled="disabled || undefined"
      class="grid h-36.5 w-39 shrink-0 grid-cols-3 grid-rows-3 gap-0.5 rounded-md border border-input bg-background p-1 aria-disabled:opacity-50 lg:h-20.5 lg:w-34.5"
      @keydown="onKeydown"
    >
      <button
        v-for="p in POSITIONS"
        :key="p.value"
        type="button"
        role="radio"
        :aria-checked="model === p.value"
        :aria-label="p.name"
        :title="p.name"
        :tabindex="tabStop === p.value ? 0 : -1"
        :disabled="disabled"
        :data-position="p.value"
        :data-testid="testId && `${testId}-${p.value}`"
        :style="{ gridArea: `${p.row} / ${p.col}` }"
        class="group grid place-items-center rounded-sm transition-colors hover:bg-accent disabled:cursor-not-allowed aria-checked:bg-tint aria-checked:shadow-[0_0_0_1.5px_var(--primary)]"
        @click="model = p.value"
      >
        <span class="h-1.25 w-3.5 rounded-[2px] bg-control/70 transition-[width] group-aria-checked:w-5.5 group-aria-checked:bg-primary" />
      </button>
    </div>
  </div>
</template>
