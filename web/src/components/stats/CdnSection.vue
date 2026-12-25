<script setup lang="ts">
import { computed } from 'vue'
import { keepPreviousData, useQuery, useQueryClient } from '@tanstack/vue-query'
import { KINDS } from '@/components/images/kinds'
import ListNotice from '@/components/images/ListNotice.vue'
import { Button } from '@/components/ui/button'
import { adminApi, type CdnCounts, type CdnStats, type UsageRange } from '@/lib/api'
import type { ImageKind } from '@/lib/cacheKey'
import BarList from './BarList.vue'
import CdnProblem from './CdnProblem.vue'
import ChartPanel from './ChartPanel.vue'
import FigureRow from './FigureRow.vue'
import PanelSkeleton from './PanelSkeleton.vue'
import StaleNotice from './StaleNotice.vue'
import { bucketName, cdnOutcomes, lateStart, sentOn, type ChartPoint } from './chart'
import { bytes, percent, recent } from './format'

const props = defineProps<{ range: UsageRange }>()

const { data, isPending, isError, isFetching, isPlaceholderData } = useQuery<CdnStats | { configured: false }>({
  // The server fetches new figures once an hour.
  staleTime: 60_000,
  queryKey: computed(() => ['admin', 'cdn-stats', props.range]),
  queryFn: async ({ queryKey }) => {
    const res = await adminApi.getCdnStats(queryKey[2] as UsageRange)
    if (!res.ok) throw new Error('Failed to fetch CDN stats')
    return res.json()
  },
  // The last range stays up until the next one is in.
  placeholderData: keepPreviousData,
  refetchInterval: ({ state: { data } }) => {
    if (!data?.configured) return false
    // More figures are on their way.
    if (data.backfilling) return 30_000
    if (data.fetched_at !== null) return false
    return data.error ? 60_000 : 30_000
  },
})

const queryClient = useQueryClient()
/** Asks again at once, and has the other ranges asked for again when they are next shown. */
function refetch() {
  return queryClient.invalidateQueries({ queryKey: ['admin', 'cdn-stats'] })
}
defineExpose({ refetch })

const stats = computed(() => (data.value?.configured ? data.value : undefined))
const hourly = computed(() => (stats.value?.bucket_secs ?? 0) < 86400)
const time = (seconds: number) => recent(new Date(seconds * 1000))

/** Without the buckets that are yet to be fetched: their zeros don't mean that there were no requests. */
const buckets = computed(() => {
  const { buckets = [], until } = stats.value ?? {}
  return buckets.filter((bucket) => bucket.start < (until ?? 0))
})

/** Shown in place of the figures. */
const nothing = computed(() => {
  if (!stats.value) return undefined
  const { since, until, totals } = stats.value
  if (since === null) {
    return {
      title: 'No requests at the CDN yet.',
      text: 'Only image requests to /c/ addresses count. The server sends clients to them when ENABLE_CDN_REDIRECTS is on.',
    }
  }
  if (!buckets.value.length && until) {
    return { title: 'No figures for this period yet.', text: `The newest ones go up to ${time(until)}.` }
  }
  if (!totals.requests) return { title: 'No requests at the CDN in this period.', text: '' }
  return undefined
})

/** Requests that Cloudflare never looked up in its cache are left out. */
const hitRate = ({ requests, hits, no_cache }: CdnCounts) => percent(hits, requests - no_cache)

const combined = computed(() => {
  if (!stats.value?.combined) {
    return { value: '—', detail: 'No hours yet that both the CDN and the server have counted' }
  }
  const { since, cdn_hits, server_hits, renders } = stats.value.combined
  const start = lateStart(since, stats.value)
  return {
    value: percent(cdn_hits + server_hits, cdn_hits + server_hits + renders),
    detail: `CDN and server together${start && `, since ${start}`}`,
  }
})

const figures = computed(() => {
  const totals = stats.value?.totals
  const labels = { requests: 'Requests at the CDN', hitRate: 'CDN hit rate', bandwidth: 'Bandwidth', combined: 'Combined hit rate' }
  if (!totals) return Object.values(labels).map((label) => ({ key: label, label }))
  return [
    {
      key: 'cdn-requests',
      label: labels.requests,
      value: `≈ ${totals.requests.toLocaleString()}`,
      detail: `≈ ${sentOn(totals).toLocaleString()} sent on to the server`,
    },
    { key: 'cdn-hit-rate', label: labels.hitRate, value: hitRate(totals), detail: "Answered from the CDN's cache" },
    { key: 'cdn-bandwidth', label: labels.bandwidth, value: `≈ ${bytes(totals.bytes)}`, detail: 'Sent by the CDN' },
    { key: 'cdn-combined', label: labels.combined, ...combined.value },
  ]
})

const series = computed(() => (stats.value ? cdnOutcomes(stats.value.totals) : []))
const values = (counts: CdnCounts) => series.value.map(({ value }) => value(counts))

