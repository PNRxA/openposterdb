<script setup lang="ts">
import { computed } from 'vue'
import { keepPreviousData, useQuery, useQueryClient } from '@tanstack/vue-query'
import SegmentedControl, { type SegmentedOption } from '@/components/SegmentedControl.vue'
import { KINDS } from '@/components/images/kinds'
import ListNotice from '@/components/images/ListNotice.vue'
import { Button } from '@/components/ui/button'
import { adminApi, type UsageRange, type UsageStats } from '@/lib/api'
import type { ImageKind } from '@/lib/cacheKey'
import BarList from './BarList.vue'
import ChartPanel from './ChartPanel.vue'
import FigureRow from './FigureRow.vue'
import PanelSkeleton from './PanelSkeleton.vue'
import SettingsInUse from './SettingsInUse.vue'
import StaleNotice from './StaleNotice.vue'
import { outcomeSeries, outcomeValues, type ChartPoint } from './chart'
import { clock, dayAndClock, hitRate, longDay, percent, shortDay } from './format'
import { serviceLabel } from './labels'
import { wordingFor } from './wording'

const range = defineModel<UsageRange>('range', { required: true })

const RANGES: SegmentedOption<UsageRange>[] = [
  { value: '24h', label: '24h', ariaLabel: 'Last 24 hours' },
  { value: '7d', label: '7d', ariaLabel: 'Last 7 days' },
  { value: '30d', label: '30d', ariaLabel: 'Last 30 days' },
  { value: '90d', label: '90d', ariaLabel: 'Last 90 days' },
]

const { data, isPending, isError, isFetching, isPlaceholderData } = useQuery<UsageStats>({
  // The counts change once a minute, and adding up 90 days can take the server seconds.
  staleTime: 60_000,
  queryKey: computed(() => ['admin', 'usage-stats', range.value]),
  queryFn: async ({ queryKey }) => {
    const res = await adminApi.getUsageStats(queryKey[2] as UsageRange)
    if (!res.ok) throw new Error('Failed to fetch usage stats')
    return res.json()
  },
  // The last range stays up until the next one is in.
  placeholderData: keepPreviousData,
  // The first counts are about a minute away.
  refetchInterval: (query) => (query.state.data?.tracking_since === null ? 30_000 : false),
})

const queryClient = useQueryClient()
/** Asks again at once, and has the other ranges asked for again when they are next shown. */
function refetch() {
  return queryClient.invalidateQueries({ queryKey: ['admin', 'usage-stats'] })
}
defineExpose({ refetch })

const wording = computed(() => wordingFor(data.value))
const series = computed(() => outcomeSeries(wording.value.hits))

const hourly = computed(() => (data.value?.bucket_secs ?? 0) < 86400)

const points = computed<ChartPoint[]>(() => {
  const { buckets = [], bucket_secs = 0 } = data.value ?? {}
  return buckets.map((bucket, i) => {
    const start = new Date(bucket.start * 1000)
    const soFar = i === buckets.length - 1 ? ' (so far)' : ''
    const end = new Date((bucket.start + bucket_secs) * 1000)
    return {
      label: hourly.value ? clock(start) : shortDay(start),
      title: (hourly.value ? `${dayAndClock(start)} to ${clock(end)}` : longDay(start)) + soFar,
      values: outcomeValues(bucket),
    }
  })
})

/** When counting began, if the range begins before that. */
function startWithin(since: number | null | undefined) {
  const { buckets: [first] = [], bucket_secs = 0 } = data.value ?? {}
  if (!since || !first || since < first.start + bucket_secs) return ''
  const start = new Date(since * 1000)
  return hourly.value ? dayAndClock(start) : longDay(start)
}
const countingSince = computed(() => startWithin(data.value?.tracking_since))
const settingsSince = computed(() => startWithin(data.value?.settings_since))

const figures = computed(() => {
  const totals = data.value?.totals
  if (!totals) return ['Requests', 'Hit rate', 'Renders', 'Errors'].map((label) => ({ key: label, label }))
  const n = (value: number) => value.toLocaleString()
  return [
    {
      key: 'requests',
      label: 'Requests',
      value: n(totals.requests),
      detail: totals.redirects ? `${n(totals.redirects)} of them redirects` : undefined,
    },
    { key: 'hit-rate', label: 'Hit rate', value: hitRate(totals), detail: wording.value.hitRateDetail },
    {
      key: 'renders',
      label: 'Renders',
      value: n(totals.renders),
      detail: totals.background_renders ? `Plus ${n(totals.background_renders)} in the background` : undefined,
    },
    {
      key: 'errors',
      label: 'Errors',
      value: n(totals.client_errors + totals.server_errors),
      detail: `${n(totals.client_errors)} client, ${n(totals.server_errors)} server`,
    },
  ]
})

