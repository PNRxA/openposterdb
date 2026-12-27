<script setup lang="ts">
import { computed } from 'vue'
import { KINDS } from '@/components/images/kinds'
import type { SettingDefault, SettingUsage } from '@/lib/api'
import BarList from './BarList.vue'
import { percent } from './format'
import { describeSettings } from './settings'

/** How many requests used each value of each setting, and where it came from. */
const props = defineProps<{ settings: Record<string, SettingUsage>; defaults: Record<string, SettingDefault[]> }>()

/** "a, b and c" */
const listed = (list: string[]) => [list.slice(0, -1).join(', '), ...list.slice(-1)].filter(Boolean).join(' and ')
/** "posters and logos" */
const kinds = ({ images }: SettingDefault) => listed(images.map((kind) => KINDS[kind].plural))

function origins({ requests, from_url, from_api_key }: SettingUsage) {
  const parts = [
    from_url && `${percent(from_url, requests)} set in the URL`,
    from_api_key && `${percent(from_api_key, requests)} changed by the API key`,
  ].filter(Boolean)
  return parts.length ? parts.join(', ') : 'Always the default'
}

const lists = computed(() =>
  describeSettings(props.settings).map(({ key, title, images, note, valueLabel, usage }) => {
    const share = (value: number) => percent(value, usage.requests)
    const defaults = props.defaults[key] ?? []
    // Several values are either for different images, or sources that are all excluded.
    const varies = defaults.some(({ images }) => images.length !== defaults[0]!.images.length || images[0] !== defaults[0]!.images[0])
    const named = defaults.map((d) => valueLabel(d.value) + (varies ? ` for ${kinds(d)}` : ''))
    const label = (value: string) => {
      const own = defaults.find((d) => d.value === value)
      return valueLabel(value) + (own ? ` (default${varies ? ` for ${kinds(own)}` : ''})` : '')
    }
    return {
      key,
      title,
      note: [images, named.length && `Default: ${listed(named)}`, origins(usage), note].filter(Boolean).join('. '),
      items: usage.values.map(({ value, requests }) => ({
        key: value,
        label: label(value),
        value: requests,
        detail: share(requests),
      })),
      max: usage.requests,
      otherDetail: share,
      // A request can exclude several sources, so they don't add up.
      topList: key === 'ratings_exclude',
    }
  }),
)
</script>

<template>
  <div class="grid gap-x-10 gap-y-7 md:grid-cols-2 xl:grid-cols-3">
    <BarList
      v-for="{ key, ...list } in lists"
      :key="key"
      v-bind="list"
      :limit="4"
      empty-text="No requests in this period."
    />
  </div>
</template>
