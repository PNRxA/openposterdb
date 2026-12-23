<script setup lang="ts">
import { computed } from 'vue'
import { Loader2 } from 'lucide-vue-next'
import { TAB_LABELS, type ImageKind } from './model'
import type { PreviewState } from './usePreviews'

const props = defineProps<{ kind: ImageKind; state: PreviewState; limit: number }>()
const emit = defineEmits<{ loaded: []; failed: [] }>()

const NUMBERS = ['no', 'one', 'two', 'three', 'four', 'five', 'six', 'seven', 'eight', 'nine', 'ten']

const loading = computed(() => props.state.fetching || props.state.decoding)
const caption = computed(() => {
  if (props.limit === 0) return 'No ratings'
  const count = NUMBERS[props.limit] ?? props.limit
  return `Up to ${count} ${props.limit === 1 ? 'rating' : 'ratings'}, in your order`
})
</script>

<template>
  <!-- A strip that sticks to the top on phones, a column that follows the scroll from md. -->
  <div
    class="grid grid-cols-[auto_minmax(0,1fr)] grid-rows-[1fr_auto_auto_1fr] gap-x-4 px-(--page-x) py-3 md:sticky md:top-0 md:grid-cols-[1fr_auto] md:grid-rows-none md:px-5 md:py-4.5 xl:px-8 wide:px-12"
  >
    <h2 class="text-md font-semibold max-md:sr-only">Preview</h2>
    <div class="min-w-0 max-md:col-start-2 max-md:row-start-3"><slot name="status" /></div>
    <div
      class="relative max-md:col-start-1 max-md:row-span-4 max-md:row-start-1 md:col-span-2 md:mx-auto md:mt-3 md:w-full"
      :class="kind === 'poster' ? 'w-[min(7.75rem,18dvh)] md:max-w-[calc((100dvh-19rem)*2/3)]' : 'w-[min(11.25rem,45dvh)]'"
      :aria-busy="loading"
    >
      <img
        v-show="state.src && !state.error"
        :key="kind"
        :src="state.src || undefined"
        :alt="`${TAB_LABELS[kind]} preview`"
        class="w-full rounded-sm"
        :class="kind === 'logo' && 'bg-neutral-900'"
        @load="emit('loaded')"
        @error="emit('failed')"
      />
      <div
        v-if="!state.src || state.error"
        class="grid place-items-center rounded-sm bg-border/60 p-3 text-center text-sm text-muted-foreground"
        :class="kind === 'poster' ? 'aspect-2/3' : 'aspect-video'"
      >
        <p v-if="state.error" role="alert">Failed to load the preview</p>
      </div>
      <div v-if="loading" class="absolute inset-0 grid place-items-center">
        <span class="rounded-full bg-background/90 p-2 shadow-sm"><Loader2 class="size-5 animate-spin" aria-hidden="true" /></span>
      </div>
    </div>
    <p class="text-sm text-muted-foreground max-md:col-start-2 max-md:row-start-2 md:col-span-2 md:mt-3 md:text-center">
      {{ caption }}
    </p>
  </div>
</template>
