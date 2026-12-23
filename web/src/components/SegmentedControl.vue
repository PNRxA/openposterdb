<script setup lang="ts" generic="T extends string">
import { computed, ref, useAttrs, type Component } from 'vue'

export interface SegmentedOption<V extends string = string> {
  value: V
  label: string
  icon?: Component
  /** Accessible name when the label is an abbreviation, e.g. "Extra small" for "XS". */
  ariaLabel?: string
  disabled?: boolean
}

const props = defineProps<{
  options: readonly SegmentedOption<T>[]
  disabled?: boolean
  /** `true` stretches at every width, `'touch'` only below 1024px. */
  fullWidth?: boolean | 'touch'
  /** Show icons alone below 768px; the label stays as the accessible name. */
  compact?: boolean
}>()

const model = defineModel<T>()

const attrs = useAttrs()
const testId = computed(() => attrs['data-testid'] as string | undefined)

const root = ref<HTMLElement>()
const enabled = computed(() => (props.disabled ? [] : props.options.filter((o) => !o.disabled)))
// Only one option is in the tab order; without a known value that is the first.
const tabStop = computed(
  () => (enabled.value.find((o) => o.value === model.value) ?? enabled.value[0])?.value,
)

// Not reka-ui's RadioGroup: it drops the selection when the arrow key is
// released before its deferred click, leaving only the focus moved.
function onKeydown(event: KeyboardEvent) {
  const step = { ArrowRight: 1, ArrowDown: 1, ArrowLeft: -1, ArrowUp: -1 }[event.key]
  const list = enabled.value
  if (!step || !list.length || event.ctrlKey || event.metaKey || event.altKey) return
  event.preventDefault()
  const from = list.findIndex((o) => o.value === tabStop.value)
  const next = list[(from + step + list.length) % list.length]!
  model.value = next.value
  root.value?.querySelectorAll<HTMLElement>('[role="radio"]')[props.options.indexOf(next)]?.focus()
}
</script>

<template>
  <!-- Attributes fall through: pass aria-label or aria-labelledby to name the group. -->
  <div
    ref="root"
    role="radiogroup"
    :aria-disabled="disabled || undefined"
    data-slot="segmented-control"
    class="h-11 rounded-md border border-input bg-background aria-disabled:opacity-50 lg:h-8.5"
    :class="fullWidth === 'touch' ? 'flex lg:inline-flex' : fullWidth ? 'flex' : 'inline-flex'"
    @keydown="onKeydown"
  >
    <!-- The selected item's ring sits over the border, hence the -1px margins. -->
    <button
      v-for="option in options"
      :key="option.value"
      type="button"
      role="radio"
      :aria-checked="model === option.value"
      :tabindex="tabStop === option.value ? 0 : -1"
      :disabled="disabled || option.disabled"
      :aria-label="option.ariaLabel ?? option.label"
      :data-testid="testId && `${testId}-${option.value}`"
      class="relative -my-px flex min-w-0 flex-auto max-lg:min-w-11 items-center justify-center gap-1.75 border-l border-border px-2 text-sm font-medium whitespace-nowrap text-muted-foreground transition-colors first:-ml-px first:border-transparent last:-mr-px hover:text-foreground focus-visible:z-20 disabled:cursor-not-allowed aria-checked:z-10 aria-checked:rounded-md aria-checked:border-transparent aria-checked:bg-tint aria-checked:font-[650] aria-checked:text-primary aria-checked:shadow-[inset_0_0_0_1.5px_var(--primary)] sm:px-3 [[aria-checked=true]+&]:border-transparent"
      @click="model = option.value"
    >
      <component :is="option.icon" v-if="option.icon" class="size-4.25 shrink-0" aria-hidden="true" />
      <!-- The hidden bold copy keeps the width steady when the selection moves. -->
      <span
        :data-label="option.label"
        class="grid justify-items-center after:invisible after:h-0 after:overflow-hidden after:font-[650] after:content-[attr(data-label)]/['']"
        :class="compact && option.icon && 'max-md:hidden'"
      >{{ option.label }}</span>
    </button>
  </div>
</template>
