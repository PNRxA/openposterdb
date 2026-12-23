<script setup lang="ts">
import { computed } from 'vue'
import RatingSourceList from '@/components/settings/RatingSourceList.vue'
import { Input } from '@/components/ui/input'
import { Label } from '@/components/ui/label'
import { Select, SelectContent, SelectItem, SelectTrigger, SelectValue } from '@/components/ui/select'
import type { ImageOptions } from './useImageOptions'

const props = defineProps<{
  opts: ImageOptions
  /** Leave out the options the URL builder has its own controls for. */
  secondaryOnly?: boolean
}>()

// Bound through a local name: the parent hands over its reactive state to edit.
const o = props.opts
const fields = computed(() => o.fields.filter((f) => !props.secondaryOnly || !f.primary))
</script>

<template>
  <div class="grid gap-x-8 gap-y-6" :class="secondaryOnly && 'lg:grid-cols-[minmax(0,1fr)_28rem]'">
    <div class="grid content-start gap-x-4 gap-y-4 grid-cols-[repeat(auto-fill,minmax(min(100%,11rem),1fr))]">
      <div v-for="f in fields" :key="f.id" class="grid min-w-0 content-start gap-1.5">
        <Label :for="f.id" class="font-semibold">{{ f.label }}</Label>
        <Select v-model="o.values[f.key]" :disabled="f.key === 'badge_style' && o.isPill">
          <SelectTrigger :id="f.id" class="w-full min-w-0">
            <SelectValue />
          </SelectTrigger>
          <SelectContent>
            <!-- Keyed by its label: reka-ui reads an option's text once, on
                 mount, so the closed trigger would keep the old default. -->
            <SelectItem :key="f.defaultLabel" value="default">{{ f.defaultLabel }}</SelectItem>
            <SelectItem v-for="opt in f.options" :key="opt.value" :value="opt.value">{{ opt.label }}</SelectItem>
          </SelectContent>
        </Select>
      </div>
      <template v-if="o.imageType === 'backdrop'">
        <div class="grid min-w-0 content-start gap-1.5">
          <Label for="free-edge-inset-x" class="font-semibold">Horizontal inset (%)</Label>
          <Input
            id="free-edge-inset-x"
            v-model="o.insets.x"
            type="number"
            min="0"
            max="50"
            :placeholder="`Default (${o.defaults?.backdrop_edge_inset_x ?? 0})`"
            title="Percent of the width, for left and right positions"
          />
        </div>
        <div class="grid min-w-0 content-start gap-1.5">
          <Label for="free-edge-inset-y" class="font-semibold">Vertical inset (%)</Label>
          <Input
            id="free-edge-inset-y"
            v-model="o.insets.y"
            type="number"
            min="0"
            max="50"
            :placeholder="`Default (${o.defaults?.backdrop_edge_inset_y ?? 0})`"
            title="Percent of the height, for top and bottom positions"
          />
        </div>
      </template>
    </div>

    <div role="group" aria-labelledby="free-sources-label">
      <p id="free-sources-label" class="font-semibold">Rating sources</p>
      <p class="mb-2.5 text-sm text-muted-foreground">Highest priority first. Switch off a source to leave it out.</p>
      <RatingSourceList v-model:order="o.ratingsOrder" v-model:excluded="o.ratingsExclude" />
    </div>
  </div>
</template>
