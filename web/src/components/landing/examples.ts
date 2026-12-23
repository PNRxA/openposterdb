import { positionName } from '@/lib/positions'
import { BADGE_SIZE_LABELS, LABEL_STYLE_LABELS } from '@/lib/constants'
import { BUILT_IN_DEFAULTS, type IdType, type ImageType } from './useImageOptions'

/** Titles with bundled images (scripts/regenerate-examples.sh). */
export const EXAMPLE_TITLES = [
  { slug: 'nosferatu', title: 'Nosferatu', year: 1922, imdb: 'tt0013442', logo: [780, 248] },
  { slug: 'caligari', title: 'The Cabinet of Dr. Caligari', year: 1920, imdb: 'tt0010323', tmdb: 'movie-234', logo: [780, 496] },
  { slug: 'metropolis', title: 'Metropolis', year: 1927, imdb: 'tt0017136' },
  { slug: 'the-general', title: 'The General', year: 1926, imdb: 'tt0017925', logo: [780, 282] },
  { slug: 'phantom', title: 'The Phantom of the Opera', year: 1925, imdb: 'tt0016220', logo: [780, 465] },
  { slug: 'trip-to-moon', title: 'A Trip to the Moon', year: 1902, imdb: 'tt0000417', logo: [780, 655] },
  { slug: 'safety-last', title: 'Safety Last!', year: 1923, imdb: 'tt0014429', logo: [780, 277] },
  { slug: 'namakura-gatana', title: 'Namakura Gatana', year: 1917, imdb: 'tt0438075' },
] as const satisfies readonly ExampleTitle[]

interface ExampleTitle {
  slug: string
  title: string
  year: number
  imdb: string
  tmdb?: string
  /** Size of the bundled logo; not every title has one. */
  logo?: readonly [number, number]
}

const EPISODE_ID = 'tt0529483'

/** Title IDs the builder starts with, and swaps between until the visitor types one. */
export const STARTER_IDS: Record<IdType, Record<'title' | 'episode', string>> = {
  imdb: { title: 'tt0010323', episode: EPISODE_ID },
  tmdb: { title: 'movie-234', episode: 'episode-1396-S1E1' },
  tvdb: { title: '81189', episode: 'episode-81189-S3E5' },
}

// The server wants 'episode-' in lower case, but takes S1E1 either way.
const EPISODE = String.raw`episode-ID-[Ss]\d+[Ee]\d+`
const ID_FORMATS: Record<IdType, { pattern: RegExp; hint: string }> = {
  imdb: { pattern: new RegExp(`^([Tt]{2}\\d+|${EPISODE.replace('ID', '[Tt]{2}\\d+')})$`), hint: 'IMDb IDs look like tt0010323 or episode-tt14786934-S1E1.' },
  tmdb: { pattern: new RegExp(`^((movie|series)-\\d+|${EPISODE.replace('ID', '\\d+')})$`), hint: 'TMDB IDs look like movie-123, series-456 or episode-1396-S1E1.' },
  tvdb: { pattern: new RegExp(`^(\\d+|${EPISODE.replace('ID', '\\d+')})$`), hint: 'TVDB IDs are numbers, like 81189, or episode-81189-S3E5.' },
}

/** Why an ID can't work, or '' when it looks right. */
export function idProblem(idType: IdType, id: string): string {
  if (!id) return 'Enter a title ID.'
  return ID_FORMATS[idType].pattern.test(id) ? '' : ID_FORMATS[idType].hint
}

export interface ExampleImage {
  src: string
  width: number
  height: number
  alt: string
  /** What the picture does and doesn't show of the request. */
  note: string
}

const FRAME: Record<ImageType, readonly [number, number]> = {
  poster: [580, 870],
  logo: [780, 496],
  backdrop: [1920, 1080],
  episode: [780, 439],
}

interface ExampleRequest {
  type: ImageType
  idType: IdType
  id: string
  /** The options as in ImageOptions.values. */
  values: Record<string, string | undefined>
  /** Anything set that no bundled image shows. */
  other: boolean
  /** The option the visitor changed last. */
  lastChanged?: string
}

/** A 'd' direction follows the position: rows at the top and bottom center, else columns. */
const direction = (value: string | undefined, position: string | undefined) =>
  value === 'd' || !value ? (position === 'bc' || position === 'tc' ? 'h' : 'v') : value

