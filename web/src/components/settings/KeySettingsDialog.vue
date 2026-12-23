<script setup lang="ts">
import { ref, useTemplateRef } from 'vue'
import { useQueryClient } from '@tanstack/vue-query'
import RenderSettingsForm from '@/components/RenderSettingsForm.vue'
import { Dialog, DialogContent, DialogDescription, DialogTitle } from '@/components/ui/dialog'
import { adminApi, keysApi, type ApiKey, type SaveSettingsPayload } from '@/lib/api'
import LoadError from './LoadError.vue'
import SettingsActions from './SettingsActions.vue'
import SettingsSkeleton from './SettingsSkeleton.vue'
import type { RenderSettings } from './model'

/** Admin editor for one key's own image settings. Mount it to open it. */
const props = defineProps<{ apiKey: ApiKey }>()
const emit = defineEmits<{ close: [] }>()

const queryClient = useQueryClient()
const form = useTemplateRef('form')
const settings = ref<RenderSettings | null>(null)
const loading = ref(false)

async function loadSettings(): Promise<RenderSettings | null> {
  const res = await keysApi.getSettings(props.apiKey.id).catch(() => null)
  if (!res?.ok) return null
  settings.value = await res.json()
  return settings.value
}

async function open() {
  loading.value = true
  await loadSettings().catch(() => null)
  loading.value = false
}
void open()

// The list says which keys have settings of their own.
const refreshList = () => queryClient.invalidateQueries({ queryKey: ['api-keys'] })

async function saveSettings(s: SaveSettingsPayload): Promise<string | null> {
  const res = await keysApi.updateSettings(props.apiKey.id, s)
  if (res.ok) {
    void refreshList()
    return null
  }
  const data = await res.json().catch(() => null)
  return data?.error || 'Failed to save'
}

async function resetSettings(): Promise<boolean> {
  const res = await keysApi.deleteSettings(props.apiKey.id)
  if (res.ok) void refreshList()
  return res.ok
}
</script>

<template>
  <Dialog open @update:open="(open: boolean) => !open && emit('close')">
    <DialogContent
      class="flex h-dvh max-h-dvh max-w-none flex-col gap-0 overflow-hidden rounded-none border-0 p-0 sm:max-w-none sm:p-0 md:h-[min(52rem,calc(100dvh-2rem))] md:max-w-[min(66rem,calc(100%-2rem))] md:rounded-lg md:border"
    >
      <div class="page-x flex min-h-15 shrink-0 flex-wrap items-center gap-x-4 gap-y-2 pt-3.5 pr-14 pb-1.5">
        <div class="min-w-0 flex-1">
          <DialogTitle class="truncate">{{ apiKey.name }}</DialogTitle>
          <DialogDescription class="text-sm">Image settings for this key only.</DialogDescription>
        </div>
        <SettingsActions :form="form" />
      </div>
      <RenderSettingsForm
        v-if="settings"
        ref="form"
        layout="dialog"
        :settings="settings"
        :uid="String(apiKey.id)"
        :load-settings="loadSettings"
        :save-settings="saveSettings"
        :reset-settings="resetSettings"
        :fetch-preview="adminApi.previewPoster"
        :fetch-logo-preview="adminApi.previewLogo"
        :fetch-backdrop-preview="adminApi.previewBackdrop"
        :fetch-episode-preview="adminApi.previewEpisode"
      />
      <SettingsSkeleton v-else-if="loading" />
      <LoadError v-else class="page-x border-t" message="Failed to load this key's settings" @retry="open" />
    </DialogContent>
  </Dialog>
</template>
