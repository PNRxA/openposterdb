import type { SaveSettingsPayload } from '@/lib/api'
import type { SegmentedOption } from '@/components/SegmentedControl.vue'
import type { ImageKind } from './model'

type Settings = SaveSettingsPayload
type KeysOf<T> = { [K in keyof Settings]: Settings[K] extends T ? K : never }[keyof Settings]
/** A fixed value, or one that depends on the other settings. */
type Dynamic<T> = T | ((s: Settings) => T)

interface BaseField {
  label: Dynamic<string>
  description: Dynamic<string>
  /** Absent means always. */
  visible?: (s: Settings) => boolean
  disabled?: (s: Settings) => boolean
}

export type Field = BaseField &
  (
    | { control: 'position'; key: KeysOf<string> }
    | { control: 'segmented'; key: KeysOf<string>; options: readonly SegmentedOption[] }
    | { control: 'switch'; key: KeysOf<boolean> }
    | { control: 'stepper'; key: KeysOf<number>; max: number }
  )

export interface FieldGroup {
  title: string
  fields: Field[]
}

export function resolve<T extends string>(value: Dynamic<T>, s: Settings): T {
  return typeof value === 'function' ? value(s) : value
}

const HORIZONTAL_VERTICAL: SegmentedOption[] = [
  { value: 'h', label: 'Horizontal' },
  { value: 'v', label: 'Vertical' },
]
const DEFAULT_OPTION: SegmentedOption = { value: 'd', label: 'Default' }
const LABEL_STYLES: SegmentedOption[] = [
  { value: 'i', label: 'Icon' },
  { value: 't', label: 'Text' },
  { value: 'o', label: 'Official' },
]
const SIZES: SegmentedOption[] = [
  { value: 'xs', label: 'XS', ariaLabel: 'Extra small' },
  { value: 's', label: 'S', ariaLabel: 'Small' },
  { value: 'm', label: 'M', ariaLabel: 'Medium' },
  { value: 'l', label: 'L', ariaLabel: 'Large' },
  { value: 'xl', label: 'XL', ariaLabel: 'Extra large' },
]
const SHAPES: SegmentedOption[] = [
  { value: 'r', label: 'Rounded' },
  { value: 'p', label: 'Pill' },
]
const BACKGROUNDS: SegmentedOption[] = [
  DEFAULT_OPTION,
  { value: 'k', label: 'Dark' },
  { value: 't', label: 'Transparent' },
  { value: 'n', label: 'None' },
  { value: 'b', label: 'Bar', ariaLabel: 'Shared bar' },
]
const POSTER_FITS: SegmentedOption[] = [
  { value: 'native', label: 'Native', ariaLabel: 'Native (source ratio)' },
  { value: 'cover', label: 'Crop', ariaLabel: 'Crop to 2:3' },
  { value: 'blur', label: 'Blur fill', ariaLabel: 'Blur fill to 2:3' },
  { value: 'pad', label: 'Letterbox', ariaLabel: 'Letterbox to 2:3' },
]

function position(kind: 'poster' | 'backdrop' | 'episode'): Field {
  return {
    control: 'position',
    key: `${kind}_position`,
    label: 'Badge position',
    description: `Where the badges sit on the ${kind === 'episode' ? 'still' : kind}.`,
  }
}

function direction(kind: 'poster' | 'backdrop' | 'episode'): Field {
  const auto = kind === 'episode' ? { value: 'd', label: 'Auto' } : DEFAULT_OPTION
  return {
    control: 'segmented',
    key: `${kind}_badge_direction`,
    label: 'Badge direction',
    description: `How badges stack. ${auto.label} follows the position.`,
    options: [auto, ...HORIZONTAL_VERTICAL],
  }
}

function style(kind: ImageKind): Field {
  const isPill = (s: Settings) => s[`${kind}_badge_shape`] === 'p'
  return {
    control: 'segmented',
    key: `${kind}_badge_style`,
    label: 'Badge style',
    description: (s) =>
      isPill(s) ? 'Pills always render horizontally.' : 'Horizontal puts the icon beside the score.',
    options: kind === 'poster' ? [DEFAULT_OPTION, ...HORIZONTAL_VERTICAL] : HORIZONTAL_VERTICAL,
    disabled: isPill,
  }
}