/**
 * The bundled image closest to a request, for servers where visitors can't
 * render one. The note always says how it differs from what was asked for.
 */
export function exampleFor({ type, idType, id, values, other, lastChanged }: ExampleRequest): ExampleImage {
  const base = BUILT_IN_DEFAULTS[type]
  const isDefault = (key: keyof typeof base) => values[key] === base[key]
  const primaryMatches =
    (type === 'logo' ||
      (isDefault('position') &&
        direction(values.badge_direction, values.position) === direction(base.badge_direction, base.position))) &&
    isDefault('label_style') &&
    isDefault('badge_size') &&
    isDefault('ratings_limit')
  const on = (key: string) => values[key] !== undefined && values[key] !== 'default'
  const plain = primaryMatches && !other

  if (type === 'episode') {
    const [width, height] = FRAME.episode
    const known = idType === 'imdb' && id === EPISODE_ID
    const blurred = values.blur === 'true'
    const horizontal = !blurred && values.badge_style === 'h'
    const styleShown = !on('badge_style') || values.badge_style === 'v' || horizontal
    return {
      src: `/examples/episode-bonanza${blurred ? '-blur' : horizontal ? '-h' : ''}.webp`,
      width,
      height,
      alt: blurred ? 'Blurred episode still with a sharp IMDb rating badge' : 'Episode still with an IMDb rating badge',
      note: known && plain && styleShown
        ? 'Example image made with these options.'
        : `Example image of ${known ? 'this' : 'another'} episode. It doesn't show all of your choices.`,
    }
  }

  const titles: readonly ExampleTitle[] = EXAMPLE_TITLES
  const match = titles.find((t) => id === (idType === 'imdb' ? t.imdb : idType === 'tmdb' ? t.tmdb : undefined))
  const exact = plain && !on('badge_style')

  if (!exact) {
    const sample = optionSample(type, values, lastChanged)
    if (sample) return sample
  }

  const usable = match && (type !== 'logo' || match.logo) ? match : undefined
  const shown = usable ?? titles.find((t) => t.slug === 'caligari')!
  const [width, height] = type === 'logo' ? shown.logo! : FRAME[type]
  const name = `${shown.title} (${shown.year})`
  return {
    src: `/examples/${type === 'poster' ? '' : `${type}-`}${shown.slug}.webp`,
    width,
    height,
    alt: `${name} ${type} with rating badges`,
    note: !usable
      ? `Example image of ${name}, not of the title you entered.`
      : exact
        ? 'Example image made with these options.'
        : `Example image of ${name} with the default options, not the ones you chose.`,
  }
}

/** Heights of the blank logos, whose canvas grows with the badges. */
const BLANK_LOGO_HEIGHTS: Record<string, number> = {
  'size-logo-xs': 293,
  'size-logo-s': 321,
  'size-logo-l': 380,
  'size-logo-xl': 410,
  'logo-h': 372,
  'logo-v': 351,
}

/** Blank artwork rendered with a single option changed. */
function optionSample(
  type: 'poster' | 'logo' | 'backdrop',
  values: ExampleRequest['values'],
  key: string | undefined,
): ExampleImage | null {
  const value = key && values[key]
  if (!value || value === 'default' || value === BUILT_IN_DEFAULTS[type][key as 'position']) return null

  let file = ''
  let shows = ''
  if (key === 'badge_size') {
    file = `size-${type}-${value}`
    shows = `badge size ${BADGE_SIZE_LABELS[value]?.toLowerCase()}`
  } else if (key === 'position' && type === 'poster') {
    file = `pos-${value}`
    shows = `badge position ${positionName(value).toLowerCase()}`
  } else if (key === 'label_style' && type === 'poster') {
    file = `label-${LABEL_STYLE_LABELS[value]?.toLowerCase()}`
    shows = `label style ${LABEL_STYLE_LABELS[value]?.toLowerCase()}`
  } else if (key === 'badge_style') {
    file = `${type === 'poster' ? 'style' : type}-${value}`
    shows = `badge style ${value === 'h' ? 'horizontal' : 'vertical'}`
  }
  if (!file) return null
  const [width, height] = type === 'logo' ? [780, BLANK_LOGO_HEIGHTS[file]!] : FRAME[type]
  return {
    src: `/examples/${file}.webp`,
    width,
    height,
    alt: `Blank ${type} with sample badges: ${shows}`,
    note: `Example on a blank ${type}, showing only ${shows}.`,
  }
}
