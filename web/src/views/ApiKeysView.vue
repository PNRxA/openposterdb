<script setup lang="ts">
import { computed, ref } from 'vue'
import { useQuery, useQueryClient } from '@tanstack/vue-query'
import { Loader2, Plus, SlidersHorizontal, Trash2 } from 'lucide-vue-next'
import { keysApi, type ApiKey } from '@/lib/api'
import { ADMIN_STATS_KEY } from '@/lib/useAdminStats'
import PageHeader from '@/components/PageHeader.vue'
import RefreshButton from '@/components/RefreshButton.vue'
import DeleteKeyDialog from '@/components/settings/DeleteKeyDialog.vue'
import KeySettingsDialog from '@/components/settings/KeySettingsDialog.vue'
import LoadError from '@/components/settings/LoadError.vue'
import NewKeyNotice from '@/components/settings/NewKeyNotice.vue'
import { Button } from '@/components/ui/button'
import { Input } from '@/components/ui/input'
import { Skeleton } from '@/components/ui/skeleton'

const queryClient = useQueryClient()

const { data: keys, isPending, isError, isFetching, refetch } = useQuery<ApiKey[]>({
  queryKey: ['api-keys'],
  queryFn: async () => {
    const res = await keysApi.list()
    if (!res.ok) throw new Error('Failed to fetch keys')
    return res.json()
  },
})

const count = computed(() => {
  const n = keys.value?.length
  return n === undefined ? undefined : `${n} ${n === 1 ? 'key' : 'keys'}`
})

function onKeysChanged() {
  void queryClient.invalidateQueries({ queryKey: ['api-keys'] })
  void queryClient.invalidateQueries({ queryKey: ADMIN_STATS_KEY })
}

const newKeyName = ref('')
const newKey = ref<{ id: number; name: string; value: string } | null>(null)
const createError = ref('')
const creating = ref(false)

async function createKey() {
  const name = newKeyName.value.trim()
  if (creating.value || !name) return
  createError.value = ''
  creating.value = true
  try {
    const res = await keysApi.create(name)
    const data = await res.json().catch(() => null)
    if (res.ok && data?.key) {
      newKey.value = { id: data.id, name, value: data.key }
      newKeyName.value = ''
      onKeysChanged()
    } else {
      createError.value = data?.error || 'Failed to create key'
    }
  } catch {
    createError.value = 'Failed to create key'
  } finally {
    creating.value = false
  }
}

const settingsFor = ref<ApiKey | null>(null)
const deleting = ref<ApiKey | null>(null)

function onDeleted(id: number) {
  deleting.value = null
  if (newKey.value?.id === id) newKey.value = null
  onKeysChanged()
}

/** The server sends UTC as "2026-12-22 09:30:00". */
const day = (timestamp: string) => timestamp.slice(0, 10)

const columns = 'lg:grid lg:grid-cols-[1.3fr_1fr_1fr_1fr_1.2fr_14.5rem] lg:gap-x-5'
</script>

