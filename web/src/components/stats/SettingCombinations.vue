<script setup lang="ts">
import { computed, ref } from 'vue'
import { Label } from '@/components/ui/label'
import { Select, SelectContent, SelectItem, SelectTrigger, SelectValue } from '@/components/ui/select'
import type { SettingChoice, SettingPair, SettingPairs } from '@/lib/api'
import BarList, { type BarItem } from './BarList.vue'
import { percent } from './format'
import { choiceLabel } from './settings'

/** Which values are chosen together: overall, and with one that can be picked. */
const props = defineProps<{ stats: SettingPairs }>()

const id = ({ setting, value }: SettingChoice) => `${setting}=${value ?? ''}`
/** Compared to two choices that have nothing to do with each other. */
const times = ({ requests, expected }: SettingPair) => {
  const ratio = requests / expected
  if (ratio < 0.05) return '<0.1×'
  return `${ratio.toLocaleString(undefined, { maximumFractionDigits: ratio < 10 ? 1 : 0 })}×`
}
const toItem = (pair: SettingPair): BarItem => ({
  key: `${id(pair.a)}&${id(pair.b)}`,
  label: `${choiceLabel(pair.a)} + ${choiceLabel(pair.b)}`,
  value: pair.requests,
  detail: times(pair),
})

const common = computed(() => props.stats.value_pairs.slice(0, 25).map(toItem))

/** A few requests can go together by chance. */
const enough = computed(() => Math.max(20, props.stats.requests_with_choice / 100))
const linked = computed(() =>
  props.stats.value_pairs
    .filter((pair) => pair.requests >= enough.value && pair.requests >= pair.expected * 1.5)
    .sort((a, b) => b.requests / b.expected - a.requests / a.expected)
    .slice(0, 25)
    .map((pair) => ({ ...toItem(pair), value: pair.requests / pair.expected, text: times(pair), detail: pair.requests.toLocaleString() })),
)

const options = computed(() => props.stats.values.map((choice) => ({ ...choice, id: id(choice), label: choiceLabel(choice) })))
const wanted = ref('')
/** Falls back to the most used one, also when a new range doesn't have the choice. */
const picked = computed(() => options.value.find((option) => option.id === wanted.value) ?? options.value[0])
const partners = computed<BarItem[]>(() => {
  const own = picked.value
  if (!own) return []
  return props.stats.value_pairs.flatMap((pair) => {
    const isA = id(pair.a) === own.id
    if (!isA && id(pair.b) !== own.id) return []
    const other = isA ? pair.b : pair.a
    const text = `${percent(pair.requests, isA ? pair.a_requests : pair.b_requests)} · ${times(pair)}`
    return [{ key: id(other), label: choiceLabel(other), value: pair.requests, detail: text }]
  })
})
</script>

<template>
  <div class="grid gap-x-10 gap-y-7 lg:grid-cols-2 xl:grid-cols-3">
    <BarList
      title="Most common pairs"
      note="Requests with both, and how that compares to chance. 1× means unrelated. Clients that change one setting often change others, so a little above is normal."
      :items="common"
      :limit="8"
      top-list
      empty-text="No pairs of values in this period. Edge insets are not included."
    />
    <BarList
      title="Strongest links"
      :note="`Chosen together at least 1.5× as often as by chance, in ${Math.ceil(enough).toLocaleString()} requests or more`"
      :items="linked"
      :limit="8"
      top-list
      empty-text="No two choices stand out in this period."
    />
    <div v-if="picked" class="lg:max-xl:col-span-2" data-testid="partners">
      <BarList
        title="Chosen together with"
        :note="`Share of the ${picked.requests.toLocaleString()} requests with this choice (only image types that have both settings), and compared to chance`"
        :items="partners"
        :limit="8"
        :max="picked.requests"
        top-list
        empty-text="No other changed values with this one. Edge insets are not included."
      >
        <Label for="picked-choice" class="sr-only">Choice to compare</Label>
        <Select :model-value="picked.id" @update:model-value="(value) => (wanted = String(value))">
          <SelectTrigger id="picked-choice" class="mb-3.5 w-full"><SelectValue>{{ picked.label }}</SelectValue></SelectTrigger>
          <SelectContent>
            <SelectItem v-for="option in options" :key="option.id" :value="option.id">{{ option.label }}</SelectItem>
          </SelectContent>
        </Select>
      </BarList>
    </div>
  </div>
</template>
