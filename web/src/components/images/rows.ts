import type { ImageMeta } from '@/lib/api'
import {
  describeCacheKey,
  IMAGE_SIZE_LABELS,
  imageWidth,
  parseCacheKey,
  type ImageKind,
} from '@/lib/cacheKey'

/** One cached variant, ready for display. Unknown facts are null. */
export interface ImageRow {
  key: string
  idType: string
  /** The cache key without the ID type; what a variant purge expects. */
  value: string
  titleId: string
  badges: string | null
  badgeDetail: string | null
  size: string | null
  width: string | null
  releaseDate: string | null
  createdAt: number
  updatedAt: number
  /** False: the server would have to make the image again. Undefined: it has files. */
  inMemory?: boolean
}

export function toRow(kind: ImageKind, item: ImageMeta): ImageRow {
  const slash = item.cache_key.indexOf('/')
  const parsed = parseCacheKey(item.cache_key)
  const { summary, detail } = describeCacheKey(parsed)
  const width = imageWidth(kind, parsed.imageSize)
  return {
    key: item.cache_key,
    idType: slash === -1 ? '' : item.cache_key.slice(0, slash),
    value: item.cache_key.slice(slash + 1),
    titleId: parsed.titleId,
    badges: summary || null,
    badgeDetail: detail || null,
    size: parsed.imageSize && IMAGE_SIZE_LABELS[parsed.imageSize],
    width: width === null ? null : `${width} px wide`,
    releaseDate: item.release_date,
    createdAt: item.created_at,
    updatedAt: item.updated_at,
    inMemory: item.in_memory,
  }
}

export const CDN_KEEPS_COPIES = 'The CDN keeps its old copies until they expire or are purged there.'

/** To add to a text about removing images; empty when the server has the image files itself. */
export function cdnNote(rows: readonly ImageRow[]): string {
  return rows.some((row) => row.inMemory !== undefined) ? ` ${CDN_KEEPS_COPIES}` : ''
}

/** The ID for tight spots: "S1E2" already says that it is an episode. */
export function shortId(row: ImageRow): string {
  return row.titleId.replace(/^episode-/, '')
}

/** The image helpers put a cache key into the path as is; make its value URL-safe. */
export function encodeKey(cacheKey: string): string {
  const slash = cacheKey.indexOf('/')
  return `${cacheKey.slice(0, slash + 1)}${encodeURIComponent(cacheKey.slice(slash + 1))}`
}

export function relativeTime(epoch: number): string {
  const diff = Date.now() / 1000 - epoch
  if (diff < 60) return 'just now'
  if (diff < 3600) return `${Math.floor(diff / 60)}m ago`
  if (diff < 86400) return `${Math.floor(diff / 3600)}h ago`
  return `${Math.floor(diff / 86400)}d ago`
}

/** Local calendar day as YYYY-MM-DD, matching how release dates are written. */
export function isoDay(epoch: number): string {
  const d = new Date(epoch * 1000)
  const pad = (n: number) => String(n).padStart(2, '0')
  return `${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())}`
}

export function fullTime(epoch: number): string {
  return new Date(epoch * 1000).toLocaleString()
}
