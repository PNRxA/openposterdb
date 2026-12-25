import { computed, reactive, ref, watch, type Ref } from 'vue'
import type { FreeKeyDefaults } from '@/lib/auth-api'
import {
  BADGE_BACKGROUND_LABELS,
  BADGE_DIRECTION_LABELS,
  BADGE_SHAPE_LABELS,
  BADGE_SIZE_LABELS,
  BADGE_STYLE_LABELS,
  DEFAULT_RATINGS_ORDER,
  FONT_SIZE_LABELS,
  IMAGE_SOURCE_LABELS,
  LABEL_STYLE_LABELS,
  LANGUAGES,
  POSITION_LABELS,
  POSTER_FIT_LABELS,
  parseRatingsExclude,
  parseRatingsOrder,
} from '@/lib/constants'

export type IdType = 'imdb' | 'tmdb' | 'tvdb'
export type ImageType = 'poster' | 'logo' | 'backdrop' | 'episode'

/** The options with their own control in the URL builder; the rest are "More options". */
export interface PrimaryOptions {
  position: string
  label_style: string
  badge_size: string
  badge_direction: string
  ratings_limit: string
}

/** What the server uses until an admin changes it (default_* in api/src/services/db.rs). */
export const BUILT_IN_DEFAULTS: Record<ImageType, PrimaryOptions> = {
  poster: { position: 'bc', label_style: 'o', badge_size: 'm', badge_direction: 'd', ratings_limit: '3' },
  logo: { position: '', label_style: 'o', badge_size: 'm', badge_direction: '', ratings_limit: '5' },
  backdrop: { position: 'tr', label_style: 'o', badge_size: 'm', badge_direction: 'd', ratings_limit: '5' },
  episode: { position: 'tr', label_style: 'o', badge_size: 'l', badge_direction: 'v', ratings_limit: '1' },
}

/** The primary options a type renders with when the URL doesn't set them. */
export function primaryDefaults(d: FreeKeyDefaults | null, type: ImageType): PrimaryOptions {
  if (!d) return BUILT_IN_DEFAULTS[type]
  switch (type) {
    case 'logo':
      return { position: '', label_style: d.logo_label_style, badge_size: d.logo_badge_size, badge_direction: '', ratings_limit: String(d.logo_ratings_limit) }
    case 'backdrop':
      return { position: d.backdrop_position, label_style: d.backdrop_label_style, badge_size: d.backdrop_badge_size, badge_direction: d.backdrop_badge_direction, ratings_limit: String(d.backdrop_ratings_limit) }
    case 'episode':
      return { position: d.episode_position, label_style: d.episode_label_style, badge_size: d.episode_badge_size, badge_direction: d.episode_badge_direction, ratings_limit: String(d.episode_ratings_limit) }
    default:
      return { position: d.poster_position, label_style: d.poster_label_style, badge_size: d.poster_badge_size, badge_direction: d.poster_badge_direction, ratings_limit: String(d.ratings_limit) }
  }
}

/** Backdrops and episode stills carry no text, so the server ignores `lang` for them. */
const hasLanguage = (type: ImageType) => type === 'poster' || type === 'logo'

export const imageExt = (type: ImageType) => (type === 'logo' ? 'png' : 'jpg')

/** Everything after the API key, starting with a slash. */
export function imagePath(idType: IdType, type: ImageType, id: string, query: string): string {
  return `/${idType}/${type}-default/${encodeURIComponent(id)}.${imageExt(type)}${query}`
}

/**
 * An edge inset is sent only when filled in, clamped to the 0-50 the server
 * accepts. Takes the string or number a number input's v-model may produce.
 */
function insetParam(raw: string | number): string | undefined {
  const text = String(raw).trim()
  const n = Math.round(Number(text))
  if (text === '' || !Number.isFinite(n)) return undefined
  return String(Math.min(50, Math.max(0, n)))
}

const options = (labels: Record<string, string>) =>
  Object.entries(labels).map(([value, label]) => ({ value, label }))
const YES_NO = { true: 'Yes', false: 'No' }

export interface OptionField {
  /** Key in `values`, which is also the query parameter. */
  key: string
  id: string
  label: string
  primary?: boolean
  defaultLabel: string
  options: { value: string; label: string }[]
}

/**
 * State of an image URL's query options, shared by the homepage's URL builder
 * and the login page's "Try it out" form.
 *
 * Options at 'default' are left out of the query. With `explicit`, the primary
 * options hold the value the server would use instead, so they are always sent
 * and the URL gives the same image with any key.
 */
