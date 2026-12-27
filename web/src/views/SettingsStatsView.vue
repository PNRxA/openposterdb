<script setup lang="ts">
import { computed } from 'vue'
import { keepPreviousData, useQuery } from '@tanstack/vue-query'
import { ArrowLeft } from 'lucide-vue-next'
import ListNotice from '@/components/images/ListNotice.vue'
import PageHeader from '@/components/PageHeader.vue'
import RefreshButton from '@/components/RefreshButton.vue'
import SegmentedControl from '@/components/SegmentedControl.vue'
import { Button } from '@/components/ui/button'
import { longDay, percent } from '@/components/stats/format'
import PanelSkeleton from '@/components/stats/PanelSkeleton.vue'
import SettingCombinations from '@/components/stats/SettingCombinations.vue'
import SettingMatrix from '@/components/stats/SettingMatrix.vue'
import SettingsInUrl from '@/components/stats/SettingsInUrl.vue'
import SettingValues from '@/components/stats/SettingValues.vue'
import StaleNotice from '@/components/stats/StaleNotice.vue'
import { neverChanged } from '@/components/stats/settings'
import { lateStart, RANGE_OPTIONS, useUsageStats } from '@/components/stats/useUsageStats'
import { adminApi, type SettingPairs, type UsageRange } from '@/lib/api'
import { useRangeInUrl } from '@/lib/useRangeInUrl'

// Combinations are counted by the day.
const range = useRangeInUrl(['7d', '30d', '90d'])
const options = RANGE_OPTIONS.filter((option) => option.value !== '24h')

const usage = useUsageStats(range)
const pairs = useQuery<SettingPairs>({
  staleTime: 60_000,
  queryKey: computed(() => ['admin', 'setting-pairs', range.value]),
  queryFn: async ({ queryKey }) => {
    const res = await adminApi.getSettingPairs(queryKey[2] as UsageRange)
    if (!res.ok) throw new Error('Failed to fetch setting stats')
    return res.json()
  },
  placeholderData: keepPreviousData,
  // The first counts are about a minute away.
  refetchInterval: (query) => (query.state.data?.requests === 0 ? 30_000 : false),
})
const settings = computed(() => usage.data.value?.settings)
const stats = computed(() => pairs.data.value)

const queries = [usage, pairs]
const pending = computed(() => queries.some((query) => query.isPending.value))
const failed = computed(() => queries.some((query) => query.isError.value))
const fetching = computed(() => queries.some((query) => query.isFetching.value))
const outdated = computed(() => queries.some((query) => query.isPlaceholderData.value))
function refresh() {
  for (const query of queries) void query.refetch()
}

const since = computed(() => {
  const start = usage.data.value && lateStart(usage.data.value, usage.data.value.settings_since)
  return start ? longDay(start) : ''
})
const unused = computed(() => neverChanged(settings.value ?? {}, stats.value?.settings.map((s) => s.setting) ?? []))
</script>

<template>
  <div>
    <PageHeader title="Settings in use">
      <template #actions><RefreshButton :fetching="fetching" @refresh="refresh" /></template>
    </PageHeader>
    <div class="flex flex-wrap items-center gap-x-3 gap-y-2 pb-3">
      <router-link
        :to="{ path: '/admin/stats', query: range === '7d' ? {} : { range } }"
        class="mr-auto flex min-h-8 items-center gap-1.5 text-sm font-[550] text-primary hover:underline"
      ><ArrowLeft class="size-4" aria-hidden="true" />All stats</router-link>
      <SegmentedControl v-model="range" :options="options" aria-label="Time range" data-testid="range" />
    </div>

    <div v-if="pending" class="grid gap-7"><PanelSkeleton :rows="8" /><PanelSkeleton /></div>
    <ListNotice v-else-if="!stats || !settings" role="alert" title="Could not load the settings figures.">
      Check that the server is running, then try again.
      <template #actions><Button variant="outline" :disabled="fetching" @click="refresh">Try again</Button></template>
    </ListNotice>
    <template v-else>
      <StaleNotice v-if="failed" :busy="fetching" @retry="refresh" />
      <ListNotice v-if="!stats.requests" title="No settings counted in this period.">
        Figures appear here within a minute or so of the first image request with a valid key.
      </ListNotice>
      <div v-else :aria-busy="outdated" class="grid grid-cols-1 gap-9 transition-opacity" :class="outdated && 'opacity-60'" data-testid="settings-stats">
        <p class="max-w-[75ch] text-sm text-pretty text-muted-foreground" data-testid="settings-note">
          <template v-if="since">Settings are counted since {{ since }}. </template>
          {{ percent(stats.requests_with_choice, stats.requests) }} of {{ stats.requests.toLocaleString() }} requests with a key
          change at least one setting from the default. The figures count requests, not people: one busy client can outweigh many others.
        </p>
        <section aria-labelledby="url-heading">
          <h2 id="url-heading" class="mb-5 text-lg font-bold tracking-[-0.01em]">URLs</h2>
          <SettingsInUrl :settings="settings" />
        </section>
        <section aria-labelledby="together-heading">
          <h2 id="together-heading" class="text-lg font-bold tracking-[-0.01em]">Combinations</h2>
          <p class="mt-1 mb-5 max-w-[75ch] text-sm text-pretty text-muted-foreground">
            Which settings the same request changes from <router-link to="/admin/settings" class="font-[550] text-primary hover:underline">this server's defaults</router-link>,
            in its URL or with the API key's own settings. Each request was compared with the defaults of its time, so changing them
            doesn't change earlier figures.
          </p>
          <SettingMatrix :stats="stats" class="mb-7" />
          <SettingCombinations :stats="stats" />
          <p v-if="unused.length" class="mt-7 text-sm text-pretty" data-testid="unused">
            <span class="font-[550]">Never changed in this period:</span> {{ unused.join(', ') }}
          </p>
        </section>
        <section aria-labelledby="values-heading">
          <h2 id="values-heading" class="text-lg font-bold tracking-[-0.01em]">Values</h2>
          <p class="mt-1 mb-5 max-w-[75ch] text-sm text-pretty text-muted-foreground">
            What applied to each request: the URL, then the API key's own settings, then the defaults. A setting only counts
            for the image types it has an effect on. The defaults shown are the current ones.
          </p>
          <SettingValues :settings="settings" :defaults="stats.defaults" />
        </section>
      </div>
    </template>
  </div>
</template>
