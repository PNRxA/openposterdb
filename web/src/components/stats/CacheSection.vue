<script setup lang="ts">
import { computed } from 'vue'
import { useQuery } from '@tanstack/vue-query'
import { KINDS } from '@/components/images/kinds'
import ListNotice from '@/components/images/ListNotice.vue'
import { Button } from '@/components/ui/button'
import { adminApi, type CacheStats, type ValueCount } from '@/lib/api'
import { IMAGE_SIZE_LABELS, type ImageKind } from '@/lib/cacheKey'
import BarList, { type BarItem } from './BarList.vue'
import ChartPanel from './ChartPanel.vue'
import FigureRow from './FigureRow.vue'
import PanelSkeleton from './PanelSkeleton.vue'
import StaleNotice from './StaleNotice.vue'
import type { ChartPoint } from './chart'
import { clock, longDay, percent, shortDay } from './format'
import { badgeStyleLabel, idTypeLabel, imageSourceLabel, languageLabel, ratingSourceLabel, sizeLabel } from './labels'
import { wordingFor } from './wording'

const { data, isPending, isError, isFetching, refetch } = useQuery<CacheStats>({
  // The server answers from memory for minutes, so asking on every focus is no use.
  staleTime: 60_000,
  queryKey: ['admin', 'cache-stats'],
  queryFn: async () => {
    const res = await adminApi.getCacheStats()
    if (!res.ok) throw new Error('Failed to fetch cache stats')
    return res.json()
  },
})
defineExpose({ refetch })

const wording = computed(() => wordingFor(data.value))

const kinds = Object.keys(KINDS) as ImageKind[]
const total = computed(() => kinds.reduce((sum, kind) => sum + (data.value?.by_kind[kind] ?? 0), 0))
const figures = computed(() =>
  kinds.map((kind) => {
    const count = data.value?.by_kind[kind] ?? 0
    return {
      key: kind,
      label: KINDS[kind].title,
      value: count.toLocaleString(),
      detail: total.value ? `${percent(count, total.value)} of images` : undefined,
    }
  }),
)

const IMAGES = [{ label: 'Images', color: 'var(--chart-1)' }]
const TITLES = [{ label: 'Titles', color: 'var(--chart-1)' }]

function daily(field: 'first_cached' | 'last_rendered' | 'updated'): ChartPoint[] {
  return (data.value?.daily ?? []).map((day) => {
    const date = new Date(`${day.date}T00:00:00Z`)
    return { label: shortDay(date), title: longDay(date), values: [day[field]] }
  })
}
const firstCached = computed(() => daily('first_cached'))
const lastRendered = computed(() => daily('last_rendered'))
const updated = computed(() => daily('updated'))
/** Side by side, the charts start at the same height however long their notes are. */
const ALIGNED = 'lg:row-span-2 lg:grid lg:grid-cols-1 lg:grid-rows-subgrid lg:gap-y-0'
const dailyMax = computed(() =>
  Math.max(0, ...(data.value?.daily ?? []).flatMap((day) => [day.first_cached, day.last_rendered])),
)

const shares = (counts: ValueCount[], label: (value: string) => string): BarItem[] => {
  const sum = counts.reduce((all, { count }) => all + count, 0)
  return counts.map(({ value, count }) => ({ key: value, label: label(value), value: count, detail: percent(count, sum) }))
}
const breakdowns = computed(() => {
  const all = data.value?.breakdowns
  if (!all) return []
  const sizes = Object.keys(IMAGE_SIZE_LABELS)
  return [
    { title: 'Images by language', note: 'Posters and logos', items: shares(all.language, languageLabel) },
    // Sizes have an order of their own.
    {
      title: 'Images by size',
      items: shares(all.image_size, sizeLabel).sort((a, b) => sizes.indexOf(a.key) - sizes.indexOf(b.key)),
    },
    { title: 'Images by ID type', items: shares(all.id_type, idTypeLabel) },
    { title: 'Images by badge style', items: shares(all.badge_style, badgeStyleLabel) },
    {
      title: 'Images by artwork source',
      note: 'The preferred one, which may not have had the artwork',
      items: shares(all.image_source, imageSourceLabel),
    },
  ].map((list) => {
    const sum = list.items.reduce((value, item) => value + item.value, 0)
    return { ...list, otherDetail: (value: number) => percent(value, sum) }
  })
})

const topTitles = computed(
  () =>
    data.value?.top_titles.map((title) => ({
      key: `${title.id_type}/${title.id_value}`,
      label: `${title.id_type}/${title.id_value}`,
      value: title.variants,
    })) ?? [],
)

/** Decades without a title in between are filled in, so that the axis is even. */
const decades = computed<ChartPoint[]>(() => {
  const known = data.value?.decades ?? []
  if (!known.length) return []
  const first = known[0]!.decade
  const count = (known[known.length - 1]!.decade - first) / 10 + 1
  return Array.from({ length: count }, (_, i) => {
    const decade = first + i * 10
    // Not a number to format: years have no thousands separator.
    const label = `${decade}s`
    return { label, title: label, values: [known.find((d) => d.decade === decade)?.titles ?? 0] }
  })
})
const undated = computed(() => {
  const n = data.value?.titles_without_date
  return n ? `${n.toLocaleString()} more ${n === 1 ? 'title has' : 'titles have'} no known date` : undefined
})

