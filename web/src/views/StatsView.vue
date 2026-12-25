<script setup lang="ts">
import { computed, ref, useTemplateRef, watch } from 'vue'
import { useRoute, useRouter } from 'vue-router'
import { useIsFetching } from '@tanstack/vue-query'
import type { UsageRange } from '@/lib/api'
import PageHeader from '@/components/PageHeader.vue'
import RefreshButton from '@/components/RefreshButton.vue'
import CacheSection from '@/components/stats/CacheSection.vue'
import CdnSection from '@/components/stats/CdnSection.vue'
import UsageSection from '@/components/stats/UsageSection.vue'

const DEFAULT_RANGE = '7d'
const RANGES: readonly unknown[] = ['24h', '7d', '30d', '90d'] satisfies UsageRange[]

// The range is in the URL, so that it survives a reload.
const route = useRoute()
const router = useRouter()
const fromUrl = () => (RANGES.includes(route.query.range) ? (route.query.range as UsageRange) : DEFAULT_RANGE)
const current = ref(fromUrl())
const { path } = route
watch(
  () => route.query.range,
  () => {
    // On the way out, the query is already that of the next page.
    if (route.path === path) current.value = fromUrl()
  },
)
const range = computed({
  get: () => current.value,
  set(value) {
    current.value = value
    router.replace({ query: { ...route.query, range: value === DEFAULT_RANGE ? undefined : value } })
  },
})

const usage = useTemplateRef('usage')
const cdn = useTemplateRef('cdn')
const cache = useTemplateRef('cache')
function refresh() {
  void usage.value?.refetch()
  void cdn.value?.refetch()
  void cache.value?.refetch()
}
const usageRequests = useIsFetching({ queryKey: ['admin', 'usage-stats'] })
const cdnRequests = useIsFetching({ queryKey: ['admin', 'cdn-stats'] })
const cacheRequests = useIsFetching({ queryKey: ['admin', 'cache-stats'] })
const fetching = computed(() => usageRequests.value + cdnRequests.value + cacheRequests.value > 0)
</script>

<template>
  <div>
    <PageHeader title="Stats">
      <template #actions><RefreshButton :fetching="fetching" @refresh="refresh" /></template>
    </PageHeader>
    <UsageSection ref="usage" v-model:range="range" />
    <CdnSection v-if="usage?.cdnStats" ref="cdn" :range="range" class="mt-10" />
    <CacheSection ref="cache" class="mt-10" />
  </div>
</template>
