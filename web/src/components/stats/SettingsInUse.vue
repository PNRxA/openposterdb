<script setup lang="ts">
import { computed } from 'vue'
import type { SettingUsage } from '@/lib/api'
import BarList from './BarList.vue'
import { percent } from './format'
import { describeSettings } from './settings'

/** How many requests used each value of each setting, and where it came from. */
const props = defineProps<{
  settings: Record<string, SettingUsage>
  /** When counting began, if that is within the range. */
  since: string
}>()

const described = computed(() => describeSettings(props.settings))

const inUrl = computed(() =>
  described.value
    .filter(({ usage }) => usage.from_url)
    .map(({ key, title, name, usage }) => ({
      key,
      label: name ?? title,
      value: usage.from_url,
      detail: percent(usage.from_url, usage.requests),
    }))
    .sort((a, b) => b.value - a.value),
)

function origins({ requests, from_url, from_api_key }: SettingUsage) {
  const parts = [
    from_url && `${percent(from_url, requests)} set in the URL`,
    from_api_key && `${percent(from_api_key, requests)} by the API key`,
  ].filter(Boolean)
  return parts.length ? parts.join(', ') : 'Always the default'
}

const lists = computed(() =>
  described.value.map(({ key, title, images, valueLabel, usage }) => {
    const share = (value: number) => percent(value, usage.requests)
    return {
      key,
      title,
      note: [images, origins(usage)].filter(Boolean).join('. '),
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
  <section aria-labelledby="settings-heading" data-testid="settings-in-use">
    <h2 id="settings-heading" class="pb-3 text-lg font-bold tracking-[-0.01em]">Settings in use</h2>
    <p class="mb-6 max-w-[75ch] text-sm text-pretty text-muted-foreground">
      <template v-if="since">Settings are counted since {{ since }}. </template>
      Requests with a valid key, by the settings that applied: those in the URL, then the API key's own, then the defaults.
      A setting only counts for the image types it has an effect on.
    </p>
    <p v-if="!lists.length" class="text-sm text-muted-foreground">No requests with a key in this period.</p>
    <div v-else class="grid gap-x-10 gap-y-7 md:grid-cols-2 xl:grid-cols-3">
      <BarList
        class="md:col-span-2 xl:col-span-3"
        title="Settings set in the URL"
        note="Requests with the query parameter, and their share of requests that the setting applies to"
        :items="inUrl"
        :limit="8"
        top-list
        empty-text="No request set any in this period."
      />
      <BarList
        v-for="{ key, ...list } in lists"
        :key="key"
        v-bind="list"
        :limit="4"
        empty-text="No requests in this period."
      />
    </div>
  </section>
</template>
