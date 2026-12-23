import { describe, expect, it, vi } from 'vitest'
import { mount } from '@vue/test-utils'
import { QueryClient, VueQueryPlugin } from '@tanstack/vue-query'
import BulkPurgeDialog from '@/components/images/BulkPurgeDialog.vue'
import ClearAllDialog from '@/components/images/ClearAllDialog.vue'
import PurgeDialog from '@/components/images/PurgeDialog.vue'
import RefetchDialog from '@/components/images/RefetchDialog.vue'
import { CDN_KEEPS_COPIES, toRow } from '@/components/images/rows'

const slot = { template: '<div><slot /></div>' }
const global = {
  plugins: [[VueQueryPlugin, { queryClient: new QueryClient() }]] as [[typeof VueQueryPlugin, object]],
  stubs: { Dialog: slot, DialogContent: slot, DialogHeader: slot, DialogTitle: slot, DialogDescription: slot, Button: slot },
}
const rowWith = (in_memory?: boolean) =>
  toRow('poster', { cache_key: 'imdb/tt1@i.zm', release_date: null, created_at: 1, updated_at: 1, in_memory })
const base = { kind: 'poster' as const, open: true, deleteFn: vi.fn(), fetchFn: vi.fn(), clearAllFn: vi.fn() }

describe.each([
  ['purge', (row: ReturnType<typeof rowWith>) => mount(PurgeDialog, { props: { ...base, row }, global })],
  ['bulk purge', (row: ReturnType<typeof rowWith>) => mount(BulkPurgeDialog, { props: { ...base, rows: [row] }, global })],
  ['refetch', (row: ReturnType<typeof rowWith>) => mount(RefetchDialog, { props: { ...base, rows: [row] }, global })],
  ['clear', (row: ReturnType<typeof rowWith>) => mount(ClearAllDialog, { props: { ...base, rows: [row] }, global })],
])('%s dialog', (_, mountWith) => {
  it.each([true, false])('says that the CDN keeps its copies (in memory: %s)', (inMemory) => {
    expect(mountWith(rowWith(inMemory)).text()).toMatch(new RegExp(`request(ed)?\\. ${CDN_KEEPS_COPIES}`))
  })

  it('does not mention a CDN when the server has the files', () => {
    expect(mountWith(rowWith()).text()).not.toContain('CDN')
  })
})
