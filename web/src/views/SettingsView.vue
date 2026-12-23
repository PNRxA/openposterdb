<script setup lang="ts">
import { computed, useTemplateRef } from 'vue'
import { useQuery, useQueryClient } from '@tanstack/vue-query'
import { adminApi, type SaveSettingsPayload } from '@/lib/api'
import { ADMIN_STATS_KEY } from '@/lib/useAdminStats'
import PageHeader from '@/components/PageHeader.vue'
import RefreshButton from '@/components/RefreshButton.vue'
import RenderSettingsForm from '@/components/RenderSettingsForm.vue'
import LoadError from '@/components/settings/LoadError.vue'
import ServerSettings from '@/components/settings/ServerSettings.vue'
import SettingsSkeleton from '@/components/settings/SettingsSkeleton.vue'
import { useSettingsTab } from '@/components/settings/useSettingsTab'
import type { RenderSettings } from '@/components/settings/model'

type SettingsResponse = RenderSettings & { free_api_key_enabled: boolean; free_api_key_locked: boolean }

const SETTINGS_KEY = ['global-settings']

const tab = useSettingsTab(['general', 'poster', 'logo', 'backdrop', 'episode', 'server'])
const form = useTemplateRef('form')
const queryClient = useQueryClient()

async function getSettings(): Promise<SettingsResponse> {
  const res = await adminApi.getSettings()
  if (!res.ok) throw new Error('Failed to fetch settings')
  return res.json()
}

const { data: settings, isFetching, isError, refetch } = useQuery<SettingsResponse>({
  queryKey: SETTINGS_KEY,
  queryFn: getSettings,
})

// Each write replaces every setting, so writes and the reads around them take
// turns: none may work from values that another is about to change.
let queue: Promise<unknown> = Promise.resolve()
function inTurn<T>(task: () => Promise<T>): Promise<T> {
  const run = queue.then(task)
  queue = run.catch(() => {})
  return run
}

function refresh() {
  void refetch()
  void queryClient.invalidateQueries({ queryKey: ADMIN_STATS_KEY })
}

/** Re-reads into the query, so everything here works from what is saved now. */
function loadSettings(): Promise<SettingsResponse> {
  return inTurn(async () => {
    // A refresh that began before the save would bring the old values back.
    await queryClient.cancelQueries({ queryKey: SETTINGS_KEY })
    const latest = await getSettings()
    queryClient.setQueryData(SETTINGS_KEY, latest)
    return latest
  })
}

async function update(payload: Parameters<typeof adminApi.updateSettings>[0], fallback: string) {
  const res = await adminApi.updateSettings(payload)
  if (res.ok) return null
  const data = await res.json().catch(() => null)
  return (data?.error as string) || fallback
}

const saveSettings = (s: SaveSettingsPayload) => inTurn(() => update(s, 'Failed to save settings'))

const freeKey = computed(
  () => settings.value && { enabled: settings.value.free_api_key_enabled, locked: !!settings.value.free_api_key_locked },
)

function setFreeKey(enabled: boolean): Promise<string | null> {
  return inTurn(async () => {
    // A setting that is left out goes back to its default, so send all of them
    // as they are now. The server ignores the read-only ones.
    const next = { ...(await getSettings()), free_api_key_enabled: enabled }
    const failure = await update(next, 'Failed to save')
    if (!failure) {
      await queryClient.cancelQueries({ queryKey: SETTINGS_KEY })
      queryClient.setQueryData<SettingsResponse>(SETTINGS_KEY, next)
    }
    return failure
  })
}
</script>

<template>
  <PageHeader
    class="page-x"
    title="Settings"
    :detail="tab === 'server' ? undefined : 'Used by every API key without its own settings'"
    hide-detail-on-phone
  >
    <template #actions>
      <RefreshButton :fetching="isFetching" @refresh="refresh" />
    </template>
  </PageHeader>

  <RenderSettingsForm
    v-if="settings"
    ref="form"
    v-model:tab="tab"
    :settings="settings"
    uid="global"
    :load-settings="loadSettings"
    :save-settings="saveSettings"
    :fetch-preview="adminApi.previewPoster"
    :fetch-logo-preview="adminApi.previewLogo"
    :fetch-backdrop-preview="adminApi.previewBackdrop"
    :fetch-episode-preview="adminApi.previewEpisode"
  >
    <template #server>
      <ServerSettings :free-key="freeKey" :busy="form?.saving" :set-free-key="setFreeKey" />
    </template>
  </RenderSettingsForm>
  <div v-else-if="isError" class="page-x border-t">
    <LoadError message="Failed to load settings" :busy="isFetching" @retry="refresh" />
    <!-- The cache can still be cleared. -->
    <div class="border-t"><ServerSettings :set-free-key="setFreeKey" /></div>
  </div>
  <SettingsSkeleton v-else />
</template>
