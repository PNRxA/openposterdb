<script setup lang="ts">
import { computed } from 'vue'
import type { SettingUsage } from '@/lib/api'
import BarList from './BarList.vue'
import { describeSettings } from './settings'

/** Which settings requests have in their URL. The URL builder always adds some, so what counts is a changed value. */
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
      value: usage.url_changed,
      detail: `of ${usage.from_url.toLocaleString()}`,
      inUrl: usage.from_url,
    }))
    .sort((a, b) => b.value - a.value || b.inUrl - a.inUrl)
    .slice(0, props.top),
)
</script>

<template>
  <BarList
    title="Settings set in the URL"
    note="Requests whose URL changes the setting from the default, out of all that have its parameter. The URL builder always adds five of them."
    :items="items"
    empty-text="No request set any in this period."
  />
</template>
