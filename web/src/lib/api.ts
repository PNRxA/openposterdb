import type { ImageKind } from '@/lib/cacheKey'
import { useAuthStore } from '@/stores/auth'

const BASE_URL = import.meta.env.VITE_API_URL || ''

let _onAuthFailure: (() => void) | null = null

export function setOnAuthFailure(callback: () => void) {
  _onAuthFailure = callback
}

function send(path: string, options: RequestInit, token: string | null): Promise<Response> {
  const headers = new Headers(options.headers)
  if (token) headers.set('Authorization', `Bearer ${token}`)
  if (options.body && !headers.has('Content-Type')) headers.set('Content-Type', 'application/json')
  return fetch(`${BASE_URL}${path}`, { ...options, headers, credentials: 'include' })
}

async function request(path: string, options: RequestInit = {}): Promise<Response> {
  const auth = useAuthStore()
  const sent = auth.token
  const res = await send(path, options, sent)
  if (res.status !== 401 || !sent) return res

  // Another request may have replaced the token while this one was under way;
  // then only the retry is left to do.
  if (auth.token === sent) {
    const refreshed = await auth.refresh()
    // Requests that fail together share one refresh. Only the first signs out.
    if (!refreshed && auth.token === sent) {
      auth.logout()
      _onAuthFailure?.()
    }
  }
  return auth.token ? send(path, options, auth.token) : res
}

export async function get(path: string): Promise<Response> {
  return request(path)
}

export async function post(path: string, body?: unknown): Promise<Response> {
  return request(path, {
    method: 'POST',
    body: body ? JSON.stringify(body) : undefined,
  })
}

export async function patch(path: string, body?: unknown): Promise<Response> {
  return request(path, {
    method: 'PATCH',
    body: body ? JSON.stringify(body) : undefined,
  })
}

export async function del(path: string): Promise<Response> {
  return request(path, { method: 'DELETE' })
}

export interface SaveSettingsPayload {
  image_source: string
  lang: string
  textless: boolean
  ratings_limit: number
  ratings_order: string
  ratings_exclude: string
  poster_position: string
  logo_ratings_limit: number
  backdrop_ratings_limit: number
  poster_badge_style: string
  logo_badge_style: string
  backdrop_badge_style: string
  poster_label_style: string
  logo_label_style: string
  backdrop_label_style: string
  poster_badge_direction: string
  poster_badge_split: boolean
  poster_fit: string
  poster_badge_size: string
  logo_badge_size: string
  backdrop_badge_size: string
  backdrop_position: string
  backdrop_badge_direction: string
  backdrop_edge_inset_x: number
  backdrop_edge_inset_y: number
  episode_ratings_limit: number
  episode_badge_style: string
  episode_label_style: string
  episode_badge_size: string
  episode_position: string
  episode_badge_direction: string
  episode_blur: boolean
  poster_badge_shape: string
  logo_badge_shape: string
  backdrop_badge_shape: string
  episode_badge_shape: string
  poster_badge_background: string
  logo_badge_background: string
  backdrop_badge_background: string
  episode_badge_background: string
  poster_font_size: string
  logo_font_size: string
  backdrop_font_size: string
  episode_font_size: string
  letterboxd_ten_point: boolean
}

/** `GET /api/admin/stats`. The per-type totals are absent on older servers. */
export interface AdminStats {
  total_images: number
  total_api_keys: number
  mem_cache_entries: number
  id_cache_entries: number
  ratings_cache_entries: number
  image_mem_cache_mb: number
  total_posters?: number
  total_logos?: number
  total_backdrops?: number
  total_episodes?: number
}

/** How many images have a setting. */
export interface ValueCount {
  value: string
  count: number
}

