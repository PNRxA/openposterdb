<script setup lang="ts">
import { computed, useTemplateRef } from 'vue'
import { useIsFetching } from '@tanstack/vue-query'
import PageHeader from '@/components/PageHeader.vue'
import RefreshButton from '@/components/RefreshButton.vue'
import CacheSection from '@/components/stats/CacheSection.vue'
import UsageSection from '@/components/stats/UsageSection.vue'
import { useRangeInUrl } from '@/lib/useRangeInUrl'

const range = useRangeInUrl(['24h', '7d', '30d', '90d'])

const usage = useTemplateRef('usage')
const cache = useTemplateRef('cache')
function refresh() {
  void usage.value?.refetch()
  void cache.value?.refetch()
}
const usageRequests = useIsFetching({ queryKey: ['admin', 'usage-stats'] })
const cacheRequests = useIsFetching({ queryKey: ['admin', 'cache-stats'] })
const fetching = computed(() => usageRequests.value + cacheRequests.value > 0)
</script>

<template>
  <div>
    <PageHeader title="Stats">
      <template #actions><RefreshButton :fetching="fetching" @refresh="refresh" /></template>
    </PageHeader>
    <UsageSection ref="usage" v-model:range="range" />
    <CacheSection ref="cache" class="mt-10" />
  </div>
</template>
