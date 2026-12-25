<script setup lang="ts">
import { computed } from 'vue'
import { keepPreviousData, useQuery, useQueryClient } from '@tanstack/vue-query'
import SegmentedControl, { type SegmentedOption } from '@/components/SegmentedControl.vue'
import { KINDS } from '@/components/images/kinds'
import ListNotice from '@/components/images/ListNotice.vue'
import { Button } from '@/components/ui/button'
import { adminApi, type CombinedCounts, type UsageRange, type UsageStats } from '@/lib/api'
import type { ImageKind } from '@/lib/cacheKey'
import BarList from './BarList.vue'
import CdnProblem from './CdnProblem.vue'
import ChartPanel from './ChartPanel.vue'
import FigureRow from './FigureRow.vue'
import PanelSkeleton from './PanelSkeleton.vue'
import StaleNotice from './StaleNotice.vue'
import { bucketName, FROM_CDN, lateStart, outcomeSeries, outcomeValues, type ChartPoint } from './chart'
import { bytes, hitRate, percent, recent } from './format'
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
  refetchInterval: ({ state: { data } }) => {
    if (!data) return false
    const { tracking_since, cdn } = data
    // The first counts are about a minute away.
    if (tracking_since === null || (cdn && cdn.fetched_at === null && !cdn.error)) return 30_000
    // More of the CDN's figures are on their way, or may be.
    return cdn && (cdn.backfilling || cdn.fetched_at === null) ? 60_000 : false
  },
})

const queryClient = useQueryClient()
/** Asks again at once, and has the other ranges asked for again when they are next shown. */
function refetch() {
  return queryClient.invalidateQueries({ queryKey: ['admin', 'usage-stats'] })
}
defineExpose({ refetch })

/** Null as well while there is nothing from the CDN to show. */
const cdn = computed(() => (data.value?.cdn?.since ? data.value.cdn : null))

/**
 * With the CDN's hits in the total, or soon to be, an image that is requested
 * by its original address would count twice: as a redirect and as the hit or
 * server request that follows. So the totals then leave redirects out.
 */
const redirectsApart = computed(() => !!data.value?.cdn)

const wording = computed(() => wordingFor(data.value))
const series = computed(() => [...(cdn.value ? [FROM_CDN] : []), ...outcomeSeries(wording.value.hits, redirectsApart.value)])

const hourly = computed(() => (data.value?.bucket_secs ?? 0) < 86400)

const points = computed<ChartPoint[]>(() => {
  const { buckets = [], bucket_secs = 0 } = data.value ?? {}
  return buckets.map((bucket, i) => ({
    ...bucketName(bucket.start, bucket_secs, i === buckets.length - 1),
    values: [...(cdn.value ? [cdn.value.buckets[i]?.hits ?? 0] : []), ...outcomeValues(bucket, redirectsApart.value)],
  }))
})

const combinedRate = ({ cdn_hits, server_hits, renders }: CombinedCounts) =>
  hitRate({ hits: cdn_hits + server_hits, renders })

const note = computed(() => {
  if (!data.value) return ''
  const { totals, tracking_since, cdn: all } = data.value
  /** Set if the range begins before the oldest counts. */
  const start = lateStart(tracking_since, data.value)
  const n = (value: number) => value.toLocaleString()
  const time = (seconds: number) => recent(new Date(seconds * 1000))
  const leftOut =
    totals.redirects &&
    (totals.redirects === 1
      ? "1 redirect to an image's own address is not in the total."
      : `${n(totals.redirects)} redirects to the images' own addresses are not in the total.`)
  if (!cdn.value) {
    return [
      start && `Counts go back to ${start}.`,
      all?.fetched_at && !all.backfilling && !all.error
        ? 'The CDN has not answered any requests from its cache yet. Check that ENABLE_CDN_REDIRECTS is on, and that Cloudflare has a cache rule for /c/ addresses.'
        : all && !all.error
          ? 'Requests that the CDN answers are not counted yet: the first figures from Cloudflare are being fetched.'
          : 'Requests that a CDN answers never reach this server and are not counted.',
      all
        ? leftOut
        : totals.redirects &&
          "A redirect sends the client on to the image's own address. If that request gets here too, one view counts as two requests.",
    ]
      .filter(Boolean)
      .join(' ')
  }
  const { fetched_at, until, since, combined, missing_hours, backfilling } = cdn.value
  const cdnStart = lateStart(since, data.value)
  const rateStart = lateStart(combined?.since, data.value)
  return [
    "Only the CDN's part is approximate: Cloudflare samples its data.",
    fetched_at &&
      `Last fetched: ${time(fetched_at)}${until ? `, with requests up to ${time(until)}. Those that the CDN answered later are not included yet` : ''}.`,
    tracking_since === null && 'The server itself has not counted any requests yet.',
    start && `The server's counts go back to ${start}.`,
    cdnStart && `The CDN's figures${rateStart === cdnStart ? ' and the hit rate' : ''} go back to ${cdnStart}.`,
    rateStart && rateStart !== cdnStart && `The hit rate goes back to ${rateStart}.`,
    missing_hours &&
      `${n(missing_hours)} ${missing_hours === 1 ? "hour of the CDN's figures is missing and counts" : "hours of the CDN's figures are missing and count"} as 0.`,
    backfilling && 'Older CDN figures are still being fetched.',
    leftOut,
  ]
    .filter(Boolean)
    .join(' ')
})

