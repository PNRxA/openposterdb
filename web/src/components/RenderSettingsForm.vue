<script setup lang="ts">
import { computed } from 'vue'
import SettingField from '@/components/settings/SettingField.vue'
import SettingGroup from '@/components/settings/SettingGroup.vue'
import SettingRow from '@/components/settings/SettingRow.vue'
import RatingSourceList from '@/components/settings/RatingSourceList.vue'
import PreviewPane from '@/components/settings/PreviewPane.vue'
import StatusNote from '@/components/StatusNote.vue'
import ToggleSwitch from '@/components/ToggleSwitch.vue'
import { Select, SelectContent, SelectItem, SelectTrigger, SelectValue } from '@/components/ui/select'
import { Tabs, TabsContent, TabsList, TabsTrigger } from '@/components/ui/tabs'
import { FIELD_GROUPS } from '@/components/settings/fields'
import {
  PREVIEW_ARGS,
  TAB_LABELS,
  ratingsLimit,
  type ImageKind,
  type PreviewFetcher,
  type RenderSettings,
  type SettingsTab,
} from '@/components/settings/model'
import { usePreviews, type FetchPreview } from '@/components/settings/usePreviews'
import { useSettingsAutosave } from '@/components/settings/useSettingsAutosave'
import type { SaveSettingsPayload } from '@/lib/api'
import { LANGUAGES } from '@/lib/constants'

/**
 * Tabbed image settings with a live preview, saved as they are changed. Used
 * for the global defaults, a key's self-service page and, with
 * `layout="dialog"`, a key's settings dialog. The parent owns the heading and
 * the reset button, and reads the exposed state for them.
 */
const props = withDefaults(
  defineProps<{
    settings: RenderSettings
    uid?: string
    /** `dialog` scrolls inside its container instead of with the page. */
    layout?: 'page' | 'dialog'
    loadSettings: () => Promise<RenderSettings | null>
    saveSettings: (changes: Partial<SaveSettingsPayload>) => Promise<RenderSettings | string>
    resetSettings?: () => Promise<boolean>
    fetchPreview: PreviewFetcher<'poster'>
    /** A type without a fetcher gets no tab. */
    fetchLogoPreview?: PreviewFetcher<'logo'>
    fetchBackdropPreview?: PreviewFetcher<'backdrop'>
    fetchEpisodePreview?: PreviewFetcher<'episode'>
  }>(),
  { layout: 'page' },
)

const tab = defineModel<SettingsTab>('tab', { default: 'general' })

defineSlots<{
  /** Contents of an extra Server tab. Without it there is no such tab. */
  server?: () => unknown
}>()

const kinds = computed<ImageKind[]>(() => [
  'poster',
  ...(props.fetchLogoPreview ? (['logo'] as const) : []),
  ...(props.fetchBackdropPreview ? (['backdrop'] as const) : []),
  ...(props.fetchEpisodePreview ? (['episode'] as const) : []),
])

const { edit, current, saving, status, error, reset } = useSettingsAutosave(props)

// The General and Server tabs have no image of their own; General shows the poster.
const previewKind = computed<ImageKind>(() => kinds.value.find((k) => k === tab.value) ?? 'poster')

const fetchPreview: FetchPreview = (kind, s) => {
  switch (kind) {
    case 'poster':
      return props.fetchPreview(...PREVIEW_ARGS.poster(s))
    case 'logo':
      return props.fetchLogoPreview!(...PREVIEW_ARGS.logo(s))
    case 'backdrop':
      return props.fetchBackdropPreview!(...PREVIEW_ARGS.backdrop(s))
    case 'episode':
      return props.fetchEpisodePreview!(...PREVIEW_ARGS.episode(s))
  }
}
const { states: previews, fail: previewFailed } = usePreviews(edit, previewKind, fetchPreview)

const split = (keys: string) => (keys ? keys.split(',') : [])
const order = computed({
  get: () => split(edit.ratings_order),
  set: (keys) => (edit.ratings_order = keys.join(',')),
})
const excluded = computed({
  get: () => split(edit.ratings_exclude),
  set: (keys) => (edit.ratings_exclude = keys.join(',')),
})

const inputId = (name: string) => (props.uid ? `${name}-${props.uid}` : name)

defineExpose({
  saving,
  isDefault: computed(() => !!current.value.is_default),
  reset,
})
</script>