/** `GET /api/admin/stats/cache`. The server keeps the figures for about 5 minutes. */
export interface CacheStats {
  /** The server has images in memory only, and a CDN keeps them. Absent on older servers. */
  external_cache_only?: boolean
  generated_at: number
  by_kind: Record<ImageKind, number>
  /** The last 30 days, oldest first. Only counts images that are still cached, or on record.
   *  `updated` are those of `last_rendered` that replaced an earlier render. */
  daily: { date: string; first_cached: number; last_rendered: number; updated: number }[]
  breakdowns: Record<'id_type' | 'image_size' | 'language' | 'badge_style' | 'image_source', ValueCount[]>
  /** Images whose key doesn't record all settings. Of the breakdowns, only `id_type` has them. */
  unparsed_images: number
  top_titles: { id_type: string; id_value: string; variants: number }[]
  /** These and `ratings` are from the index of titles looked up, which can outlive their images. */
  decades: { decade: number; titles: number }[]
  titles_without_date: number
  ratings: { titles: number; sources: { source: string; titles: number }[] }
  /** By last use; each key is in one of them. */
  api_keys: { active_7d: number; active_30d: number; idle: number; never_used: number }
}

export type UsageRange = '24h' | '7d' | '30d' | '90d'

/** Every request has one outcome, so `requests` is the sum of all but `background_renders`. */
export interface RequestCounts {
  requests: number
  hits: number
  renders: number
  /** To a `/c/` address. Following one is a request of its own. */
  redirects: number
  client_errors: number
  server_errors: number
  background_renders: number
}

/** A setting, or a value of one. */
export interface SettingChoice {
  setting: string
  value?: string
}

export interface SettingPair {
  a: SettingChoice
  b: SettingChoice
  requests: number
  /** Requests with `a`, for the image types that both have an effect on. */
  a_requests: number
  b_requests: number
  /** How many there would be if the two had nothing to do with each other. */
  expected: number
}

export interface SettingDefault {
  value: string
  images: ImageKind[]
}

/** `GET /api/admin/stats/settings`: what requests choose together. Lists have the most used first. */
export interface SettingPairs {
  range: UsageRange
  requests: number
  /** Those that choose any setting. */
  requests_with_choice: number
  settings: (SettingChoice & { requests: number })[]
  /** All that have an image type in common, also if no request chose both. */
  setting_pairs: SettingPair[]
  values: (SettingChoice & { requests: number })[]
  value_pairs: SettingPair[]
  /** The server's current ones by setting, with the image types that each value is for. */
  defaults: Record<string, SettingDefault[]>
}

/** How many requests used a setting, by where its value came from and by value. */
export interface SettingUsage {
  /** For images that the setting has an effect on: the sum of the three origins. */
  requests: number
  from_url: number
  /** Those of `from_url` that differ from the default. */
  url_changed: number
  /** Only if it differs from the default. */
  from_api_key: number
  from_defaults: number
  /** Most used first. For `ratings_exclude`, a request counts for each source, or for "" if it excludes none. */
  values: { value: string; requests: number }[]
}

/** `GET /api/admin/stats/usage`. */
export interface UsageStats {
  /** The server has images in memory only, and a CDN keeps them. Absent on older servers. */
  external_cache_only?: boolean
  range: UsageRange
  /** An hour or a UTC day. */
  bucket_secs: number
  /** Null until the first request is recorded. */
  tracking_since: number | null
  totals: RequestCounts
  buckets: (RequestCounts & { start: number })[]
  by_kind: Record<ImageKind, RequestCounts>
  upstream: { service: string; calls: number; errors: number }[]
  /** Requests with a valid key, including keys not in `api_keys`. Absent on older servers. */
  keyed_requests?: number
  /** The 20 busiest. The free key has ID 0. */
  api_keys: { id: number; name: string; requests: number }[]
  /** Null until settings are counted. Absent on older servers. */
  settings_since?: number | null
  /** By query parameter. Absent on older servers. */
  settings?: Record<string, SettingUsage>
}

/** One item of `GET /api/keys`. */
export interface ApiKey {
  id: number
  name: string
  key_prefix: string
  created_at: string
  last_used_at: string | null
  /** False or absent: the key uses the global defaults. */
  has_custom_settings?: boolean
}

