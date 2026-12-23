import { computed, ref, watch, type Ref } from 'vue'
import type { ImageRow } from './rows'

/** Selected rows of the visible page. Rows that leave the page are dropped; `resetOn` clears all. */
export function useSelection(rows: Ref<ImageRow[]>, resetOn: () => unknown) {
  const keys = ref(new Set<string>())

  const selected = computed(() => rows.value.filter((row) => keys.value.has(row.key)))
  const allState = computed<boolean | 'indeterminate'>(() => {
    if (!selected.value.length) return false
    return selected.value.length === rows.value.length || 'indeterminate'
  })

  function clear() {
    if (keys.value.size) keys.value = new Set()
  }

  function toggle(key: string, on: boolean) {
    const next = new Set(keys.value)
    if (on) next.add(key)
    else next.delete(key)
    keys.value = next
  }

  function toggleAll(on: boolean) {
    keys.value = new Set(on ? rows.value.map((row) => row.key) : [])
  }

  /** Keep only those selected rows that `keep` says to. */
  function retain(keep: (row: ImageRow) => boolean) {
    keys.value = new Set(selected.value.filter(keep).map((row) => row.key))
  }

  watch(resetOn, clear, { flush: 'sync' })
  watch(rows, () => {
    if (selected.value.length !== keys.value.size) keys.value = new Set(selected.value.map((row) => row.key))
  })

  return { keys, selected, allState, clear, toggle, toggleAll, retain }
}
