/** The texts that depend on where the server keeps its images. */
export interface StatsWording {
  /** The outcome of a request that needed no render. */
  hits: string
  hitRateDetail: string
  /** Follows the percentage of an image type. */
  kindHitRate: string
  cacheTitle: string
  /** Precedes the time of the figures. */
  cacheNote: string
  firstTitle: string
  firstNote: string
  firstEmpty: string
  lastTitle: string
  lastNote: string
  lastEmpty: string
  variantsNote: string
  noImagesTitle: string
  noImagesText: string
}

const WITH_FILES: StatsWording = {
  hits: 'From cache',
  hitRateDetail: 'Images served from cache',
  kindHitRate: 'hit rate',
  cacheTitle: 'Cache',
  cacheNote: '',
  firstTitle: 'First cached',
  firstNote: 'Images still in the cache, by UTC day',
  firstEmpty: 'No cached image was first made in the last 30 days.',
  lastTitle: 'Last rendered',
  lastNote: 'Images still in the cache, by UTC day. Not a count of all renders.',
  lastEmpty: 'No cached image was rendered in the last 30 days.',
  variantsNote: 'Cached images per title',
  noImagesTitle: 'No images cached yet.',
  noImagesText: 'They are counted here once they have been requested.',
}

/** The server only has images in memory for a while, and a CDN keeps them. It does record each one it makes. */
const EXTERNAL_CACHE_ONLY: StatsWording = {
  hits: 'From memory',
  hitRateDetail: 'Server memory only, without CDN hits',
  kindHitRate: 'memory hit rate',
  cacheTitle: 'Images on record',
  cacheNote: 'Images this server has made, whether or not the CDN still has them.',
  firstTitle: 'First rendered',
  firstNote: 'Images on record, by UTC day',
  firstEmpty: 'No image on record was first rendered in the last 30 days.',
  lastTitle: 'Last rendered',
  lastNote: 'Images on record, by UTC day. Not a count of all renders.',
  lastEmpty: 'No image on record was rendered in the last 30 days.',
  variantsNote: 'Images on record per title',
  noImagesTitle: 'No images on record yet.',
  noImagesText: 'They are counted here once this server has made them.',
}

/** `stats` is undefined while loading, and older servers don't send the fields. */
export function wordingFor(stats?: { external_cache_only?: boolean; cdn_stats?: boolean }): StatsWording {
  const wording = stats?.external_cache_only ? EXTERNAL_CACHE_ONLY : WITH_FILES
  if (!stats?.cdn_stats) return wording
  return { ...wording, hitRateDetail: `Server ${stats.external_cache_only ? 'memory' : 'cache'} only, see CDN below` }
}