export interface ImageMeta {
  cache_key: string
  release_date: string | null
  created_at: number
  updated_at: number
  /** Only sent when the server keeps no image files (EXTERNAL_CACHE_ONLY). */
  in_memory?: boolean
}

/** The 404 for an image that is not in memory, from a server that keeps no image files. */
export interface ExternalImage {
  external_cache_only: true
  /** Path of the copy that the CDN serves; null if it was never recorded. */
  cdn_url: string | null
  created_at: number | null
}

/**
 * Load an image from its public address, as a visitor does: a CDN may answer,
 * so it gets no login, and the browser's own copy is left out.
 */
export function getCdnImage(path: string, signal: AbortSignal): Promise<Response> {
  return fetch(`${BASE_URL}${path}`, { cache: 'no-store', credentials: 'omit', signal })
}

export interface ImageListResponse {
  items: ImageMeta[]
  /** Size of the filtered set. */
  total: number
  page: number
  page_size: number
}

/** Query of the four image list endpoints. Everything is optional and combinable. */
export interface ImageListParams {
  page?: number
  page_size?: number
  /** Case-insensitive substring of the title ID. */
  q?: string
  id_type?: 'imdb' | 'tmdb' | 'tvdb'
  size?: 'small' | 'medium' | 'large' | 'very-large'
  /** Days. */
  updated_within?: 1 | 7 | 30 | 90
  /** Default `created`. */
  sort?: 'created' | 'updated'
  /** Default `desc`. */
  order?: 'asc' | 'desc'
}

export type ImageListFn = (params: ImageListParams) => Promise<Response>

function imageListFn(kind: 'posters' | 'logos' | 'backdrops' | 'episodes'): ImageListFn {
  return (params) => get(buildUrl(`/api/admin/${kind}`, { ...params, q: params.q?.trim() }))
}

/** Build a URL path with query parameters, omitting undefined and empty values. */
function buildUrl(path: string, params: Record<string, string | number | undefined>): string {
  const qs = new URLSearchParams()
  for (const [key, value] of Object.entries(params)) {
    if (value !== undefined && value !== '') {
      qs.set(key, String(value))
    }
  }
  const query = qs.toString()
  return query ? `${path}?${query}` : path
}

// --- Typed API service layer ---

/** Purge scope: a whole logical title (all variants) or a single rendered variant. */
export type PurgeScope = 'title' | 'variant'

/**
 * Build a per-title / per-variant purge URL. For `title` scope `idValue` is the
 * bare title id; for `variant` scope it's the full cache value (one row's key).
 */
function purgeUrl(kind: string, idType: string, idValue: string, scope: PurgeScope): string {
  const path = `/api/admin/${kind}/${idType}/${encodeURIComponent(idValue)}`
  return scope === 'variant' ? `${path}?scope=variant` : path
}

