<script setup lang="ts">
import { computed } from 'vue'
import { useQuery } from '@tanstack/vue-query'
import { Button } from '@/components/ui/button'
import { Skeleton } from '@/components/ui/skeleton'
import type { ImageListFn, ImageListResponse } from '@/lib/api'
import type { ImageKind } from '@/lib/cacheKey'
import ImageThumb from './ImageThumb.vue'
import { KINDS, listKey } from './kinds'
import { fullTime, relativeTime, shortId, toRow, type ImageRow } from './rows'

/** The latest images of one kind, each linking to its title in the full list. */
const props = defineProps<{
  kind: ImageKind
  title: string
  total?: number
  /** How many to ask for. */
  limit: number
  /** A row of large images instead of a list. */
  strip?: boolean
  listFn: ImageListFn
  thumbFn: (key: string) => Promise<Response>
  imageFn: (key: string) => Promise<Response>
  renderFn: (key: string) => Promise<Response>
}>()

const info = KINDS[props.kind]
const params = { page: 1, page_size: props.limit, sort: 'updated', order: 'desc' } as const

const { data, dataUpdatedAt, isPending, isFetching, refetch } = useQuery<ImageListResponse>({
  queryKey: [...listKey(props.kind), 'recent', params],
  queryFn: async () => {
    const res = await props.listFn(params)
    if (!res.ok) throw new Error(`Failed to fetch ${info.plural}`)
    return res.json()
  },
})
const rows = computed(() => data.value?.items.map((item) => toRow(props.kind, item)) ?? [])

const linkTo = (row: ImageRow) => ({ path: info.path, query: { q: row.titleId } })
</script>

<template>
  <section :aria-labelledby="`recent-${kind}`">
    <div class="mb-2.5 flex items-baseline gap-2">
      <h2 :id="`recent-${kind}`" class="text-base font-bold wide:text-lg">{{ title }}</h2>
      <span v-if="total !== undefined" class="text-sm text-muted-foreground tabular-nums" :data-testid="`total-${kind}`">{{ total.toLocaleString() }}</span>
      <router-link
        :to="info.path"
        :aria-label="`View all ${info.plural}`"
        class="relative ml-auto text-sm font-[550] text-primary hover:underline after:absolute after:-inset-x-2 after:-inset-y-3"
      >View all</router-link>
    </div>

    <div v-if="!data && !isPending" role="alert" class="flex items-center gap-3 border-t py-4 text-sm text-muted-foreground">
      Could not load {{ info.plural }}.
      <Button variant="outline" size="sm" :disabled="isFetching" @click="refetch()">Try again</Button>
    </div>
    <p v-else-if="data && !rows.length" class="border-t py-4 text-sm text-muted-foreground">No {{ info.plural }} cached yet.</p>

    <!-- Phones scroll the strip sideways; wider screens show as many as fit in one row. -->
    <ul
      v-else-if="strip"
      class="max-md:bleed-x max-md:page-x flex gap-3 max-md:overflow-x-auto max-md:pb-2 md:grid md:grid-cols-4 md:gap-4 xl:grid-cols-7 wide:gap-5"
    >
      <template v-if="isPending">
        <li v-for="i in limit" :key="i" class="max-md:w-33 max-md:shrink-0 md:max-xl:nth-[n+5]:hidden">
          <Skeleton class="aspect-2/3 w-full" />
          <Skeleton class="mt-2.5 h-4 w-3/5" />
        </li>
      </template>
      <li v-for="row in rows" :key="row.key" class="max-md:w-33 max-md:shrink-0 md:max-xl:nth-[n+5]:hidden">
        <router-link :to="linkTo(row)" class="group block rounded-sm max-md:focus-visible:-outline-offset-2">
          <ImageThumb :kind="kind" :cache-key="row.key" :version="row.updatedAt" :in-memory="row.inMemory" :load="thumbFn" :image-fn="imageFn" :render-fn="renderFn" :listed-at="dataUpdatedAt" class="w-full" />
          <span class="mt-1.75 block font-mono text-sm font-[550] wrap-break-word group-hover:text-primary" :title="row.key">{{ shortId(row) }}</span>
          <span class="block text-xs text-muted-foreground" :title="fullTime(row.updatedAt)">{{ relativeTime(row.updatedAt) }}</span>
        </router-link>
      </li>
    </ul>

    <ul v-else>
      <template v-if="isPending">
        <li v-for="i in limit" :key="i" class="flex h-18 items-center gap-3.5 border-t md:max-xl:h-21 wide:h-20 xl:max-wide:nth-[n+5]:hidden">
          <Skeleton class="aspect-video w-24" />
          <Skeleton class="h-4 w-20" />
        </li>
      </template>
      <li v-for="row in rows" :key="row.key" class="border-t xl:max-wide:nth-[n+5]:hidden">
        <router-link :to="linkTo(row)" class="group flex h-18 items-center gap-3.5 rounded-sm md:h-21 md:gap-2.5 xl:h-18 xl:gap-3.5 wide:h-20">
          <ImageThumb :kind="kind" :cache-key="row.key" :version="row.updatedAt" :in-memory="row.inMemory" :load="thumbFn" :image-fn="imageFn" :render-fn="renderFn" :listed-at="dataUpdatedAt" class="w-23 xl:w-24 wide:w-28.5" />
          <span class="min-w-0">
            <span class="block font-mono text-sm font-[550] wrap-break-word group-hover:text-primary" :title="row.key">{{ shortId(row) }}</span>
            <span class="block text-xs text-muted-foreground" :title="fullTime(row.updatedAt)">{{ relativeTime(row.updatedAt) }}</span>
          </span>
        </router-link>
      </li>
    </ul>
  </section>
</template>