const figures = computed(() => {
  const totals = data.value?.totals
  if (!totals) return ['Requests', 'Hit rate', 'Renders', 'Errors'].map((label) => ({ key: label, label }))
  const n = (value: number) => value.toLocaleString()
  const requests = { key: 'requests', label: 'Requests' }
  const rate = { key: 'hit-rate', label: 'Hit rate' }
  const { totals: fromCdn, combined } = cdn.value ?? {}
  const about = fromCdn?.hits ? '≈ ' : ''
  const atServer = totals.requests - (redirectsApart.value ? totals.redirects : 0)
  return [
    fromCdn
      ? {
          ...requests,
          value: about + n(fromCdn.hits + atServer),
          detail: bandwidth.value.length
            ? `${about}${n(fromCdn.hits)} answered by the CDN, ${n(atServer)} by the server`
            : 'By the server only, no CDN figures for this period',
        }
      : {
          ...requests,
          value: n(atServer),
          detail: totals.redirects && !redirectsApart.value ? `${n(totals.redirects)} of them redirects` : undefined,
        },
    combined
      ? {
          ...rate,
          value: combinedRate(combined),
          // Of the same hours, to compare like with like.
          detail: `CDN and server together, server alone ${hitRate({ hits: combined.server_hits, renders: combined.renders })}`,
        }
      : { ...rate, value: hitRate(totals), detail: cdn.value ? 'Server only, without CDN hits' : wording.value.hitRateDetail },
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
  if (!data.value) return { points: [], details: [], bandwidth: [] }
  const { by_kind } = data.value
  const fromCdn = cdn.value?.by_kind
  const combined = cdn.value?.combined?.by_kind
  const list = (Object.keys(KINDS) as ImageKind[]).map((kind) => ({ kind, title: KINDS[kind].title }))
  return {
    points: list.map(({ kind, title }) => ({
      label: title,
      title,
      values: [...(fromCdn ? [fromCdn[kind].hits] : []), ...outcomeValues(by_kind[kind], redirectsApart.value)],
    })),
    details: list.map(({ kind }) => {
      if (combined) return `${combinedRate(combined[kind])} hit rate`
      return `${hitRate(by_kind[kind])} ${fromCdn ? 'server hit rate' : wording.value.kindHitRate}`
    }),
    bandwidth: list.map(({ kind, title }) => ({
      key: kind,
      label: title,
      value: fromCdn?.[kind].bytes ?? 0,
      text: bytes(fromCdn?.[kind].bytes ?? 0),
      detail: percent(fromCdn?.[kind].bytes ?? 0, cdn.value?.totals.bytes ?? 0),
    })),
  }
})

const BANDWIDTH = [{ ...FROM_CDN, label: 'Bandwidth' }]
/** Without the buckets that are yet to be fetched: their zeros don't mean that nothing was sent. */
const bandwidth = computed<ChartPoint[]>(() => {
  const until = cdn.value?.until ?? 0
  const secs = data.value?.bucket_secs ?? 0
  return (cdn.value?.buckets ?? [])
    .filter(({ start }) => start < until)
    .map(({ start, bytes }) => ({ ...bucketName(start, secs, start + secs > until), values: [bytes] }))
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

const share = (value: number) => percent(value, data.value?.totals.requests ?? 0)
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
    <template v-else-if="data.tracking_since === null && !cdn">
      <StaleNotice v-if="isError" :busy="isFetching" @retry="refetch()" />
      <CdnProblem v-if="data.cdn?.error" :error="data.cdn.error" :has-figures="false" />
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
      <CdnProblem v-if="data.cdn?.error" :error="data.cdn.error" :has-figures="!!cdn" />
      <FigureRow :figures="figures" />
      <p class="mt-3 mb-6 max-w-[75ch] text-sm text-pretty text-muted-foreground" data-testid="usage-note">{{ note }}</p>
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
          :note="`${apiKeys.length >= 20 ? 'The 20 busiest, with' : 'With'} their share of ${redirectsApart ? 'all requests that reached the server, redirects included' : 'all requests'}. Those without a key, or with a deleted one, are not listed.`"
          :items="apiKeys"
          :limit="6"
          :other-detail="share"
          empty-text="No requests with a key in this period."
        />
        <template v-if="cdn">
          <ChartPanel
            class="xl:col-span-2"
            title="CDN bandwidth over time"
            :note="`Sent from the CDN's cache, ${hourly ? 'per hour, in your time zone' : 'per day, in UTC'}`"
            :series="BANDWIDTH"
            :points="bandwidth"
            :format="bytes"
            :point-name="hourly ? 'Hour' : 'Day'"
            empty-text="No data from the CDN in this period."
          />
          <BarList
            title="CDN bandwidth by image type"
            note="With their share of the CDN's bandwidth"
            :items="bandwidth.length ? kinds.bandwidth : []"
            :color="FROM_CDN.color"
            empty-text="No data from the CDN in this period."
          />
        </template>
      </div>
    </div>
  </section>
</template>
