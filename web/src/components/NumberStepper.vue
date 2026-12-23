<script setup lang="ts">
import { computed, ref, useAttrs, watch } from 'vue'
import { Minus, Plus } from 'lucide-vue-next'

defineOptions({ inheritAttrs: false })

const props = withDefaults(
  defineProps<{
    min?: number
    max?: number
    step?: number
    disabled?: boolean
    /** Names the buttons: "Decrease {label}" / "Increase {label}". */
    label?: string
  }>(),
  { min: 0, max: Number.MAX_SAFE_INTEGER, step: 1, label: 'value' },
)

const model = defineModel<number>()

const attrs = useAttrs()
const testId = computed(() => attrs['data-testid'] as string | undefined)

const known = computed(() => (Number.isFinite(model.value) ? model.value! : null))
const draft = ref(known.value === null ? '' : String(known.value))
watch(known, (v) => {
  // Leave "05" or "" alone while it is being typed.
  if (parse(draft.value) !== v) draft.value = v === null ? '' : String(v)
})

function clamp(n: number) {
  return Math.min(props.max, Math.max(props.min, n))
}

/** Whole numbers only; anything else is null, so NaN can never get out. */
function parse(text: string): number | null {
  return /^\s*-?\d{1,15}\s*$/.test(text) ? Number(text) : null
}

function set(n: number) {
  const next = clamp(n)
  draft.value = String(next)
  if (next !== model.value) model.value = next
}

/** Typing takes effect at once when it is already a valid value. */
function onInput(event: Event) {
  draft.value = (event.target as HTMLInputElement).value
  const n = parse(draft.value)
  if (n !== null && n === clamp(n) && n !== model.value) model.value = n
}

/** Leaving the field clamps what was typed, or puts the last value back. */
function commit() {
  const n = parse(draft.value)
  if (n !== null) set(n)
  else draft.value = known.value === null ? '' : String(known.value)
}

function nudge(direction: 1 | -1) {
  if (props.disabled) return
  const from = parse(draft.value) ?? known.value
  set(from === null ? props.min : from + direction * props.step)
}
</script>

<template>
  <div
    data-slot="number-stepper"
    :data-disabled="disabled || undefined"
    class="inline-flex h-11 shrink-0 items-stretch rounded-md border border-input bg-background data-[disabled]:opacity-50 lg:h-8.5"
    :class="($attrs.class as string)"
  >
    <button
      type="button"
      tabindex="-1"
      class="-my-px grid w-11 place-items-center rounded-l-md text-muted-foreground transition-colors hover:bg-accent hover:text-foreground disabled:pointer-events-none disabled:opacity-40 lg:w-9.5"
      :aria-label="`Decrease ${label}`"
      :disabled="disabled || (known !== null && known <= min)"
      :data-testid="testId && `${testId}-decrease`"
      @click="nudge(-1)"
    >
      <Minus class="size-4" aria-hidden="true" />
    </button>
    <input
      v-bind="{ ...$attrs, class: undefined }"
      :value="draft"
      type="text"
      inputmode="numeric"
      autocomplete="off"
      role="spinbutton"
      :aria-label="($attrs['aria-label'] as string) ?? ($attrs.id || $attrs['aria-labelledby'] ? undefined : label)"
      :aria-valuenow="known ?? undefined"
      :aria-valuemin="min"
      :aria-valuemax="max === Number.MAX_SAFE_INTEGER ? undefined : max"
      :disabled="disabled"
      class="w-11 border-x border-border bg-transparent text-center text-base font-semibold tabular-nums focus-visible:-outline-offset-2 lg:w-10 lg:text-md"
      @input="onInput"
      @blur="commit"
      @keydown.enter="commit"
      @keydown.up.prevent="nudge(1)"
      @keydown.down.prevent="nudge(-1)"
    >
    <button
      type="button"
      tabindex="-1"
      class="-my-px grid w-11 place-items-center rounded-r-md text-muted-foreground transition-colors hover:bg-accent hover:text-foreground disabled:pointer-events-none disabled:opacity-40 lg:w-9.5"
      :aria-label="`Increase ${label}`"
      :disabled="disabled || (known !== null && known >= max)"
      :data-testid="testId && `${testId}-increase`"
      @click="nudge(1)"
    >
      <Plus class="size-4" aria-hidden="true" />
    </button>
  </div>
</template>