export function useImageOptions(
  defaults: Ref<FreeKeyDefaults | null>,
  { explicit = false }: { explicit?: boolean } = {},
) {
  const imageType = ref<ImageType>('poster')

  const primary = computed(() => primaryDefaults(defaults.value, imageType.value))
  const PRIMARY_KEYS = ['position', 'label_style', 'badge_size', 'badge_direction', 'ratings_limit'] as const
  const initialPrimary = (): PrimaryOptions =>
    explicit
      ? { ...primary.value }
      : { position: 'default', label_style: 'default', badge_size: 'default', badge_direction: 'default', ratings_limit: 'default' }

  // Options each type has its own server default for, or that only one type has.
  const perType = () => ({ badge_style: 'default', font_size: 'default', textless: 'default', split: 'default', fit: 'default', blur: 'default' })
  const values = reactive<Record<string, string>>({
    ...initialPrimary(),
    ...perType(),
    lang: 'default',
    imageSize: 'default',
    badge_shape: 'default',
    badge_background: 'default',
    image_source: 'default',
    letterboxd_ten_point: 'default',
  })
  const insets = reactive<{ x: string | number; y: string | number }>({ x: '', y: '' })

  const ratingsOrder = ref<string[]>(parseRatingsOrder(DEFAULT_RATINGS_ORDER))
  const ratingsExclude = ref<string[]>([])
  // What the server uses by itself; an override is sent only when it differs.
  const baselineOrder = ref<string[]>([...ratingsOrder.value])
  const baselineExclude = ref<string[]>([])
  const orderChanged = computed(() => ratingsOrder.value.join() !== baselineOrder.value.join())
  // A set: switching a source off and on again may change the order, not the meaning.
  const excludeChanged = computed(() => [...ratingsExclude.value].sort().join() !== [...baselineExclude.value].sort().join())

  // Server defaults load after mount. Adopt them without undoing an edit made
  // in the meantime.
  let applied = initialPrimary()
  watch(defaults, (d) => {
    if (explicit) {
      const next = initialPrimary()
      for (const key of PRIMARY_KEYS) {
        if (values[key] === applied[key]) values[key] = next[key]
      }
      applied = next
    }
    if (!d) return
    const order = parseRatingsOrder(d.ratings_order)
    if (!orderChanged.value) ratingsOrder.value = [...order]
    baselineOrder.value = order
    const exclude = parseRatingsExclude(d.ratings_exclude)
    if (!excludeChanged.value) ratingsExclude.value = [...exclude]
    baselineExclude.value = exclude
  }, { immediate: true })

  const sizeOptions = computed(() => {
    const wide = imageType.value === 'backdrop' || imageType.value === 'episode'
    return [
      ...(wide ? [{ value: 'small', label: 'Small' }] : []),
      { value: 'medium', label: 'Medium' },
      { value: 'large', label: 'Large' },
      ...(imageType.value === 'backdrop' ? [] : [{ value: 'verylarge', label: 'Very Large' }]),
    ]
  })

  // Each type has its own server defaults, so its options start over on a switch.
  watch(imageType, (type) => {
    applied = initialPrimary()
    Object.assign(values, applied, perType())
    insets.x = ''
    insets.y = ''
    if (!sizeOptions.value.some((o) => o.value === values.imageSize)) values.imageSize = 'default'
    if (type === 'episode') values.image_source = 'default'
  })

  const fields = computed<OptionField[]>(() => {
    const d = defaults.value
    const type = imageType.value
    const p = d && primaryDefaults(d, type)
    /** `Default (Vertical)`, or plain `Default` until the server's settings are known. */
    const field = (
      key: string,
      id: string,
      label: string,
      labels: Record<string, string>,
      value: string | boolean | null | undefined,
      more: Partial<OptionField> = {},
    ): OptionField => ({
      key,
      id,
      label,
      options: options(labels),
      defaultLabel: value == null ? 'Default' : `Default (${labels[String(value)] ?? value})`,
      ...more,
    })
    const list: (OptionField | false)[] = [
      type !== 'logo' && field('position', 'free-image-position', 'Position', POSITION_LABELS, p?.position, { primary: true }),
      field('label_style', 'free-label-style', 'Label style', LABEL_STYLE_LABELS, p?.label_style, { primary: true }),
      field('badge_size', 'free-badge-size', 'Badge size', BADGE_SIZE_LABELS, p?.badge_size, { primary: true }),
      type !== 'logo' && field('badge_direction', 'free-badge-direction', 'Badge direction', { h: 'Horizontal', v: 'Vertical' }, p && (BADGE_DIRECTION_LABELS[p.badge_direction] ?? p.badge_direction), { primary: true }),
      field('ratings_limit', 'free-ratings-limit', 'Max badges', {}, p?.ratings_limit, {
        primary: true,
        options: Array.from({ length: 11 }, (_, n) => ({ value: String(n), label: `${n} ${n === 1 ? 'badge' : 'badges'}` })),
      }),
      field('imageSize', 'free-image-size', 'Image size', {}, 'Medium', { options: sizeOptions.value }),
      hasLanguage(type) && field('lang', 'free-lang', 'Language', {}, d?.lang, { options: LANGUAGES.map((l) => ({ value: l.code, label: `${l.code} - ${l.name}` })) }),
      field('badge_style', 'free-badge-style', 'Badge style', { h: 'Horizontal', v: 'Vertical' }, d && (BADGE_STYLE_LABELS[d[`${type}_badge_style`]] ?? d[`${type}_badge_style`])),
      field('font_size', 'free-font-size', 'Font size', FONT_SIZE_LABELS, d?.[`${type}_font_size`]),
      field('badge_shape', 'free-badge-shape', 'Badge shape', BADGE_SHAPE_LABELS, d?.[`${type}_badge_shape`]),
      field('badge_background', 'free-badge-background', 'Badge background', BADGE_BACKGROUND_LABELS, d?.[`${type}_badge_background`]),
      type !== 'episode' && field('letterboxd_ten_point', 'free-letterboxd-ten-point', 'Letterboxd out of 10', YES_NO, d?.letterboxd_ten_point),
      type !== 'episode' && field('image_source', 'free-image-source', 'Image source', IMAGE_SOURCE_LABELS, d?.image_source),
      type === 'poster' && field('textless', 'free-textless', 'Textless', YES_NO, d?.textless),
      type === 'poster' && field('split', 'free-split', 'Split badges', YES_NO, d?.poster_badge_split),
      type === 'poster' && field('fit', 'free-fit', 'Aspect ratio fit', POSTER_FIT_LABELS, d?.poster_fit),
      type === 'episode' && field('blur', 'free-blur', 'Blur', YES_NO, d?.episode_blur),
    ]
    return list.filter((f): f is OptionField => !!f)
  })

  // Pills always render horizontally, so the badge style has no effect on them.
  const isPill = computed(() =>
    values.badge_shape === 'default'
      ? defaults.value?.[`${imageType.value}_badge_shape`] === 'p'
      : values.badge_shape === 'p',
  )

  /** The fields that `addShared` sends. */
  const SHARED_KEYS = ['lang', 'image_source', 'letterboxd_ten_point']

  /** Overrides that apply to a title's other image types too. */
  function addShared(params: URLSearchParams, type: ImageType) {
    if (hasLanguage(type) && values.lang !== 'default') params.set('lang', values.lang!)
    if (type !== 'episode' && values.image_source !== 'default') params.set('image_source', values.image_source!)
    // Episodes have no Letterboxd rating.
    if (type !== 'episode' && values.letterboxd_ten_point !== 'default') params.set('letterboxd_ten_point', values.letterboxd_ten_point!)
    if (orderChanged.value) params.set('ratings_order', ratingsOrder.value.join(','))
    // Sent even when empty: that is how unchecking the server's exclusions clears them.
    if (excludeChanged.value) params.set('ratings_exclude', ratingsExclude.value.join(','))
  }

  const withMark = (params: URLSearchParams) => (params.toString() ? `?${params}` : '')

  /** The query string, with its "?" unless there is nothing to send. */
  const query = computed(() => {
    const params = new URLSearchParams()
    for (const { key } of fields.value) {
      if (!SHARED_KEYS.includes(key) && values[key] !== 'default') params.set(key, values[key]!)
    }
    if (imageType.value === 'backdrop') {
      const x = insetParam(insets.x)
      const y = insetParam(insets.y)
      if (x !== undefined) params.set('edge_inset_x', x)
      if (y !== undefined) params.set('edge_inset_y', y)
    }
    addShared(params, imageType.value)
    return withMark(params)
  })

  /** Query for another image type of the same title, in the chosen label style. */
  function companionQuery(type: ImageType): string {
    const params = new URLSearchParams()
    if (values.label_style !== 'default') params.set('label_style', values.label_style!)
    params.set('ratings_limit', primaryDefaults(defaults.value, type).ratings_limit)
    addShared(params, type)
    return withMark(params)
  }

  return reactive({
    imageType,
    values,
    insets,
    ratingsOrder,
    ratingsExclude,
    fields,
    isPill,
    query,
    companionQuery,
    defaults,
  })
}

export type ImageOptions = ReturnType<typeof useImageOptions>