const names = computed(() => {
  const { bucket_secs = 0, until } = stats.value ?? {}
  return buckets.value.map(({ start }) => bucketName(start, bucket_secs, start + bucket_secs > (until ?? 0)))
})
const requests = computed<ChartPoint[]>(() =>
  buckets.value.map((bucket, i) => ({ ...names.value[i]!, values: values(bucket) })),
)
const BANDWIDTH = [{ label: 'Bandwidth', color: 'var(--chart-1)' }]
const bandwidth = computed<ChartPoint[]>(() =>
  buckets.value.map((bucket, i) => ({ ...names.value[i]!, values: [bucket.bytes] })),
)

const kinds = computed(() => {
  if (!stats.value) return { points: [], details: [], bandwidth: [] }
  const { by_kind, totals } = stats.value
  const list = (Object.keys(KINDS) as ImageKind[]).map((kind) => ({ kind, title: KINDS[kind].title, counts: by_kind[kind] }))
  return {
    points: list.map(({ title, counts }) => ({ label: title, title, values: values(counts) })),
    details: list.map(({ counts }) => `${hitRate(counts)} hit rate`),
    bandwidth: list.map(({ kind, title, counts }) => ({
      key: kind,
      label: title,
      value: counts.bytes,
      text: bytes(counts.bytes),
      detail: percent(counts.bytes, totals.bytes),
    })),
  }
})

const note = computed(() => {
  if (!stats.value?.fetched_at) return ''
  const { fetched_at, backfilling, since, until, missing_hours, totals } = stats.value
  const start = lateStart(since, stats.value)
  return [
    "Approximate, because Cloudflare samples its data, and separate from the server's exact counts under Usage.",
    `Last fetched: ${time(fetched_at)}${until ? `, with requests up to ${time(until)}` : ''}.`,
    start && `Figures go back to ${start}.`,
    backfilling && 'Older figures are still being fetched.',
    missing_hours &&
      `${missing_hours.toLocaleString()} ${missing_hours === 1 ? 'hour is missing from this period and counts' : 'hours are missing from this period and count'} as 0 in the charts.`,
    totals.no_cache &&
      'Requests that Cloudflare answers itself, for example by blocking them, are left out of the hit rates.',
  ]
    .filter(Boolean)
    .join(' ')
})
</script>

<template>
  <section v-if="data?.configured !== false" aria-labelledby="cdn-heading">
    <h2 id="cdn-heading" class="pb-3 text-lg font-bold tracking-[-0.01em]">CDN</h2>

    <template v-if="isPending">
      <FigureRow :figures="figures" pending class="mb-6" />
      <PanelSkeleton />
    </template>
    <ListNotice v-else-if="!stats" role="alert" title="Could not load the CDN figures.">
      Check that the server is running, then try again.
      <template #actions><Button variant="outline" :disabled="isFetching" @click="refetch()">Try again</Button></template>
    </ListNotice>
    <div
      v-else
      :aria-busy="isPlaceholderData"
      class="transition-opacity"
      :class="isPlaceholderData && 'opacity-60'"
      data-testid="cdn"
    >
      <StaleNotice v-if="isError" :busy="isFetching" @retry="refetch()" />
      <CdnProblem v-if="stats.error" :error="stats.error" :has-figures="stats.fetched_at !== null" />
      <ListNotice v-if="stats.fetched_at === null && !stats.error" title="The first figures are being fetched.">
        They come from Cloudflare and appear here within a minute or so.
      </ListNotice>
      <template v-else-if="stats.fetched_at !== null">
        <FigureRow v-if="!nothing" :figures="figures" />
        <p class="mb-6 max-w-[75ch] text-sm text-pretty text-muted-foreground" :class="!nothing && 'mt-3'" data-testid="cdn-note">{{ note }}</p>
        <ListNotice v-if="nothing" :title="nothing.title"><template v-if="nothing.text" #default>{{ nothing.text }}</template></ListNotice>
        <div v-else class="grid gap-x-10 gap-y-7 lg:grid-cols-2 xl:grid-cols-3">
          <ChartPanel
            class="lg:col-span-2 xl:col-span-3"
            title="Requests at the CDN over time"
            :note="hourly ? 'Per hour, in your time zone' : 'Per day, in UTC'"
            :series="series"
            :points="requests"
            :point-name="hourly ? 'Hour' : 'Day'"
            empty-text="No requests in this period."
          />
          <ChartPanel
            class="lg:max-xl:col-span-2"
            title="Requests at the CDN by image type"
            :series="series"
            :points="kinds.points"
            :row-details="kinds.details"
            point-name="Type"
            horizontal
            empty-text="No requests in this period."
          />
          <ChartPanel
            title="Bandwidth over time"
            :note="hourly ? 'Per hour, in your time zone' : 'Per day, in UTC'"
            :series="BANDWIDTH"
            :points="bandwidth"
            :format="bytes"
            :point-name="hourly ? 'Hour' : 'Day'"
            empty-text="No data sent in this period."
          />
          <BarList
            title="Bandwidth by image type"
            note="With their share of all bandwidth"
            :items="kinds.bandwidth"
            empty-text="No data sent in this period."
          />
        </div>
      </template>
    </div>
  </section>
</template>
