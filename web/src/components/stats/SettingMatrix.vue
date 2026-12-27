<script setup lang="ts">
import { computed } from 'vue'
import type { SettingPairs } from '@/lib/api'
import { settingName } from './settings'
import StatsPanel from './StatsPanel.vue'

/** Of the requests that choose one setting, how many choose each other one too. */
const props = defineProps<{ stats: SettingPairs }>()

const together = computed(() => {
  const counts = new Map<string, { both: number; own: number }>()
  for (const { a, b, requests: both, a_requests, b_requests } of props.stats.setting_pairs) {
    counts.set(`${a.setting} ${b.setting}`, { both, own: a_requests })
    counts.set(`${b.setting} ${a.setting}`, { both, own: b_requests })
  }
  return counts
})

/** Whole numbers, but never 0% or 100% for what isn't. */
function share(part: number, whole: number): string {
  const rounded = Math.round((part / whole) * 100)
  if (!rounded) return '<1%'
  return rounded === 100 && part < whole ? '>99%' : `${rounded}%`
}

const rows = computed(() =>
  props.stats.settings.map(({ setting, requests }) => ({
    key: setting,
    name: settingName(setting),
    requests,
    cells: props.stats.settings.map((other) => {
      const key = other.setting
      if (key === setting) return { key, text: '', hidden: 'Same setting', title: undefined, style: undefined }
      const names = `${settingName(setting)} and ${settingName(key)}`
      const pair = together.value.get(`${setting} ${key}`)
      if (!pair) return { key, text: '–', hidden: 'Not applicable', title: `No image type has both ${names}`, style: undefined }
      const { both, own } = pair
      return {
        key,
        text: both ? share(both, own) : '',
        hidden: both ? '' : '0%',
        title: `${both.toLocaleString()} of ${own.toLocaleString()} requests that change ${settingName(setting)} also change ${settingName(key)}`,
        // Light enough at its strongest for the text on it.
        style: both ? { background: `color-mix(in oklab, var(--chart-1) ${6 + (both / own) * 44}%, var(--background))` } : undefined,
      }
    }),
  })),
)
</script>

<template>
  <StatsPanel
    title="Settings used together"
    note="Read each row across: of the requests that change the setting on the left, the share that also changes the one above. Only image types that have both settings count, and a dash means there are none. A stronger blue is more."
  >
    <p v-if="rows.length < 2" class="py-2 text-sm text-muted-foreground">Fewer than two settings were changed in this period.</p>
    <!-- Scrolls inside, so it can be reached with the keyboard. Relative, or the hidden texts would widen the page. -->
    <div v-else tabindex="0" role="region" aria-label="Settings used together" class="relative overflow-x-auto" data-testid="matrix">
      <table class="border-separate border-spacing-0.5 text-xs tabular-nums">
        <thead>
          <tr>
            <th scope="col" class="sticky left-0 z-10 bg-background pr-2 pb-1 text-left align-bottom font-medium text-muted-foreground">Requests with</th>
            <th v-for="row in rows" :key="row.key" scope="col" class="h-36 pb-1 align-bottom font-normal">
              <span class="mx-auto block rotate-180 text-left whitespace-nowrap [writing-mode:vertical-rl]">{{ row.name }}</span>
            </th>
          </tr>
        </thead>
        <tbody>
          <tr v-for="row in rows" :key="row.key">
            <th scope="row" class="sticky left-0 z-10 bg-background pr-2 text-left font-normal max-sm:max-w-30 sm:whitespace-nowrap">
              {{ row.name }} <span class="text-muted-foreground">{{ row.requests.toLocaleString() }}</span>
            </th>
            <td
              v-for="cell in row.cells"
              :key="cell.key"
              class="h-8 min-w-11 rounded-[2px] text-center"
              :class="cell.hidden === 'Same setting' ? 'bg-border/50' : cell.hidden && 'bg-muted text-muted-foreground'"
              :style="cell.style"
              :title="cell.title"
            >
              <span v-if="cell.hidden" class="sr-only">{{ cell.hidden }}</span><span :aria-hidden="!!cell.hidden">{{ cell.text }}</span>
            </td>
          </tr>
        </tbody>
      </table>
    </div>
  </StatsPanel>
</template>