export const adminApi = {
  getStats: (): Promise<Response> => get('/api/admin/stats'),
  getCacheStats: (): Promise<Response> => get('/api/admin/stats/cache'),
  /** By UTC day, so not for 24h. */
  getSettingPairs: (range: UsageRange): Promise<Response> => get(buildUrl('/api/admin/stats/settings', { range })),
  getUsageStats: (range: UsageRange): Promise<Response> => get(buildUrl('/api/admin/stats/usage', { range })),
  /** Clear every cached image, and the index of which rating sources each title has if asked to. */
  purgeAll: (ratingsIndex: boolean): Promise<Response> => post(`/api/admin/cache/purge?ratings_index=${ratingsIndex}`),
  clearPosters: (): Promise<Response> => del('/api/admin/posters'),
  clearLogos: (): Promise<Response> => del('/api/admin/logos'),
  clearBackdrops: (): Promise<Response> => del('/api/admin/backdrops'),
  clearEpisodes: (): Promise<Response> => del('/api/admin/episodes'),
  getPosters: imageListFn('posters'),
  getPosterImage: (key: string): Promise<Response> =>
    get(`/api/admin/posters/${key}/image`),
  /** Small rendition, at most 360px wide. */
  getPosterThumb: (key: string): Promise<Response> =>
    get(`/api/admin/posters/${key}/image?thumb=true`),
  getSettings: (): Promise<Response> => get('/api/admin/settings'),
  /** Fields that are left out keep their value. Answers with all settings, like `getSettings`. */
  updateSettings: (changes: Partial<SaveSettingsPayload> & { free_api_key_enabled?: boolean }): Promise<Response> => patch('/api/admin/settings', changes),
  /** Make an image again from its key. The server keeps nothing but a copy in memory. */
  renderPoster: (key: string): Promise<Response> =>
    post(`/api/admin/posters/${key}/render`),
  fetchPoster: (idType: string, idValue: string): Promise<Response> =>
    post(`/api/admin/posters/${idType}/${idValue}/fetch`),
  purgePoster: (idType: string, idValue: string, scope: PurgeScope = 'title'): Promise<Response> =>
    del(purgeUrl('posters', idType, idValue, scope)),
  getLogos: imageListFn('logos'),
  getLogoImage: (key: string): Promise<Response> =>
    get(`/api/admin/logos/${key}`),
  /** Small rendition, at most 360px wide. */
  getLogoThumb: (key: string): Promise<Response> =>
    get(`/api/admin/logos/${key}?thumb=true`),
  renderLogo: (key: string): Promise<Response> =>
    post(`/api/admin/logos/${key}/render`),
  fetchLogo: (idType: string, idValue: string): Promise<Response> =>
    post(`/api/admin/logos/${idType}/${idValue}/fetch`),
  purgeLogo: (idType: string, idValue: string, scope: PurgeScope = 'title'): Promise<Response> =>
    del(purgeUrl('logos', idType, idValue, scope)),
  getBackdrops: imageListFn('backdrops'),
  getBackdropImage: (key: string): Promise<Response> =>
    get(`/api/admin/backdrops/${key}`),
  /** Small rendition, at most 360px wide. */
  getBackdropThumb: (key: string): Promise<Response> =>
    get(`/api/admin/backdrops/${key}?thumb=true`),
  renderBackdrop: (key: string): Promise<Response> =>
    post(`/api/admin/backdrops/${key}/render`),
  fetchBackdrop: (idType: string, idValue: string): Promise<Response> =>
    post(`/api/admin/backdrops/${idType}/${idValue}/fetch`),
  purgeBackdrop: (idType: string, idValue: string, scope: PurgeScope = 'title'): Promise<Response> =>
    del(purgeUrl('backdrops', idType, idValue, scope)),
  getEpisodes: imageListFn('episodes'),
  getEpisodeImage: (key: string): Promise<Response> =>
    get(`/api/admin/episodes/${key}/image`),
  /** Small rendition, at most 360px wide. */
  getEpisodeThumb: (key: string): Promise<Response> =>
    get(`/api/admin/episodes/${key}/image?thumb=true`),
  renderEpisode: (key: string): Promise<Response> =>
    post(`/api/admin/episodes/${key}/render`),
  fetchEpisode: (idType: string, idValue: string): Promise<Response> =>
    post(`/api/admin/episodes/${idType}/${idValue}/fetch`),
  purgeEpisode: (idType: string, idValue: string, scope: PurgeScope = 'title'): Promise<Response> =>
    del(purgeUrl('episodes', idType, idValue, scope)),
  previewPoster: (ratingsLimit: number, ratingsOrder: string, posterPosition?: string, badgeStyle?: string, labelStyle?: string, badgeDirection?: string, badgeSize?: string, ratingsExclude?: string, posterSplit?: boolean, badgeShape?: string, badgeBackground?: string, posterFit?: string, fontSize?: string, letterboxdTenPoint?: boolean): Promise<Response> =>
    get(buildUrl('/api/admin/preview/poster', { ratings_limit: ratingsLimit, ratings_order: ratingsOrder, ratings_exclude: ratingsExclude, position: posterPosition, badge_style: badgeStyle, label_style: labelStyle, badge_direction: badgeDirection, badge_size: badgeSize, split: posterSplit ? 'true' : undefined, badge_shape: badgeShape, badge_background: badgeBackground, fit: posterFit, font_size: fontSize, letterboxd_ten_point: letterboxdTenPoint ? 'true' : undefined })),
  previewLogo: (ratingsLimit: number, ratingsOrder: string, badgeStyle?: string, labelStyle?: string, badgeSize?: string, ratingsExclude?: string, badgeShape?: string, badgeBackground?: string, fontSize?: string, letterboxdTenPoint?: boolean): Promise<Response> =>
    get(buildUrl('/api/admin/preview/logo', { ratings_limit: ratingsLimit, ratings_order: ratingsOrder, ratings_exclude: ratingsExclude, badge_style: badgeStyle, label_style: labelStyle, badge_size: badgeSize, badge_shape: badgeShape, badge_background: badgeBackground, font_size: fontSize, letterboxd_ten_point: letterboxdTenPoint ? 'true' : undefined })),
  previewBackdrop: (ratingsLimit: number, ratingsOrder: string, badgeStyle?: string, labelStyle?: string, badgeSize?: string, position?: string, badgeDirection?: string, ratingsExclude?: string, badgeShape?: string, badgeBackground?: string, edgeInsetX?: number, edgeInsetY?: number, fontSize?: string, letterboxdTenPoint?: boolean): Promise<Response> =>
    get(buildUrl('/api/admin/preview/backdrop', { ratings_limit: ratingsLimit, ratings_order: ratingsOrder, ratings_exclude: ratingsExclude, badge_style: badgeStyle, label_style: labelStyle, badge_size: badgeSize, position, badge_direction: badgeDirection, badge_shape: badgeShape, badge_background: badgeBackground, edge_inset_x: edgeInsetX, edge_inset_y: edgeInsetY, font_size: fontSize, letterboxd_ten_point: letterboxdTenPoint ? 'true' : undefined })),
  previewEpisode: (ratingsLimit: number, ratingsOrder: string, badgeStyle?: string, labelStyle?: string, badgeSize?: string, position?: string, badgeDirection?: string, blur?: boolean, ratingsExclude?: string, badgeShape?: string, badgeBackground?: string, fontSize?: string, letterboxdTenPoint?: boolean): Promise<Response> =>
    get(buildUrl('/api/admin/preview/episode', { ratings_limit: ratingsLimit, ratings_order: ratingsOrder, ratings_exclude: ratingsExclude, badge_style: badgeStyle, label_style: labelStyle, badge_size: badgeSize, position, badge_direction: badgeDirection, blur: blur ? 'true' : undefined, badge_shape: badgeShape, badge_background: badgeBackground, font_size: fontSize, letterboxd_ten_point: letterboxdTenPoint ? 'true' : undefined })),
}

