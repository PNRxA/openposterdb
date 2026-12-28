import {
  BADGE_BACKGROUND_LABELS,
  BADGE_SHAPE_LABELS,
  BADGE_SIZE_LABELS,
  LABEL_STYLE_LABELS,
  POSTER_FIT_LABELS,
} from '@/lib/constants'
import { positionName } from '@/lib/positions'
import { titleIdFromCacheValue } from '@/lib/utils'

/**
 * Parser for rendered-image cache keys.
 *
 * Mirrors `settings_cache_suffix_with_ratings` in api/src/image/serve.rs. A key
 * is `{idType}/{titleId}{variant}@{source chars}{.token}*`. Tokens are read by
 * their own spelling, not by position, so older keys with fewer tokens and
 * newer keys with unknown ones still give partial information.
 */

export type ImageKind = 'poster' | 'logo' | 'backdrop' | 'episode'
export type ImageSize = 'small' | 'medium' | 'large' | 'very-large'
export type PosterFit = 'native' | 'cover' | 'pad' | 'blur'

export interface ParsedVariant {
  /** Everything between the title ID and the `@`, e.g. `_l_t_de`. */
  raw: string
  /** Which artwork provider the render was made for. */
  provider: 'tmdb' | 'fanart' | null
  lang: string | null
  textless: boolean
  /** Fanart.tv was preferred but another provider's art was used. */
  fallback: boolean
}

export interface ParsedCacheKey {
  /** `imdb`, `tmdb` or `tvdb` when the input had the `{type}/` prefix. */
  idType: string | null
  titleId: string
  /** Taken from the variant prefix; null when the key has no `@` part. */
  kind: ImageKind | null
  variant: ParsedVariant
  /** Known rating source keys (`imdb`, `rt`, ...) in badge order. */
  sources: string[]
  /** Number of badges, counting unknown sources. Null when not recorded. */
  ratingCount: number | null
  /** Short enum codes, as used by the settings API. Null when not recorded. */
  position: string | null
  labelStyle: string | null
  badgeStyle: string | null
  direction: string | null
  badgeSize: string | null
  shape: string | null
  background: string | null
  fontSize: string | null
  /** The Letterboxd rating is shown out of 10. */
  letterboxdTenPoint: boolean
  imageSize: ImageSize | null
  edgeInsetX: number
  edgeInsetY: number
  split: boolean
  fit: PosterFit | null
  /** Episode spoiler blur. */
  blur: boolean
  /** Tokens this parser does not know. */
  unknown: string[]
}

// RatingSource::cache_char in api/src/services/ratings.rs
const SOURCE_BY_CHAR: Record<string, string> = {
  m: 'mal',
  i: 'imdb',
  l: 'lb',
  r: 'rt',
  a: 'rta',
  c: 'mc',
  t: 'tmdb',
  k: 'trakt',
  d: 'mdblist',
  e: 'ebert',
}

const KIND_BY_PREFIX: Record<string, ImageKind> = { _l: 'logo', _b: 'backdrop', _e: 'episode' }
const SIZE_BY_CODE: Record<string, ImageSize> = { s: 'small', m: 'medium', l: 'large', vl: 'very-large' }
const FIT_BY_CODE: Record<string, PosterFit> = { c: 'cover', p: 'pad', b: 'blur' }

export const IMAGE_SIZE_LABELS: Record<ImageSize, string> = {
  small: 'Small',
  medium: 'Medium',
  large: 'Large',
  'very-large': 'Very large',
}

// ImageSize::*_target_width in api/src/services/db.rs
const IMAGE_WIDTHS: Record<ImageKind, Partial<Record<ImageSize, number>>> = {
  poster: { medium: 580, large: 1280, 'very-large': 2000 },
  logo: { medium: 780, large: 1722, 'very-large': 2689 },
  backdrop: { small: 1280, medium: 1920, large: 3840, 'very-large': 3840 },
  episode: { small: 480, medium: 780, large: 1280, 'very-large': 1920 },
}

/** Target width in pixels of a rendered size, or null if there is none. */
export function imageWidth(kind: ImageKind, size: ImageSize | null): number | null {
  return (size && IMAGE_WIDTHS[kind][size]) ?? null
}

function parseVariant(raw: string): { kind: ImageKind; variant: ParsedVariant } {
  const variant: ParsedVariant = { raw, provider: null, lang: null, textless: false, fallback: false }
  const prefix = raw.match(/^_[lbe](?=_|$)/)?.[0]
  const parts = raw.slice(prefix?.length ?? 0).split('_').filter(Boolean)

  const provider = parts.shift()
  if (provider === 't') variant.provider = 'tmdb'
  else if (provider === 'f') variant.provider = 'fanart'

  for (const part of parts) {
    if (part === 'fallback') variant.fallback = true
    else if (part === 'tl') variant.textless = true
    // `_f_fallback` is followed by a nested TMDB variant (`_t_de_tl`).
    else if (part === 't' && variant.fallback) continue
    else if (variant.provider && /^[a-z]{2,3}(-[A-Za-z]{2,4})?$/.test(part)) variant.lang = part
  }

  return { kind: (prefix && KIND_BY_PREFIX[prefix]) || 'poster', variant }
}

