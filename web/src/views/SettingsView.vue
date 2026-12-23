<script setup lang="ts">
import { computed, useTemplateRef } from 'vue'
import { useQuery, useQueryClient } from '@tanstack/vue-query'
import { adminApi } from '@/lib/api'
import { ADMIN_STATS_KEY } from '@/lib/useAdminStats'
import PageHeader from '@/components/PageHeader.vue'
import RefreshButton from '@/components/RefreshButton.vue'
import RenderSettingsForm from '@/components/RenderSettingsForm.vue'
import LoadError from '@/components/settings/LoadError.vue'
import ServerSettings from '@/components/settings/ServerSettings.vue'
import SettingsSkeleton from '@/components/settings/SettingsSkeleton.vue'
import { useSettingsTab } from '@/components/settings/useSettingsTab'
import { savedSettings, type RenderSettings } from '@/components/settings/model'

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
  // Once there is a form, it does this itself, with care for unsaved edits.
  refetchOnWindowFocus: ({ state }) => !state.data,
})

// Every answer holds all settings, so requests take turns: an older answer must
// not arrive after a newer one.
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

/** Everything here shows what is in the query. */
async function setSettings(latest: SettingsResponse) {
  // A refresh that began earlier would bring the old values back.
  await queryClient.cancelQueries({ queryKey: SETTINGS_KEY })
  queryClient.setQueryData(SETTINGS_KEY, latest)
}

function loadSettings(): Promise<SettingsResponse> {
  return inTurn(async () => {
    const latest = await getSettings()
    await setSettings(latest)
    return latest
  })
}

function saveSettings(changes: Parameters<typeof adminApi.updateSettings>[0]): Promise<SettingsResponse | string> {
  return inTurn(async () => {
    const saved = await savedSettings<SettingsResponse>(await adminApi.updateSettings(changes))
    if (typeof saved !== 'string') await setSettings(saved)
    return saved
  })
}

const freeKey = computed(
  () => settings.value && { enabled: settings.value.free_api_key_enabled, locked: !!settings.value.free_api_key_locked },
)

async function setFreeKey(enabled: boolean): Promise<string | null> {
  const saved = await saveSettings({ free_api_key_enabled: enabled })
  return typeof saved === 'string' ? saved : null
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