const kinds = computed(() => {
  const byKind = data.value?.by_kind
  if (!byKind) return { points: [], details: [] }
  const list = Object.keys(KINDS) as ImageKind[]
  return {
    points: list.map((kind) => ({
      label: KINDS[kind].title,
      title: KINDS[kind].title,
      values: outcomeValues(byKind[kind]),
    })),
    details: list.map((kind) => `${hitRate(byKind[kind])} ${wording.value.kindHitRate}`),
  }
})

const upstream = computed(
  () =>
    data.value?.upstream.map(({ service, calls, errors }) => ({
      key: service,
      label: serviceLabel(service),
      value: calls,
      detail: errors ? `${errors.toLocaleString()} failed (${percent(errors, calls)})` : 'None failed',
    })) ?? [],
)

/** Not of all requests: those to a `/c/` address, where redirects lead, never have a key. */
const keyedRequests = computed(
  () => data.value?.keyed_requests ?? data.value?.api_keys.reduce((sum, key) => sum + key.requests, 0) ?? 0,
)
const share = (value: number) => percent(value, keyedRequests.value)
const apiKeys = computed(
  () =>
    data.value?.api_keys.map(({ id, name, requests }) => ({
      key: String(id),
      label: name,
      value: requests,
      detail: share(requests),
    })) ?? [],
)
</script>

<template>
  <section aria-labelledby="usage-heading">
    <div class="flex flex-wrap items-center gap-x-3 gap-y-2 pb-3">
      <h2 id="usage-heading" class="mr-auto text-lg font-bold tracking-[-0.01em]">Usage</h2>
      <SegmentedControl v-model="range" :options="RANGES" aria-label="Time range" data-testid="range" />
    </div>

    <template v-if="isPending">
      <FigureRow :figures="figures" pending class="mb-6" />
      <PanelSkeleton />
    </template>
    <ListNotice v-else-if="!data" role="alert" title="Could not load the usage figures.">
      Check that the server is running, then try again.
      <template #actions><Button variant="outline" :disabled="isFetching" @click="refetch()">Try again</Button></template>
    </ListNotice>
    <template v-else-if="data.tracking_since === null">
      <StaleNotice v-if="isError" :busy="isFetching" @retry="refetch()" />
      <ListNotice title="No requests counted yet.">
        Counting has started. Figures appear here within a minute or so of the first image request.
      </ListNotice>
    </template>
    <div
      v-else
      :aria-busy="isPlaceholderData"
      class="transition-opacity"
      :class="isPlaceholderData && 'opacity-60'"
      data-testid="usage"
    >
      <StaleNotice v-if="isError" :busy="isFetching" @retry="refetch()" />
      <FigureRow :figures="figures" />
      <p class="mt-3 mb-6 max-w-[75ch] text-sm text-pretty text-muted-foreground" data-testid="usage-note">
        <template v-if="countingSince">Counts go back to {{ countingSince }}. </template>
        Requests that a CDN answers never reach this server and are not counted.
        <template v-if="data.totals.redirects">
          A redirect sends the client on to the image's own address. If that request gets here too, one view counts as two requests.
        </template>
      </p>
      <div class="grid gap-x-10 gap-y-7 lg:grid-cols-2 xl:grid-cols-3">
        <ChartPanel
          class="lg:col-span-2 xl:col-span-3"
          title="Requests over time"
          :note="hourly ? 'Per hour, in your time zone' : 'Per day, in UTC'"
          :series="series"
          :points="points"
          :point-name="hourly ? 'Hour' : 'Day'"
          empty-text="No requests in this period."
        />
        <ChartPanel
          class="lg:max-xl:col-span-2"
          title="Requests by image type"
          :series="series"
          :points="kinds.points"
          :row-details="kinds.details"
          point-name="Type"
          horizontal
          empty-text="No requests in this period."
        />
        <BarList
          title="Upstream calls"
          note="To artwork and ratings services, retries included"
          :items="upstream"
          empty-text="No calls in this period."
        />
        <BarList
          title="Requests by API key"
          :note="`${apiKeys.length >= 20 ? 'The 20 busiest, with' : 'With'} their share of requests made with a key. Deleted keys count towards that but are not listed.`"
          :items="apiKeys"
          :limit="6"
          :other-detail="share"
          :empty-text="keyedRequests ? 'Only deleted keys were used in this period.' : 'No requests with a key in this period.'"
        />
      </div>
      <SettingsInUse v-if="data.settings" :settings="data.settings" :since="settingsSince" class="mt-10" />
    </div>
  </section>
</template>
