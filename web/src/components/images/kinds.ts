import { useQueryClient } from '@tanstack/vue-query'
import type { AdminStats } from '@/lib/api'
import { IMAGE_SIZE_LABELS, imageWidth, type ImageKind, type ImageSize } from '@/lib/cacheKey'
import { ADMIN_STATS_KEY } from '@/lib/useAdminStats'

export interface KindInfo {
  plural: string
  /** Sentence-case page title. */
  title: string
  path: string
  statKey: 'total_posters' | 'total_logos' | 'total_backdrops' | 'total_episodes'
  /** 16:9 thumbnails rather than 2:3. */
  wide: boolean
}

export const KINDS: Record<ImageKind, KindInfo> = {
  poster: { plural: 'posters', title: 'Posters', path: '/admin/posters', statKey: 'total_posters', wide: false },
  logo: { plural: 'logos', title: 'Logos', path: '/admin/logos', statKey: 'total_logos', wide: true },
  backdrop: { plural: 'backdrops', title: 'Backdrops', path: '/admin/backdrops', statKey: 'total_backdrops', wide: true },
  episode: { plural: 'episodes', title: 'Episodes', path: '/admin/episodes', statKey: 'total_episodes', wide: true },
}

/** "1 poster", "2,904 posters". */
export function countOf(n: number, kind: ImageKind): string {
  return `${n.toLocaleString()} ${n === 1 ? kind : KINDS[kind].plural}`
}

/** Total of one kind from the stats, or undefined while unknown. */
export function kindTotal(stats: AdminStats | undefined, kind: ImageKind): number | undefined {
  return stats?.[KINDS[kind].statKey]
}

/** Sizes that exist for a kind, smallest first. Posters and logos have no "small". */
export function sizesFor(kind: ImageKind): ImageSize[] {
  return (Object.keys(IMAGE_SIZE_LABELS) as ImageSize[]).filter((size) => imageWidth(kind, size) !== null)
}

/** Prefix of every list query of a kind, including the dashboard's recent lists. */
export function listKey(kind: ImageKind) {
  return ['admin', KINDS[kind].plural] as const
}

/** Refetch the given kinds' lists and the shared stats after images were added or removed. */
export function useInvalidateImages() {
  const queryClient = useQueryClient()
  return (...kinds: ImageKind[]) =>
    Promise.all([
      queryClient.invalidateQueries({ queryKey: ADMIN_STATS_KEY }),
      ...kinds.map((kind) => queryClient.invalidateQueries({ queryKey: listKey(kind) })),
    ])
}
