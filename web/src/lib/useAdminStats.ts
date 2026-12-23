import { useQuery } from '@tanstack/vue-query'
import { adminApi, type AdminStats } from '@/lib/api'

/** Shared by the sidebar counts and the dashboard. Invalidate after purging, fetching or key changes, and on Refresh. */
export const ADMIN_STATS_KEY = ['admin', 'stats'] as const

export function useAdminStats() {
  return useQuery<AdminStats>({
    // Counts every cached image, so don't repeat it on each page or window focus.
    // Invalidating refetches at once all the same.
    staleTime: 30_000,
    queryKey: ADMIN_STATS_KEY,
    queryFn: async () => {
      const res = await adminApi.getStats()
      if (!res.ok) throw new Error('Failed to fetch stats')
      return res.json()
    },
  })
}
