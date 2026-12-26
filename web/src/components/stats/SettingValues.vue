<script setup lang="ts">
import { computed } from 'vue'
import type { SettingUsage } from '@/lib/api'
import BarList from './BarList.vue'
import { percent } from './format'
import { describeSettings } from './settings'

/** How many requests used each value of each setting, and where it came from. */
const props = defineProps<{ settings: Record<string, SettingUsage> }>()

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
    return {
      key,
      title,
      note: [images, origins(usage), note].filter(Boolean).join('. '),
      items: usage.values.map(({ value, requests }) => ({
        key: value,
        label: valueLabel(value),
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
