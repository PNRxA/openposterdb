<script setup lang="ts">
import { computed, nextTick, ref } from 'vue'
import { ArrowDown, ArrowUp } from 'lucide-vue-next'
import ToggleSwitch from '@/components/ToggleSwitch.vue'
import { ALL_RATING_SOURCES } from '@/lib/constants'

/** Every source key, most preferred first. */
const order = defineModel<string[]>('order', { required: true })
/** Keys of the sources that are switched off. */
const excluded = defineModel<string[]>('excluded', { required: true })

const ICONS: Record<string, string> = {
  imdb: 'imdb',
  tmdb: 'tmdb',
  rt: 'Rotten_Tomatoes_critic_certified_fresh',
  rta: 'Rotten_Tomatoes_positive_audience',
  mc: 'metacritic',
  trakt: 'trakt',
  lb: 'letterboxd',
  mal: 'mal',
  mdblist: 'mdblist',
  ebert: 'ebert',
}

const sources = computed(() =>
  order.value.map((key) => ({
    key,
    label: ALL_RATING_SOURCES.find((s) => s.key === key)?.label ?? key,
    on: !excluded.value.includes(key),
  })),
)

const list = ref<HTMLElement>()
const announcement = ref('')

async function move(from: number, step: -1 | 1) {
  const to = from + step
  const { label } = sources.value[from]!
  const next = [...order.value]
  const [key] = next.splice(from, 1)
  next.splice(to, 0, key!)
  order.value = next
  announcement.value = `${label}, position ${to + 1} of ${next.length}`
  // Moving the row in the page drops focus. At either end the button that was
  // pressed is disabled, so the other one takes it.
  await nextTick()
  const row = list.value?.querySelector(`[data-source="${key}"]`)
  const [up, down] = row?.querySelectorAll<HTMLButtonElement>('[data-move]') ?? []
  const pressed = step < 0 ? up : down
  ;(pressed?.disabled ? (step < 0 ? down : up) : pressed)?.focus()
}

function setIncluded(key: string, on: boolean) {
  const off = new Set(excluded.value)
  if (on) off.delete(key)
  else off.add(key)
  // Canonical order, so the saved value does not depend on the order of clicks.
  excluded.value = ALL_RATING_SOURCES.map((s) => s.key).filter((k) => off.has(k))
}
</script>

<template>
  <ol ref="list" data-testid="rating-sources" class="border-t">
    <li
      v-for="(source, index) in sources"
      :key="source.key"
      :data-source="source.key"
      class="flex min-h-12 items-center not-first:border-t lg:min-h-10 wide:min-h-11"
    >
      <span class="w-6.5 shrink-0 text-sm text-muted-foreground tabular-nums">{{ index + 1 }}</span>
      <span class="w-10 shrink-0" :class="!source.on && 'opacity-40'">
        <img
          v-if="ICONS[source.key]"
          :src="`/icons/official/${ICONS[source.key]}.webp`"
          alt=""
          class="h-5.5 w-6.5 object-contain"
        />
      </span>
      <span
        data-source-label
        class="min-w-0 flex-1 text-sm font-[550] md:text-md"
        :class="!source.on && 'text-muted-foreground line-through'"
      >{{ source.label }}</span>
      <button
        type="button"
        data-move
        class="grid size-11 shrink-0 place-items-center rounded-md text-muted-foreground transition-colors hover:bg-accent hover:text-foreground disabled:pointer-events-none disabled:opacity-35 lg:size-8"
        :disabled="index === 0"
        :aria-label="`Move ${source.label} up`"
        @click="move(index, -1)"
      >
        <ArrowUp class="size-4.25" aria-hidden="true" />
      </button>
      <button
        type="button"
        data-move
        class="grid size-11 shrink-0 place-items-center rounded-md text-muted-foreground transition-colors hover:bg-accent hover:text-foreground disabled:pointer-events-none disabled:opacity-35 lg:size-8"
        :disabled="index === sources.length - 1"
        :aria-label="`Move ${source.label} down`"
        @click="move(index, 1)"
      >
        <ArrowDown class="size-4.25" aria-hidden="true" />
      </button>
      <ToggleSwitch
        class="ml-2 md:ml-3.5"
        :model-value="source.on"
        :aria-label="`Show ${source.label}`"
        :data-testid="`source-${source.key}`"
        @update:model-value="(on) => setIncluded(source.key, !!on)"
      />
    </li>
  </ol>
  <p class="sr-only" aria-live="polite">{{ announcement }}</p>
</template>
