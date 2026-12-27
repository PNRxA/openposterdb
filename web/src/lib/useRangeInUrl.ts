import { computed, ref, watch } from 'vue'
import { useRoute, useRouter } from 'vue-router'
import type { UsageRange } from '@/lib/api'

export const DEFAULT_RANGE = '7d'

/** The time range of a stats page. It is in the URL, so that it survives a reload. */
export function useRangeInUrl<T extends UsageRange>(ranges: readonly (T | typeof DEFAULT_RANGE)[]) {
  type Range = T | typeof DEFAULT_RANGE
  const route = useRoute()
  const router = useRouter()
  const fromUrl = (): Range => ranges.find((range) => range === route.query.range) ?? DEFAULT_RANGE
  const current = ref<UsageRange>(fromUrl())
  const { path } = route
  watch(
    () => route.query.range,
    () => {
      // On the way out, the query is already that of the next page.
      if (route.path === path) current.value = fromUrl()
    },
  )
  return computed<UsageRange>({
    get: () => current.value,
    set(value) {
      current.value = value
      router.replace({ query: { ...route.query, range: value === DEFAULT_RANGE ? undefined : value } })
    },
  })
}
