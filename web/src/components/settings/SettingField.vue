<script setup lang="ts">
import { computed } from 'vue'
import type { SaveSettingsPayload } from '@/lib/api'
import NumberStepper from '@/components/NumberStepper.vue'
import PositionPicker from '@/components/PositionPicker.vue'
import SegmentedControl from '@/components/SegmentedControl.vue'
import ToggleSwitch from '@/components/ToggleSwitch.vue'
import SettingRow from './SettingRow.vue'
import { resolve, type Field } from './fields'

const props = defineProps<{
  field: Field
  settings: SaveSettingsPayload
  /** Makes ids unique when several forms could share a page. */
  uid?: string
}>()

const emit = defineEmits<{ update: [patch: Partial<SaveSettingsPayload>] }>()

const name = computed(() => props.field.key.replace(/_/g, '-'))
const id = computed(() => (props.uid ? `${name.value}-${props.uid}` : name.value))
const label = computed(() => resolve(props.field.label, props.settings))
const isGroup = computed(() => props.field.control === 'position' || props.field.control === 'segmented')

const bindings = computed(() => ({
  'data-testid': name.value,
  'aria-describedby': `${id.value}-description`,
  disabled: props.field.disabled?.(props.settings) ?? false,
  ...(isGroup.value ? { 'aria-labelledby': `${id.value}-label` } : { id: id.value }),
}))

function set(value: string | number | boolean | undefined) {
  if (value !== undefined) emit('update', { [props.field.key]: value })
}
</script>

<template>
  <SettingRow
    :id="id"
    :label="label"
    :description="resolve(field.description, settings)"
    :group="isGroup"
    :stack="field.control === 'segmented' ? 'touch' : field.control === 'position' ? 'phone' : undefined"
  >
    <PositionPicker
      v-if="field.control === 'position'"
      v-bind="bindings"
      :show-name="false"
      :model-value="settings[field.key]"
      @update:model-value="set"
    />
    <SegmentedControl
      v-else-if="field.control === 'segmented'"
      v-bind="bindings"
      class="shrink-0"
      full-width="touch"
      :options="field.options"
      :model-value="settings[field.key]"
      @update:model-value="set"
    />
    <NumberStepper
      v-else-if="field.control === 'stepper'"
      v-bind="bindings"
      :max="field.max"
      :label="label.toLowerCase()"
      :model-value="settings[field.key]"
      @update:model-value="set"
    />
    <ToggleSwitch v-else v-bind="bindings" :model-value="settings[field.key]" @update:model-value="set" />
  </SettingRow>
</template>
