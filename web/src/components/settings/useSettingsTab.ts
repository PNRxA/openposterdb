import { computed } from 'vue'
import { useRoute, useRouter } from 'vue-router'
import type { SettingsTab } from './model'

/** The open tab, kept in the URL as `?tab=`. Anything unknown is the General tab. */
export function useSettingsTab(tabs: readonly SettingsTab[]) {
  const route = useRoute()
  const router = useRouter()
  return computed<SettingsTab>({
    get: () => tabs.find((t) => t === route.query.tab) ?? 'general',
    set: (tab) => void router.replace({ query: { ...route.query, tab } }),
  })
}
