<script setup lang="ts">
import { computed } from 'vue'
import type { SettingUsage } from '@/lib/api'
import BarList from './BarList.vue'
import { percent } from './format'
import { describeSettings } from './settings'

/** Which settings requests have in their URL, most used first. */
const props = defineProps<{
  settings: Record<string, SettingUsage>
  /** Show no more than this many. */
  top?: number
}>()

const items = computed(() =>
  describeSettings(props.settings)
    .filter(({ usage }) => usage.from_url)
    .map(({ key, name, usage }) => ({
      key,
      label: name,
      value: usage.from_url,
      detail: percent(usage.from_url, usage.requests),
    }))
    .sort((a, b) => b.value - a.value)
    .slice(0, props.top),
)
</script>

<template>
  <BarList
    title="Settings set in the URL"
    note="Requests with the query parameter, and their share of requests that the setting applies to"
    :items="items"
    empty-text="No request set any in this period."
  />
</template>