<template>
  <Tabs v-model="tab" class="min-h-0 flex-1">
    <TabsList class="page-x max-md:gap-3" aria-label="Settings sections">
      <TabsTrigger value="general">{{ TAB_LABELS.general }}</TabsTrigger>
      <TabsTrigger v-for="kind in kinds" :key="kind" :value="kind">{{ TAB_LABELS[kind] }}</TabsTrigger>
      <TabsTrigger v-if="$slots.server" value="server">{{ TAB_LABELS.server }}</TabsTrigger>
    </TabsList>

    <!-- Hidden rather than removed on the Server tab: a save may still be running. -->
    <div
      v-show="tab !== 'server'"
      class="flex-1 md:grid"
      :class="
        layout === 'dialog'
          ? 'min-h-0 overflow-y-auto md:grid-cols-[minmax(0,1fr)_16rem] lg:grid-cols-[minmax(0,1fr)_21rem]'
          : 'md:grid-cols-[minmax(0,1fr)_18rem] xl:grid-cols-[minmax(0,1fr)_29.5rem] wide:grid-cols-[minmax(0,1fr)_38rem]'
      "
    >
      <aside
        aria-label="Preview"
        class="bg-muted max-md:sticky max-md:top-0 max-md:z-20 max-md:border-b md:col-start-2 md:row-start-1 md:border-l"
      >
        <PreviewPane
          :kind="previewKind"
          :state="previews[previewKind]"
          :limit="ratingsLimit(previewKind, edit)"
          @loaded="previews[previewKind].decoding = false"
          @failed="previewFailed(previewKind)"
        >
          <template #status>
            <StatusNote :status="status" :error="error" data-testid="save-status" />
          </template>
        </PreviewPane>
      </aside>

      <!-- The scroll margin keeps a control reached with Tab clear of the phone strip. -->
      <div
        class="page-x min-w-0 pb-6 max-md:[&_button]:scroll-mt-[min(14rem,40dvh)] max-md:[&_input]:scroll-mt-[min(14rem,40dvh)] md:col-start-1 md:row-start-1"
        :class="layout === 'page' && 'wide:pt-1.5'"
      >
        <TabsContent value="general">
          <div :class="layout === 'page' && 'wide:grid wide:grid-cols-2 wide:items-start wide:gap-x-14'">
            <SettingGroup title="Image source">
              <SettingRow
                :id="inputId('lang')"
                label="Language"
                description="Best effort. Falls back to English if unavailable."
              >
                <Select :model-value="edit.lang" @update:model-value="edit.lang = $event as string">
                  <SelectTrigger
                    :id="inputId('lang')"
                    :aria-describedby="`${inputId('lang')}-description`"
                    size="sm"
                    class="max-w-[55%] shrink-0"
                    data-testid="lang-select"
                  >
                    <SelectValue placeholder="Select language" />
                  </SelectTrigger>
                  <SelectContent align="end">
                    <SelectItem v-for="lang in LANGUAGES" :key="lang.code" :value="lang.code">
                      {{ lang.code }} - {{ lang.name }}
                    </SelectItem>
                  </SelectContent>
                </Select>
              </SettingRow>
              <SettingRow
                v-if="current.fanart_available"
                :id="inputId('fanart')"
                label="Prefer Fanart.tv"
                description="Use Fanart.tv as the image source."
              >
                <ToggleSwitch
                  :id="inputId('fanart')"
                  :aria-describedby="`${inputId('fanart')}-description`"
                  data-testid="fanart"
                  :model-value="edit.image_source === 'f'"
                  @update:model-value="edit.image_source = $event ? 'f' : 't'"
                />
              </SettingRow>
            </SettingGroup>
            <SettingGroup title="Rating order" :class="layout === 'page' && 'wide:border-t-0!'">
              <p class="pb-3 text-xs leading-snug text-muted-foreground">
                Higher sources have priority. Switch one off to exclude it and free its slot for the next.
              </p>
              <RatingSourceList v-model:order="order" v-model:excluded="excluded" />
              <div class="border-t">
                <SettingRow
                  :id="inputId('letterboxd-ten-point')"
                  label="Letterboxd out of 10"
                  description="Show 3.6 as 7.2, on the same scale as IMDb."
                >
                  <ToggleSwitch
                    :id="inputId('letterboxd-ten-point')"
                    v-model="edit.letterboxd_ten_point"
                    :aria-describedby="`${inputId('letterboxd-ten-point')}-description`"
                    data-testid="letterboxd-ten-point"
                  />
                </SettingRow>
              </div>
            </SettingGroup>
          </div>
        </TabsContent>

        <TabsContent v-for="kind in kinds" :key="kind" :value="kind">
          <div :class="layout === 'page' && 'wide:grid wide:grid-cols-2 wide:items-start wide:gap-x-14'">
            <div v-for="(column, name) in FIELD_GROUPS[kind]" :key="name" :class="['border-input', layout === 'page' ? 'max-wide:not-first:border-t' : 'not-first:border-t']">
              <SettingGroup v-for="group in column" :key="group.title" :title="group.title">
                <template v-for="field in group.fields" :key="field.key">
                  <SettingField
                    v-if="field.visible?.(edit) ?? true"
                    :field="field"
                    :settings="edit"
                    :uid="uid"
                    @update="Object.assign(edit, $event)"
                  />
                </template>
              </SettingGroup>
            </div>
          </div>
        </TabsContent>
      </div>
    </div>

    <TabsContent v-if="$slots.server" value="server" class="page-x">
      <slot name="server" />
    </TabsContent>
  </Tabs>
</template>