function limit(kind: ImageKind): Field {
  return {
    control: 'stepper',
    key: kind === 'poster' ? 'ratings_limit' : `${kind}_ratings_limit`,
    label: 'Max ratings',
    description: '0 shows no ratings.',
    max: 10,
  }
}

function badges(kind: ImageKind): FieldGroup {
  return {
    title: 'Badges',
    fields: [
      {
        control: 'segmented',
        key: `${kind}_label_style`,
        label: 'Label style',
        description: 'What names the source on each badge.',
        options: LABEL_STYLES,
      },
      {
        control: 'segmented',
        key: `${kind}_badge_size`,
        label: 'Badge size',
        description: 'Scales the whole badge.',
        options: SIZES,
      },
      {
        control: 'segmented',
        key: `${kind}_font_size`,
        label: 'Font size',
        description: 'Rating text, independent of the badge size.',
        options: SIZES,
      },
      {
        control: 'segmented',
        key: `${kind}_badge_shape`,
        label: 'Badge shape',
        description: 'Pills always run horizontally.',
        options: SHAPES,
      },
      {
        control: 'segmented',
        key: `${kind}_badge_background`,
        label: 'Badge background',
        description: 'What sits behind each score. Bar puts one dark strip behind them all.',
        options: BACKGROUNDS,
      },
    ],
  }
}

// An inset only applies to an edge the badges are anchored to, so a centered
// axis has no control (and the server ignores its value).
const backdropAt = (...codes: string[]) => (s: Settings) => codes.includes(s.backdrop_position)
const atTop = backdropAt('tl', 'tc', 'tr')
const atBottom = backdropAt('bl', 'bc', 'br')
const atLeft = backdropAt('tl', 'bl', 'l')
const atRight = backdropAt('tr', 'br', 'r')

const BACKDROP_INSETS: Field[] = [
  {
    control: 'stepper',
    key: 'backdrop_edge_inset_y',
    label: (s) => (atTop(s) ? 'Space from top' : 'Space from bottom'),
    description: 'Percent of the height. Useful when a player crops the backdrop.',
    visible: (s) => atTop(s) || atBottom(s),
    max: 50,
  },
  {
    control: 'stepper',
    key: 'backdrop_edge_inset_x',
    label: (s) => (atLeft(s) ? 'Space from left' : 'Space from right'),
    description: 'Percent of the width. Useful when a player crops the backdrop.',
    visible: (s) => atLeft(s) || atRight(s),
    max: 50,
  },
]

/** Everything on a type's tab. Badges get their own column on very wide screens. */
export const FIELD_GROUPS: Record<ImageKind, { main: FieldGroup[]; badges: FieldGroup[] }> = {
  poster: {
    main: [
      {
        title: 'Layout',
        fields: [
          position('poster'),
          direction('poster'),
          style('poster'),
          {
            control: 'switch',
            key: 'poster_badge_split',
            label: 'Split badges',
            description: 'Share them between opposite sides: left and right, or top and bottom.',
          },
          limit('poster'),
        ],
      },
      {
        title: 'Artwork',
        fields: [
          {
            control: 'segmented',
            key: 'poster_fit',
            label: 'Aspect ratio',
            description: 'How posters that are not 2:3 are fitted.',
            options: POSTER_FITS,
          },
          {
            control: 'switch',
            key: 'textless',
            label: 'Prefer textless',
            description: 'Use art without a printed title when there is one.',
          },
        ],
      },
    ],
    badges: [badges('poster')],
  },
  logo: {
    main: [{ title: 'Layout', fields: [style('logo'), limit('logo')] }],
    badges: [badges('logo')],
  },
  backdrop: {
    main: [
      {
        title: 'Layout',
        fields: [position('backdrop'), ...BACKDROP_INSETS, direction('backdrop'), style('backdrop'), limit('backdrop')],
      },
    ],
    badges: [badges('backdrop')],
  },
  episode: {
    main: [
      {
        title: 'Layout',
        fields: [position('episode'), direction('episode'), style('episode'), limit('episode')],
      },
      {
        title: 'Artwork',
        fields: [
          {
            control: 'switch',
            key: 'episode_blur',
            label: 'Blur',
            description: 'Spoiler protection. Badges stay sharp.',
          },
        ],
      },
    ],
    badges: [badges('episode')],
  },
}
