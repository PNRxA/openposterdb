<script setup lang="ts">
import { ref, onMounted, useTemplateRef } from 'vue'
import { useRouter } from 'vue-router'
import { BookOpen, LogOut } from 'lucide-vue-next'
import { useAuthStore } from '@/stores/auth'
import { selfApi, type SaveSettingsPayload } from '@/lib/api'
import PageHeader from '@/components/PageHeader.vue'
import PublicHeader from '@/components/PublicHeader.vue'
import RenderSettingsForm from '@/components/RenderSettingsForm.vue'
import LoadError from '@/components/settings/LoadError.vue'
import SettingsActions from '@/components/settings/SettingsActions.vue'
import SettingsSkeleton from '@/components/settings/SettingsSkeleton.vue'
import { useSettingsTab } from '@/components/settings/useSettingsTab'
import type { RenderSettings } from '@/components/settings/model'
import { Button } from '@/components/ui/button'

const auth = useAuthStore()
const router = useRouter()
const tab = useSettingsTab(['general', 'poster', 'logo', 'backdrop', 'episode'])
const form = useTemplateRef('form')

const keyName = ref('')
const keyPrefix = ref('')
const settings = ref<RenderSettings | null>(null)
const settingsLoading = ref(true)
const initError = ref('')

async function init() {
  settingsLoading.value = true
  initError.value = ''
  try {
    const [infoRes, settingsRes] = await Promise.all([
      selfApi.getInfo(),
      selfApi.getSettings(),
    ])

    if (!infoRes.ok || !settingsRes.ok) {
      auth.logoutApiKey()
      router.replace('/login')
      return
    }

    const info = await infoRes.json()
    keyName.value = info.name
    keyPrefix.value = info.key_prefix
    auth.apiKeyInfo = { name: info.name, key_prefix: info.key_prefix }

    settings.value = await settingsRes.json()
  } catch {
    initError.value = 'Failed to load settings'
  } finally {
    settingsLoading.value = false
  }
}
onMounted(init)

async function loadSettings(): Promise<RenderSettings | null> {
  const res = await selfApi.getSettings()
  if (!res.ok) return null
  settings.value = await res.json()
  return settings.value
}

async function saveSettings(s: SaveSettingsPayload): Promise<string | null> {
  const res = await selfApi.updateSettings(s)
  if (res.ok) return null
  const data = await res.json().catch(() => null)
  return data?.error || 'Failed to save'
}

async function resetSettings(): Promise<boolean> {
  const res = await selfApi.resetSettings()
  return res.ok
}

function handleLogout() {
  auth.logoutApiKey()
  router.push('/login')
}
</script>

<template>
  <div class="flex min-h-dvh flex-col">
    <PublicHeader>
      <template #nav>
        <router-link to="/docs" class="inline-flex min-h-11 items-center gap-2 rounded-sm hover:text-primary lg:min-h-9">
          <BookOpen class="size-4.25" aria-hidden="true" />
          API docs
        </router-link>
        <Button variant="outline" @click="handleLogout">
          <LogOut />
          Sign out
        </Button>
      </template>
    </PublicHeader>

    <main class="gutters-public flex flex-1 flex-col">
      <!-- The key's name goes on its own line on phones. -->
      <PageHeader
        title="Image settings"
        class="page-x max-md:flex-wrap max-md:py-2.5 max-md:[&>p]:order-last max-md:[&>p]:w-full"
      >
        <template v-if="keyName" #detail>
          {{ keyName }} <span class="font-mono text-[0.93em]">({{ keyPrefix }}...)</span>
        </template>
        <template #actions><SettingsActions :form="form" /></template>
      </PageHeader>

      <RenderSettingsForm
        v-if="settings"
        ref="form"
        v-model:tab="tab"
        :settings="settings"
        uid="self"
        :load-settings="loadSettings"
        :save-settings="saveSettings"
        :reset-settings="resetSettings"
        :fetch-preview="selfApi.previewPoster"
        :fetch-logo-preview="selfApi.previewLogo"
        :fetch-backdrop-preview="selfApi.previewBackdrop"
        :fetch-episode-preview="selfApi.previewEpisode"
      />
      <SettingsSkeleton v-else-if="settingsLoading" />
      <LoadError v-else-if="initError" class="page-x border-t" :message="initError" @retry="init" />
    </main>
  </div>
</template>
