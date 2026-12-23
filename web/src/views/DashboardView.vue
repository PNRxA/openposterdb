<script setup lang="ts">
import { computed, ref } from 'vue'
import { useIsFetching } from '@tanstack/vue-query'
import { EllipsisVertical, RefreshCw } from 'lucide-vue-next'
import { adminApi, type AdminStats } from '@/lib/api'
import type { ImageKind } from '@/lib/cacheKey'
import { useAdminStats } from '@/lib/useAdminStats'
import ClearCacheButton from '@/components/ClearCacheButton.vue'
import PageHeader from '@/components/PageHeader.vue'
import RefreshButton from '@/components/RefreshButton.vue'
import { KINDS, kindTotal, useInvalidateImages } from '@/components/images/kinds'
import RecentImages from '@/components/images/RecentImages.vue'
import { Button } from '@/components/ui/button'
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuTrigger,
} from '@/components/ui/dropdown-menu'
import { Skeleton } from '@/components/ui/skeleton'

const ALL_KINDS = Object.keys(KINDS) as ImageKind[]

const { data: stats, isPending, isError } = useAdminStats()

const figures: { key: keyof AdminStats; label: string; unit?: string }[] = [
  { key: 'total_images', label: 'Total images' },
  { key: 'total_api_keys', label: 'API keys' },
  { key: 'mem_cache_entries', label: 'Memory cache entries' },
  { key: 'id_cache_entries', label: 'ID cache entries' },
  { key: 'ratings_cache_entries', label: 'Ratings cache entries' },
  { key: 'image_mem_cache_mb', label: 'Image cache', unit: 'MB' },
]
function figure({ key, unit }: (typeof figures)[number]) {
  const value = stats.value?.[key]
  if (value === undefined) return '—'
  return unit ? `${value.toLocaleString()} ${unit}` : value.toLocaleString()
}

const lists = [
  {
    kind: 'logo',
    listFn: adminApi.getLogos,
    thumbFn: adminApi.getLogoThumb,
    imageFn: adminApi.getLogoImage,
    renderFn: adminApi.renderLogo,
  },
  {
    kind: 'backdrop',
    listFn: adminApi.getBackdrops,
    thumbFn: adminApi.getBackdropThumb,
    imageFn: adminApi.getBackdropImage,
    renderFn: adminApi.renderBackdrop,
  },
  {
    kind: 'episode',
    listFn: adminApi.getEpisodes,
    thumbFn: adminApi.getEpisodeThumb,
    imageFn: adminApi.getEpisodeImage,
    renderFn: adminApi.renderEpisode,
  },
] as const

const invalidate = useInvalidateImages()
const activeRequests = useIsFetching({ queryKey: ['admin'] })
const fetching = computed(() => activeRequests.value > 0)
function refresh() {
  invalidate(...ALL_KINDS)
}

const clearMessage = ref('')
function onCleared(message: string) {
  clearMessage.value = message
  refresh()
}
</script>

<template>
  <div>
    <PageHeader title="Dashboard">
      <template #actions>
        <ClearCacheButton @cleared="onCleared" />
        <div class="contents max-md:hidden">
          <RefreshButton :fetching="fetching" @refresh="refresh" />
        </div>
        <DropdownMenu :modal="false">
          <DropdownMenuTrigger as-child>
            <Button variant="ghost" size="icon" class="-mr-2.5 md:hidden" aria-label="More actions">
              <EllipsisVertical />
            </Button>
          </DropdownMenuTrigger>
          <DropdownMenuContent>
            <DropdownMenuItem :disabled="fetching" @select="refresh"><RefreshCw />Refresh</DropdownMenuItem>
          </DropdownMenuContent>
        </DropdownMenu>
      </template>
    </PageHeader>

    <p role="status" class="text-sm text-muted-foreground" :class="clearMessage && 'pb-3'">{{ clearMessage }}</p>
    <div v-if="isError" role="alert" class="mb-3 flex items-center gap-3 rounded-md border border-destructive/40 px-3.5 py-1.5 text-sm">
      Could not load the figures.
      <Button variant="outline" size="sm" class="ml-auto" :disabled="fetching" @click="refresh">Try again</Button>
    </div>

    <dl
      class="mb-4.5 grid grid-cols-2 gap-y-2.5 border-y py-3 md:mb-6 md:grid-cols-3 md:gap-y-4 md:py-3.5 xl:grid-cols-[repeat(6,auto)] wide:mb-7 wide:py-4.5"
    >
      <div
        v-for="item in figures"
        :key="item.key"
        class="border-l pl-4.5 max-md:nth-[2n+1]:border-l-0 max-md:nth-[2n+1]:pl-0 md:max-xl:nth-[3n+1]:border-l-0 md:max-xl:nth-[3n+1]:pl-0 xl:first:border-l-0 xl:first:pl-0"
      >
        <dt class="text-sm text-muted-foreground">{{ item.label }}</dt>
        <dd class="text-[1.3125rem] leading-[1.3] font-[650] tracking-[-0.02em] tabular-nums md:text-2xl md:leading-[1.3] wide:text-[1.75rem]" :data-testid="`stat-${item.key}`">
          <Skeleton v-if="isPending" class="my-1 h-6 w-20" />
          <template v-else>{{ figure(item) }}</template>
        </dd>
      </div>
    </dl>

    <RecentImages
      kind="poster"
      title="Recently updated posters"
      strip
      :limit="7"
      :total="kindTotal(stats, 'poster')"
      :list-fn="adminApi.getPosters"
      :thumb-fn="adminApi.getPosterThumb"
      :image-fn="adminApi.getPosterImage"
      :render-fn="adminApi.renderPoster"
    />
    <div class="mt-4.5 grid gap-5 md:mt-6.5 md:grid-cols-3 md:gap-6 xl:gap-8 wide:mt-7.5 wide:gap-10">
      <RecentImages
        v-for="list in lists"
        :key="list.kind"
        :kind="list.kind"
        :title="KINDS[list.kind].title"
        :limit="5"
        :total="kindTotal(stats, list.kind)"
        :list-fn="list.listFn"
        :thumb-fn="list.thumbFn"
        :image-fn="list.imageFn"
        :render-fn="list.renderFn"
      />
    </div>
  </div>
</template>