// --- Self-service API (API key session JWT auth) ---

const KEY_BASE_URL = import.meta.env.VITE_API_URL || ''

function keyRequest(path: string, options: RequestInit = {}): Promise<Response> {
  const auth = useAuthStore()
  const headers = new Headers(options.headers)

  if (auth.apiKeyToken) {
    headers.set('Authorization', `Bearer ${auth.apiKeyToken}`)
  }

  if (options.body && !headers.has('Content-Type')) {
    headers.set('Content-Type', 'application/json')
  }

  return fetch(`${KEY_BASE_URL}${path}`, { ...options, headers })
}

export const selfApi = {
  getInfo: (): Promise<Response> => keyRequest('/api/key/me'),
  getSettings: (): Promise<Response> => keyRequest('/api/key/me/settings'),
  /** As in `adminApi`. */
  updateSettings: (changes: Partial<SaveSettingsPayload>): Promise<Response> =>
    keyRequest('/api/key/me/settings', {
      method: 'PATCH',
      body: JSON.stringify(changes),
    }),
  resetSettings: (): Promise<Response> =>
    keyRequest('/api/key/me/settings', { method: 'DELETE' }),
  previewPoster: (ratingsLimit: number, ratingsOrder: string, posterPosition?: string, badgeStyle?: string, labelStyle?: string, badgeDirection?: string, badgeSize?: string, ratingsExclude?: string, posterSplit?: boolean, badgeShape?: string, badgeBackground?: string, posterFit?: string, fontSize?: string, letterboxdTenPoint?: boolean): Promise<Response> =>
    keyRequest(buildUrl('/api/key/me/preview/poster', { ratings_limit: ratingsLimit, ratings_order: ratingsOrder, ratings_exclude: ratingsExclude, position: posterPosition, badge_style: badgeStyle, label_style: labelStyle, badge_direction: badgeDirection, badge_size: badgeSize, split: posterSplit ? 'true' : undefined, badge_shape: badgeShape, badge_background: badgeBackground, fit: posterFit, font_size: fontSize, letterboxd_ten_point: letterboxdTenPoint ? 'true' : undefined })),
  previewLogo: (ratingsLimit: number, ratingsOrder: string, badgeStyle?: string, labelStyle?: string, badgeSize?: string, ratingsExclude?: string, badgeShape?: string, badgeBackground?: string, fontSize?: string, letterboxdTenPoint?: boolean): Promise<Response> =>
    keyRequest(buildUrl('/api/key/me/preview/logo', { ratings_limit: ratingsLimit, ratings_order: ratingsOrder, ratings_exclude: ratingsExclude, badge_style: badgeStyle, label_style: labelStyle, badge_size: badgeSize, badge_shape: badgeShape, badge_background: badgeBackground, font_size: fontSize, letterboxd_ten_point: letterboxdTenPoint ? 'true' : undefined })),
  previewBackdrop: (ratingsLimit: number, ratingsOrder: string, badgeStyle?: string, labelStyle?: string, badgeSize?: string, position?: string, badgeDirection?: string, ratingsExclude?: string, badgeShape?: string, badgeBackground?: string, edgeInsetX?: number, edgeInsetY?: number, fontSize?: string, letterboxdTenPoint?: boolean): Promise<Response> =>
    keyRequest(buildUrl('/api/key/me/preview/backdrop', { ratings_limit: ratingsLimit, ratings_order: ratingsOrder, ratings_exclude: ratingsExclude, badge_style: badgeStyle, label_style: labelStyle, badge_size: badgeSize, position, badge_direction: badgeDirection, badge_shape: badgeShape, badge_background: badgeBackground, edge_inset_x: edgeInsetX, edge_inset_y: edgeInsetY, font_size: fontSize, letterboxd_ten_point: letterboxdTenPoint ? 'true' : undefined })),
  previewEpisode: (ratingsLimit: number, ratingsOrder: string, badgeStyle?: string, labelStyle?: string, badgeSize?: string, position?: string, badgeDirection?: string, blur?: boolean, ratingsExclude?: string, badgeShape?: string, badgeBackground?: string, fontSize?: string, letterboxdTenPoint?: boolean): Promise<Response> =>
    keyRequest(buildUrl('/api/key/me/preview/episode', { ratings_limit: ratingsLimit, ratings_order: ratingsOrder, ratings_exclude: ratingsExclude, badge_style: badgeStyle, label_style: labelStyle, badge_size: badgeSize, position, badge_direction: badgeDirection, blur: blur ? 'true' : undefined, badge_shape: badgeShape, badge_background: badgeBackground, font_size: fontSize, letterboxd_ten_point: letterboxdTenPoint ? 'true' : undefined })),
}

export const keysApi = {
  list: (): Promise<Response> => get('/api/keys'),
  create: (name: string): Promise<Response> => post('/api/keys', { name }),
  delete: (id: number): Promise<Response> => del(`/api/keys/${id}`),
  getSettings: (id: number): Promise<Response> => get(`/api/keys/${id}/settings`),
  /** As in `adminApi`. */
  updateSettings: (id: number, changes: Partial<SaveSettingsPayload>): Promise<Response> => patch(`/api/keys/${id}/settings`, changes),
  deleteSettings: (id: number): Promise<Response> => del(`/api/keys/${id}/settings`),
}
