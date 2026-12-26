import { computed, type Ref } from 'vue'
import { keepPreviousData, useQuery } from '@tanstack/vue-query'
import type { SegmentedOption } from '@/components/SegmentedControl.vue'
import { adminApi, type UsageRange, type UsageStats } from '@/lib/api'

export const RANGE_OPTIONS: SegmentedOption<UsageRange>[] = [
  { value: '24h', label: '24h', ariaLabel: 'Last 24 hours' },
  { value: '7d', label: '7d', ariaLabel: 'Last 7 days' },
  { value: '30d', label: '30d', ariaLabel: 'Last 30 days' },
  { value: '90d', label: '90d', ariaLabel: 'Last 90 days' },
]

export function useUsageStats(range: Ref<UsageRange>) {
  return useQuery<UsageStats>({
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
}