<template>
  <PageHeader title="API keys" :detail="count">
    <template #actions>
      <RefreshButton :fetching="isFetching" @refresh="onKeysChanged" />
    </template>
  </PageHeader>

  <section aria-labelledby="create-key" class="lg:pt-1">
    <h2 id="create-key" class="mb-2.5 text-base font-bold">Create a key</h2>
    <form class="flex max-w-160 gap-2.5" @submit.prevent="createKey">
      <Input
        v-model="newKeyName"
        type="text"
        aria-label="Key name"
        placeholder="Key name, for example jellyfin-prod"
        required
        class="flex-1"
      />
      <Button type="submit" :disabled="creating">
        <Loader2 v-if="creating" class="animate-spin" />
        <Plus v-else />
        Create
      </Button>
    </form>
    <p v-if="createError" role="alert" class="mt-2 text-sm text-destructive">{{ createError }}</p>
    <NewKeyNotice
      v-if="newKey"
      :key="newKey.value"
      :name="newKey.name"
      :value="newKey.value"
      @dismiss="newKey = null"
    />
  </section>

  <section aria-labelledby="existing-keys" class="mt-6 md:mt-8.5">
    <h2 id="existing-keys" class="mb-2.5 text-base font-bold">Existing keys</h2>

    <div v-if="isPending" role="status" class="border-t border-input">
      <span class="sr-only">Loading keys...</span>
      <div v-for="row in 3" :key="row" class="flex h-17 items-center justify-between gap-5 border-b">
        <Skeleton class="h-4 w-36" />
        <Skeleton class="h-4 w-24" />
        <Skeleton class="h-9 w-40 max-md:w-24" />
      </div>
    </div>
    <LoadError
      v-else-if="isError && !keys"
      class="border-t border-input"
      message="Failed to load API keys"
      :busy="isFetching"
      @retry="refetch()"
    />
    <p v-else-if="!keys?.length" class="border-t border-input py-5 text-muted-foreground">No API keys yet.</p>
    <template v-else>
      <!-- Below lg, and to screen readers, each value carries its own label instead. -->
      <div
        aria-hidden="true"
        class="hidden h-9.5 items-center border-b border-input text-sm font-medium text-muted-foreground"
        :class="columns"
      >
        <span>Name</span><span>Starts with</span><span>Created</span><span>Last used</span><span>Image settings</span>
      </div>
      <ul class="border-input max-lg:border-t">
        <li
          v-for="key in keys"
          :key="key.id"
          data-testid="api-key"
          class="grid items-center gap-x-2.5 gap-y-0.5 border-b py-3 text-sm text-muted-foreground tabular-nums max-md:grid-cols-[minmax(0,1fr)_auto] md:max-lg:grid-cols-[minmax(0,1fr)_10rem_7.5rem_auto] md:max-lg:gap-x-4 lg:h-17 lg:py-0 lg:text-md lg:text-foreground"
          :class="columns"
        >
          <span class="min-w-0 truncate text-base font-semibold text-foreground" :title="key.name">{{ key.name }}</span>
          <code class="font-mono text-[0.93em] max-md:justify-self-end md:max-lg:col-start-1 md:max-lg:row-start-2 lg:text-sm">
            <span class="sr-only">Starts with </span>{{ key.key_prefix }}...</code>
          <span class="md:max-lg:col-start-2 md:max-lg:row-start-1" :title="`${key.created_at} UTC`">
            <span class="lg:sr-only">Created </span>{{ day(key.created_at) }}
          </span>
          <span
            class="max-md:justify-self-end md:max-lg:col-start-2 md:max-lg:row-start-2"
            :title="key.last_used_at ? `${key.last_used_at} UTC` : undefined"
          >
            <template v-if="key.last_used_at"><span class="lg:sr-only">Last used </span>{{ day(key.last_used_at) }}</template>
            <template v-else>Never used</template>
          </span>
          <span class="text-foreground-soft md:max-lg:col-start-3 md:max-lg:row-start-2">
            {{ key.has_custom_settings ? 'Own settings' : 'Global defaults' }}
          </span>
          <div class="flex justify-end gap-2 max-md:mt-1 md:max-lg:col-start-4 md:max-lg:row-span-2 md:max-lg:row-start-1">
            <Button variant="outline" class="text-foreground max-md:w-11 max-md:px-0" :aria-label="`Settings for ${key.name}`" @click="settingsFor = key">
              <SlidersHorizontal />
              <span class="max-md:hidden">Settings</span>
            </Button>
            <Button
              variant="destructive-outline"
              class="max-md:w-11 max-md:px-0"
              :aria-label="`Delete ${key.name}`"
              @click="deleting = key"
            >
              <Trash2 />
              <span class="max-md:hidden">Delete</span>
            </Button>
          </div>
        </li>
      </ul>
    </template>
  </section>

  <KeySettingsDialog v-if="settingsFor" :key="settingsFor.id" :api-key="settingsFor" @close="settingsFor = null" />
  <DeleteKeyDialog v-if="deleting" :api-key="deleting" @close="deleting = null" @deleted="onDeleted" />
</template>