const ratings = computed(() => {
  const { titles = 0, sources = [] } = data.value?.ratings ?? {}
  return {
    titles,
    items: sources.map((s) => ({
      key: s.source,
      label: ratingSourceLabel(s.source),
      value: s.titles,
      text: percent(s.titles, titles),
      detail: s.titles.toLocaleString(),
    })),
  }
})

const apiKeys = computed(() => {
  const keys = data.value?.api_keys
  if (!keys) return []
  const list = [
    { key: '7d', label: 'In the last 7 days', value: keys.active_7d },
    { key: '30d', label: '7 to 30 days ago', value: keys.active_30d },
    { key: 'idle', label: 'More than 30 days ago', value: keys.idle },
    { key: 'never', label: 'Never', value: keys.never_used },
  ]
  return list.some((item) => item.value) ? list : []
})
</script>

<template>
  <section aria-labelledby="cache-heading">
    <div class="flex min-h-8.5 flex-wrap items-baseline gap-x-2.5 pb-3">
      <h2 id="cache-heading" class="text-lg font-bold tracking-[-0.01em]">{{ wording.cacheTitle }}</h2>
      <p v-if="data" class="text-sm text-muted-foreground" data-testid="generated-at">
        <template v-if="wording.cacheNote">{{ wording.cacheNote }}{{ ' ' }}</template>
        As of {{ clock(new Date(data.generated_at * 1000)) }}, updated at most every 5 minutes
      </p>
    </div>

    <template v-if="isPending">
      <FigureRow :figures="figures" pending class="mb-6" />
      <div class="grid gap-x-10 gap-y-7 lg:grid-cols-3">
        <PanelSkeleton />
        <PanelSkeleton />
        <PanelSkeleton />
        <PanelSkeleton :rows="4" />
        <PanelSkeleton :rows="4" />
        <PanelSkeleton :rows="4" />
      </div>
    </template>
    <ListNotice v-else-if="!data" role="alert" title="Could not load the cache figures.">
      Check that the server is running, then try again.
      <template #actions><Button variant="outline" :disabled="isFetching" @click="refetch()">Try again</Button></template>
    </ListNotice>
    <div v-else data-testid="cache">
      <StaleNotice v-if="isError" :busy="isFetching" @retry="refetch()" />
      <template v-if="total">
        <FigureRow :figures="figures" class="mb-6" />
        <div class="mb-7 grid gap-x-10 gap-y-7 lg:grid-cols-3">
          <ChartPanel
            :title="wording.firstTitle"
            :note="wording.firstNote"
            :series="IMAGES"
            :points="firstCached"
            :max="dailyMax"
            :class="ALIGNED"
            point-name="Day"
            :empty-text="wording.firstEmpty"
          />
          <ChartPanel
            :title="wording.lastTitle"
            :note="wording.lastNote"
            :series="IMAGES"
            :points="lastRendered"
            :max="dailyMax"
            :class="ALIGNED"
            point-name="Day"
            :empty-text="wording.lastEmpty"
          />
          <ChartPanel
            title="Updated"
            note="Last rendered images that replaced an earlier render, by UTC day"
            :series="IMAGES"
            :points="updated"
            :max="dailyMax"
            :class="ALIGNED"
            point-name="Day"
            :empty-text="wording.updatedEmpty"
          />
        </div>
      </template>
      <ListNotice v-else :title="wording.noImagesTitle">{{ wording.noImagesText }}</ListNotice>

      <div class="grid gap-x-10 gap-y-7 md:grid-cols-2 xl:grid-cols-3">
        <template v-if="total">
          <BarList
            v-for="list in breakdowns"
            :key="list.title"
            :title="list.title"
            :note="list.note"
            :items="list.items"
            :limit="5"
            :other-detail="list.otherDetail"
            empty-text="Not known for any image."
          />
          <BarList title="Titles with most variants" :note="wording.variantsNote" :items="topTitles" :limit="5" top-list mono empty-text="No titles yet." />
        </template>
        <ChartPanel
          v-if="total || decades.length"
          title="Titles by release decade"
          :note="undated ? `Titles looked up so far. ${undated}.` : 'Titles looked up so far'"
          :series="TITLES"
          :points="decades"
          point-name="Decade"
          empty-text="No release dates known."
        />
        <BarList
          title="Ratings available"
          :note="ratings.titles ? `Share of the ${ratings.titles.toLocaleString()} titles looked up so far that each source rates` : undefined"
          :items="ratings.items"
          :max="ratings.titles"
          empty-text="No ratings looked up yet."
        />
        <BarList title="API keys by last use" :items="apiKeys" empty-text="No API keys yet." />
      </div>
      <p v-if="total && data.unparsed_images" class="mt-5 text-sm text-muted-foreground" data-testid="unparsed">
        {{ data.unparsed_images.toLocaleString() }} {{ data.unparsed_images === 1 ? 'image' : 'images' }} from older versions only
        {{ data.unparsed_images === 1 ? 'counts' : 'count' }} under ID type: the other settings can't be read.
      </p>
    </div>
  </section>
</template>
