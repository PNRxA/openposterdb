<script setup lang="ts">
import { computed } from 'vue'
import type { SettingPairs } from '@/lib/api'
import { settingName } from './settings'
import StatsPanel from './StatsPanel.vue'

/** Of the requests that choose one setting, how many choose each other one too. */
const props = defineProps<{ stats: SettingPairs }>()

const together = computed(() => {
  const counts = new Map<string, number>()
  for (const { a, b, requests } of props.stats.setting_pairs) {
    counts.set(`${a.setting} ${b.setting}`, requests)
    counts.set(`${b.setting} ${a.setting}`, requests)
  }
  return counts
})

const rows = computed(() =>
  props.stats.settings.map(({ setting, requests }) => ({
    key: setting,
    name: settingName(setting),
    requests,
    cells: props.stats.settings.map((other) => {
      if (other.setting === setting) return { key: other.setting, self: true, text: '', title: undefined, style: undefined }
      const both = together.value.get(`${setting} ${other.setting}`) ?? 0
      return {
        key: other.setting,
        self: false,
        text: both ? `${Math.round((both / requests) * 100) || '<1'}%` : '',
        title: `${both.toLocaleString()} of ${requests.toLocaleString()} requests with ${settingName(setting)} also set ${settingName(other.setting)}`,
        // Light enough at its strongest for the text on it.
        style: both ? { background: `color-mix(in oklab, var(--chart-1) ${6 + (both / requests) * 44}%, var(--background))` } : undefined,
      }
    }),
  })),
)
</script>

<template>
  <StatsPanel
    title="Settings used together"
    note="Read each row across: of the requests that choose the setting on the left, the share that also chooses the one above. Darker is more."
  >
    <p v-if="rows.length < 2" class="py-2 text-sm text-muted-foreground">Fewer than two settings were chosen in this period.</p>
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
              :class="cell.self ? 'bg-border/50' : !cell.text && 'bg-muted'"
              :style="cell.style"
              :title="cell.title"
            >
              <span v-if="cell.self || !cell.text" class="sr-only">{{ cell.self ? 'Same setting' : '0%' }}</span>{{ cell.text }}
            </td>
          </tr>
        </tbody>
      </table>
    </div>
  </StatsPanel>
</template>