/** Parse a cache key (`imdb/tt1@ir.pbc...`) or a bare cache value. Never throws. */
export function parseCacheKey(cacheKey: string): ParsedCacheKey {
  const slash = cacheKey.indexOf('/')
  const idType = slash === -1 ? null : cacheKey.slice(0, slash)
  const value = cacheKey.slice(slash + 1).replace(/\.(jpg|png)$/, '')
  const titleId = titleIdFromCacheValue(value)
  const at = value.indexOf('@')
  const rawVariant = value.slice(titleId.length, at === -1 ? undefined : at)
  const { kind, variant } = parseVariant(rawVariant.startsWith('_') ? rawVariant : '')

  const parsed: ParsedCacheKey = {
    idType,
    titleId,
    kind: at === -1 && kind === 'poster' ? null : kind,
    variant,
    sources: [],
    ratingCount: null,
    position: null,
    labelStyle: null,
    badgeStyle: null,
    direction: null,
    badgeSize: null,
    shape: null,
    background: null,
    fontSize: null,
    letterboxdTenPoint: false,
    imageSize: null,
    edgeInsetX: 0,
    edgeInsetY: 0,
    split: false,
    fit: null,
    blur: false,
    unknown: [],
  }
  if (at === -1) return parsed

  const [chars = '', ...tokens] = value.slice(at + 1).split('.')
  parsed.ratingCount = chars.length
  parsed.sources = [...chars].flatMap((c) => SOURCE_BY_CHAR[c] ?? [])

  for (const token of tokens) readToken(parsed, token)
  return parsed
}

// `.sh` is style "horizontal" while `.shr` / `.shp` are shapes, and `.blur`
// shares its first letters with badge size `.bl`, so every pattern is anchored.
function readToken(parsed: ParsedCacheKey, token: string) {
  let m: RegExpMatchArray | null
  if (token === 'blur') parsed.blur = true
  else if (token === 'x1') parsed.split = true
  else if (token === 'lb10') parsed.letterboxdTenPoint = true
  else if ((m = token.match(/^p(bc|tc|tl|tr|bl|br|l|r)$/))) parsed.position = m[1]!
  else if ((m = token.match(/^s([hvd])$/))) parsed.badgeStyle = m[1]!
  else if ((m = token.match(/^sh([rp])$/))) parsed.shape = m[1]!
  else if ((m = token.match(/^l([tio])$/))) parsed.labelStyle = m[1]!
  else if ((m = token.match(/^d([hvd])$/))) parsed.direction = m[1]!
  else if ((m = token.match(/^bg([dktnb])$/))) parsed.background = m[1]!
  else if ((m = token.match(/^b(xs|s|m|l|xl)$/))) parsed.badgeSize = m[1]!
  else if ((m = token.match(/^t(xs|s|l|xl)$/))) parsed.fontSize = m[1]!
  else if ((m = token.match(/^z(s|m|l|vl)$/))) parsed.imageSize = SIZE_BY_CODE[m[1]!]!
  else if ((m = token.match(/^f([cpb])$/))) parsed.fit = FIT_BY_CODE[m[1]!]!
  else if ((m = token.match(/^eh(\d+)$/))) parsed.edgeInsetX = Number(m[1])
  else if ((m = token.match(/^ev(\d+)$/))) parsed.edgeInsetY = Number(m[1])
  else if (token) parsed.unknown.push(token)
}

/** How the badges run once "default" is resolved the way the renderer does it. */
function layoutWord(key: ParsedCacheKey): string | null {
  let code = key.direction
  if (code === 'd' && key.position) code = key.position === 'bc' || key.position === 'tc' ? 'h' : 'v'
  // Logos have no direction token; their badge style is what shows.
  if (!code || code === 'd') code = key.badgeStyle
  return code === 'h' ? 'horizontal' : code === 'v' ? 'vertical' : null
}

function sentence(parts: (string | false | null | undefined)[]): string {
  const text = parts.filter(Boolean).join(', ')
  return text.charAt(0).toUpperCase() + text.slice(1)
}

/**
 * Human wording for a parsed key: `summary` such as "Official, bottom center,
 * 3 ratings" and `detail` such as "Rounded, medium, horizontal". Unrecorded
 * facts are left out, so either string can be empty.
 */
export function describeCacheKey(key: ParsedCacheKey): { summary: string; detail: string } {
  if (key.ratingCount === 0) return { summary: 'No ratings', detail: '' }
  const lower = (labels: Record<string, string>, code: string | null) =>
    code ? labels[code]?.toLowerCase() : null

  const ratings =
    key.ratingCount === null ? null : `${key.ratingCount} rating${key.ratingCount === 1 ? '' : 's'}`
  const summary = sentence([
    key.labelStyle && LABEL_STYLE_LABELS[key.labelStyle],
    key.position && positionName(key.position).toLowerCase(),
    ratings && key.kind === 'logo' ? `${ratings} below` : ratings,
  ])

  const background = key.background === 'd' ? null : lower(BADGE_BACKGROUND_LABELS, key.background)
  const font = key.fontSize ? lower(BADGE_SIZE_LABELS, key.fontSize) : null
  const detail = sentence([
    lower(BADGE_SHAPE_LABELS, key.shape),
    lower(BADGE_SIZE_LABELS, key.badgeSize),
    layoutWord(key),
    key.split && 'split',
    background && (background === 'none' ? 'no background' : `${background} background`),
    font && `${font} text`,
    key.letterboxdTenPoint && 'Letterboxd out of 10',
    key.fit && POSTER_FIT_LABELS[key.fit]?.replace(/^./, (c) => c.toLowerCase()),
    key.blur && 'spoiler blur',
  ])
  return { summary, detail }
}
