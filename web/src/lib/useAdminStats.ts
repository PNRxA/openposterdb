import { useQuery } from '@tanstack/vue-query'
import { adminApi, type AdminStats } from '@/lib/api'

/** Shared by the sidebar counts and the dashboard. Invalidate after purging, fetching or key changes. */
export const ADMIN_STATS_KEY = ['admin', 'stats'] as const

export function useAdminStats() {
  return useQuery<AdminStats>({
    queryKey: ADMIN_STATS_KEY,
    queryFn: async () => {
      const res = await adminApi.getStats()
      if (!res.ok) throw new Error('Failed to fetch stats')
      return res.json()
    },
  })
}
