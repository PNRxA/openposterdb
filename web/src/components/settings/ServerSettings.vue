<script setup lang="ts">
import { computed, ref } from 'vue'
import { useQueryClient } from '@tanstack/vue-query'
import ClearCacheButton from '@/components/ClearCacheButton.vue'
import ToggleSwitch from '@/components/ToggleSwitch.vue'
import ClearKindButton from './ClearKindButton.vue'
import ServerSection from './ServerSection.vue'
import type { ImageKind } from './model'
import type { AdminStats } from '@/lib/api'
import { FREE_API_KEY } from '@/lib/constants'
import { ADMIN_STATS_KEY, useAdminStats } from '@/lib/useAdminStats'

const props = defineProps<{
  /** Undefined while the settings are not loaded. */
  freeKey?: { enabled: boolean; locked: boolean }
  /** Something else is writing the settings. */
  busy?: boolean
  /** Resolves to an error message, or null once saved. */
  setFreeKey: (enabled: boolean) => Promise<string | null>
}>()

const queryClient = useQueryClient()
const { data: stats } = useAdminStats()

const saving = ref(false)
const error = ref('')
const cacheMessage = ref('')

async function toggle(enabled: boolean | undefined) {
  if (saving.value) return
  saving.value = true
  error.value = ''
  error.value = (await props.setFreeKey(!!enabled).catch(() => 'Failed to save')) ?? ''
  saving.value = false
}

const CACHES: { kind: ImageKind; title: string; total: keyof AdminStats }[] = [
  { kind: 'poster', title: 'Posters', total: 'total_posters' },
  { kind: 'logo', title: 'Logos', total: 'total_logos' },
  { kind: 'backdrop', title: 'Backdrops', total: 'total_backdrops' },
  { kind: 'episode', title: 'Episodes', total: 'total_episodes' },
]
const cached = computed(() => (total: keyof AdminStats) => {
  const n = stats.value?.[total]
  return n === undefined ? '' : `${n.toLocaleString('en-US')} cached`
})

function onCleared(message: string) {
  cacheMessage.value = message
  queryClient.invalidateQueries({ queryKey: ADMIN_STATS_KEY })
}

const rowClass = 'flex min-h-16 items-center justify-between gap-5 py-2.5 not-first:border-t'
</script>

<template>
  <ServerSection
    title="Free API key"
    description="Anyone can use this key to load images with the global defaults. It gives no access to admin or key settings."
  >
    <div :class="rowClass">
      <div class="min-w-0">
        <label for="free-api-key" class="font-semibold">Allow the free key</label>
        <p id="free-api-key-description" class="text-sm text-muted-foreground">
          <template v-if="freeKey">Requests with this key are {{ freeKey.enabled ? 'served' : 'refused' }}.</template>
          <template v-if="freeKey?.locked">
            Controlled by the <code class="font-mono text-xs wrap-anywhere">FREE_KEY_ENABLED</code> environment variable.
          </template>
        </p>
        <p v-if="error" role="alert" class="text-sm text-destructive">{{ error }}</p>
      </div>
      <ToggleSwitch
        id="free-api-key"
        aria-describedby="free-api-key-description"
        data-testid="free-api-key"
        :model-value="freeKey?.enabled ?? false"
        :disabled="saving || busy || !freeKey || freeKey.locked"
        @update:model-value="toggle"
      />
    </div>
    <div :class="rowClass">
      <div class="min-w-0">
        <p class="font-semibold">Key</p>
        <p class="text-sm text-muted-foreground">The same on every server.</p>
      </div>
      <code class="font-mono text-sm">{{ FREE_API_KEY }}</code>
    </div>
  </ServerSection>

  <ServerSection
    title="Cache"
    description="Cleared images are made again on the next request, so the first load of each title is slower."
  >
    <div :class="rowClass">
      <div class="min-w-0">
        <p class="font-semibold">All images</p>
        <p class="text-sm text-muted-foreground">{{ cached('total_images') }}</p>
      </div>
      <ClearCacheButton @cleared="onCleared" />
    </div>
    <div v-for="cache in CACHES" :key="cache.kind" :class="rowClass">
      <div class="min-w-0">
        <p class="font-semibold">{{ cache.title }}</p>
        <p class="text-sm text-muted-foreground">{{ cached(cache.total) }}</p>
      </div>
      <ClearKindButton :kind="cache.kind" @cleared="onCleared" />
    </div>
    <p role="status" class="text-sm text-foreground-soft" :class="cacheMessage && 'border-t pt-3'">{{ cacheMessage }}</p>
  </ServerSection>
</template>
