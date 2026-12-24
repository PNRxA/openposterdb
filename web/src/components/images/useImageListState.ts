import { computed, shallowRef, watch } from 'vue'
import { useRoute, useRouter, type LocationQuery } from 'vue-router'
import type { ImageListParams } from '@/lib/api'
import type { ImageKind } from '@/lib/cacheKey'
import { sizesFor } from './kinds'

export const PAGE_SIZE = 50
/** The server rejects longer searches. */
export const MAX_QUERY_LENGTH = 64

export const ID_TYPES = ['imdb', 'tmdb', 'tvdb'] as const
export const UPDATED_WITHIN = [1, 7, 30, 90] as const
export const SORTS = ['updated', 'created'] as const

export type IdType = (typeof ID_TYPES)[number]
export const ID_TYPE_LABELS: Record<IdType, string> = { imdb: 'IMDb', tmdb: 'TMDb', tvdb: 'TVDB' }
export type UpdatedWithin = (typeof UPDATED_WITHIN)[number]
export type SortField = (typeof SORTS)[number]
export type SortOrder = 'asc' | 'desc'
export type ListViewMode = 'list' | 'grid'

export interface ImageListState {
  page: number
  q: string
  idType: IdType | null
  size: NonNullable<ImageListParams['size']> | null
  updatedWithin: UpdatedWithin | null
  sort: SortField
  order: SortOrder
  view: ListViewMode
}

const DEFAULTS: ImageListState = {
  page: 1,
  q: '',
  idType: null,
  size: null,
  updatedWithin: null,
  sort: 'updated',
  order: 'desc',
  view: 'list',
}

const NAMES: Record<keyof ImageListState, string> = {
  page: 'page',
  q: 'q',
  idType: 'id_type',
  size: 'size',
  updatedWithin: 'updated_within',
  sort: 'sort',
  order: 'order',
  view: 'view',
}

function parse(query: LocationQuery, kind: ImageKind): ImageListState {
  const read = (key: keyof ImageListState) => {
    const raw = query[NAMES[key]]
    return (Array.isArray(raw) ? raw[0] : raw) ?? ''
  }
  // Unknown values fall back to the default instead of reaching the server.
  const pick = <T extends string | number, F>(options: readonly T[], raw: string, fallback: F) =>
    options.find((option) => String(option) === raw) ?? fallback

  const page = Number(read('page'))
  return {
    page: Number.isInteger(page) && page > 0 ? page : 1,
    q: read('q').trim().slice(0, MAX_QUERY_LENGTH),
    idType: pick(ID_TYPES, read('idType'), null),
    size: pick(sizesFor(kind), read('size'), null),
    updatedWithin: pick(UPDATED_WITHIN, read('updatedWithin'), null),
    sort: pick(SORTS, read('sort'), DEFAULTS.sort),
    order: pick(['asc', 'desc'] as const, read('order'), DEFAULTS.order),
    view: pick(['list', 'grid'] as const, read('view'), DEFAULTS.view),
  }
}

/** The router also matches other letter case and a trailing slash, but drops both on the next change. */
const normalize = (path: string) => path.toLowerCase().replace(/\/+$/, '')

/** Page, search, filters, sort and view of an image list, kept in the URL query. */
export function useImageListState(kind: ImageKind) {
  const route = useRoute()
  const router = useRouter()

  // While leaving, the route already points at the next page but this list is
  // still mounted; ignore that query so it doesn't trigger another request.
  const path = normalize(route.path)
  const query = shallowRef(route.query)
  watch(
    () => route.query,
    (next) => {
      if (normalize(route.path) === path) query.value = next
    },
    { flush: 'sync' },
  )

  const state = computed(() => parse(query.value, kind))

  /** Anything but a page or view change goes back to page 1. */
  function update(patch: Partial<ImageListState>, { replace = false } = {}) {
    if (normalize(route.path) !== path) return
    const next: LocationQuery = { ...route.query }
    const changes: Partial<ImageListState> = { ...patch }
    if (!('page' in patch) && Object.keys(patch).some((key) => key !== 'view')) changes.page = 1
    for (const [key, value] of Object.entries(changes) as [keyof ImageListState, string | number | null][]) {
      if (value === DEFAULTS[key] || value === null) delete next[NAMES[key]]
      else next[NAMES[key]] = String(value)
    }
    return router[replace ? 'replace' : 'push']({ query: next })
  }

  /** Refining a search replaces the history entry, so back leaves it in one step. */
  function setSearch(q: string) {
    if (q !== state.value.q) update({ q }, { replace: !!q && !!state.value.q })
  }

  function clearFilters() {
    update({ q: '', idType: null, size: null, updatedWithin: null })
  }

  const filterCount = computed(
    () => [state.value.idType, state.value.size, state.value.updatedWithin].filter((v) => v !== null).length,
  )
  const isFiltered = computed(() => filterCount.value > 0 || state.value.q !== '')

  const params = computed<ImageListParams>(() => {
    const { page, q, idType, size, updatedWithin, sort, order } = state.value
    return {
      page,
      page_size: PAGE_SIZE,
      q: q || undefined,
      id_type: idType ?? undefined,
      size: size ?? undefined,
      updated_within: updatedWithin ?? undefined,
      sort,
      order,
    }
  })

  return { state, params, update, setSearch, clearFilters, filterCount, isFiltered }
}
