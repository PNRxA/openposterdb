import type { SaveSettingsPayload } from '@/lib/api'
import { parseRatingsExclude, parseRatingsOrder } from '@/lib/constants'

/** What the settings endpoints return: the saved values plus read-only facts. */
export interface RenderSettings extends SaveSettingsPayload {
  fanart_available: boolean
  /** Per-key settings only: the key has none of its own and follows the global ones. */
  is_default?: boolean
}

export type ImageKind = 'poster' | 'logo' | 'backdrop' | 'episode'
export type SettingsTab = 'general' | ImageKind | 'server'

export const TAB_LABELS: Record<SettingsTab, string> = {
  general: 'General',
  poster: 'Poster',
  logo: 'Logo',
  backdrop: 'Backdrop',
  episode: 'Episode',
  server: 'Server',
}

/** Used for fields a server leaves empty or, being older, does not send. */
const DEFAULTS: SaveSettingsPayload = {
  image_source: 't',
  lang: 'en',
  textless: false,
  ratings_limit: 3,
  ratings_order: '',
  ratings_exclude: '',
  poster_position: 'bc',
  logo_ratings_limit: 3,
  backdrop_ratings_limit: 3,
  poster_badge_style: 'd',
  logo_badge_style: 'v',
  backdrop_badge_style: 'v',
  poster_label_style: 'o',
  logo_label_style: 'o',
  backdrop_label_style: 'o',
  poster_badge_direction: 'd',
  poster_badge_split: false,
  poster_fit: 'native',
  poster_badge_size: 'm',
  logo_badge_size: 'm',
  backdrop_badge_size: 'm',
  backdrop_position: 'tr',
  backdrop_badge_direction: 'd',
  backdrop_edge_inset_x: 0,
  backdrop_edge_inset_y: 0,
  episode_ratings_limit: 1,
  episode_badge_style: 'v',
  episode_label_style: 'o',
  episode_badge_size: 'l',
  episode_position: 'tr',
  episode_badge_direction: 'v',
  episode_blur: false,
  poster_badge_shape: 'r',
  logo_badge_shape: 'r',
  backdrop_badge_shape: 'r',
  episode_badge_shape: 'r',
  poster_badge_background: 'd',
  logo_badge_background: 'd',
  backdrop_badge_background: 'd',
  episode_badge_background: 'd',
  poster_font_size: 'm',
  logo_font_size: 'm',
  backdrop_font_size: 'm',
  episode_font_size: 'm',
  letterboxd_ten_point: false,
}

/**
 * The editable values of a server response, which are also exactly what gets
 * saved: read-only fields dropped, gaps filled, every rating source in the order.
 */
export function toEditable(s: Partial<RenderSettings>): SaveSettingsPayload {
  const filled = Object.entries(DEFAULTS).map(([key, fallback]) => {
    const value = s[key as keyof SaveSettingsPayload]
    return [key, typeof fallback === 'string' ? value || fallback : (value ?? fallback)]
  })
  const edit = Object.fromEntries(filled) as SaveSettingsPayload
  edit.image_source = edit.image_source === 'f' ? 'f' : 't'
  edit.ratings_order = parseRatingsOrder(edit.ratings_order).join(',')
  edit.ratings_exclude = parseRatingsExclude(edit.ratings_exclude).join(',')
  return edit
}

/** The answer to a save: all settings as they are now, or an error message. */
export async function savedSettings<T extends RenderSettings>(res: Response): Promise<T | string> {
  if (res.ok) return res.json()
  const data = await res.json().catch(() => null)
  return data?.error || 'Failed to save'
}

export function ratingsLimit(kind: ImageKind, s: SaveSettingsPayload): number {
  return kind === 'poster' ? s.ratings_limit : s[`${kind}_ratings_limit`]
}

/** Positional arguments of each preview call, in the order of the API client. */
export const PREVIEW_ARGS = {
  poster: (s: SaveSettingsPayload) =>
    [s.ratings_limit, s.ratings_order, s.poster_position, s.poster_badge_style, s.poster_label_style, s.poster_badge_direction, s.poster_badge_size, s.ratings_exclude, s.poster_badge_split, s.poster_badge_shape, s.poster_badge_background, s.poster_fit, s.poster_font_size, s.letterboxd_ten_point] as const,
  logo: (s: SaveSettingsPayload) =>
    [s.logo_ratings_limit, s.ratings_order, s.logo_badge_style, s.logo_label_style, s.logo_badge_size, s.ratings_exclude, s.logo_badge_shape, s.logo_badge_background, s.logo_font_size, s.letterboxd_ten_point] as const,
  backdrop: (s: SaveSettingsPayload) =>
    [s.backdrop_ratings_limit, s.ratings_order, s.backdrop_badge_style, s.backdrop_label_style, s.backdrop_badge_size, s.backdrop_position, s.backdrop_badge_direction, s.ratings_exclude, s.backdrop_badge_shape, s.backdrop_badge_background, s.backdrop_edge_inset_x, s.backdrop_edge_inset_y, s.backdrop_font_size, s.letterboxd_ten_point] as const,
  episode: (s: SaveSettingsPayload) =>
    [s.episode_ratings_limit, s.ratings_order, s.episode_badge_style, s.episode_label_style, s.episode_badge_size, s.episode_position, s.episode_badge_direction, s.episode_blur, s.ratings_exclude, s.episode_badge_shape, s.episode_badge_background, s.episode_font_size, s.letterboxd_ten_point] as const,
}

export type PreviewFetcher<K extends ImageKind> = (
  ...args: ReturnType<(typeof PREVIEW_ARGS)[K]>
) => Promise<Response>
