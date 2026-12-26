import {
  BADGE_BACKGROUND_LABELS,
  BADGE_DIRECTION_LABELS,
  BADGE_SHAPE_LABELS,
  BADGE_SIZE_LABELS,
  FONT_SIZE_LABELS,
  LABEL_STYLE_LABELS,
  POSTER_FIT_LABELS,
} from '@/lib/constants'
import type { SettingChoice } from '@/lib/api'
import { positionName } from '@/lib/positions'
import { badgeStyleLabel, imageSourceLabel, languageLabel, ratingSourceLabel, sizeLabel } from './labels'

export interface SettingInfo {
  title: string
  /** What the setting itself is called, if the title only names a part of it. */
  name?: string
  /** The images it has an effect on, unless that is all of them. */
  images?: string
  note?: string
  valueLabel: (value: string) => string
}

const from = (labels: Record<string, string>) => (value: string) => labels[value] ?? value
const onOff = from({ true: 'On', false: 'Off' })
const inset = (value: string) => `${value}%`

/** By query parameter, in the order they are shown. */
const SETTINGS: Record<string, SettingInfo> = {
  imageSize: { title: 'Image size', valueLabel: sizeLabel },
  image_source: { title: 'Artwork source', images: 'Not for episodes', valueLabel: imageSourceLabel },
  lang: {
    title: 'Language',
    images: 'Posters and logos',
    valueLabel: (value) => (value === 'other' ? 'Unlisted languages' : languageLabel(value)),
  },
  textless: { title: 'Textless', images: 'Posters', valueLabel: onOff },
  fit: { title: 'Poster fit', images: 'Posters', valueLabel: from(POSTER_FIT_LABELS) },
  blur: { title: 'Spoiler blur', images: 'Episodes', valueLabel: onOff },
  ratings_limit: { title: 'Max ratings', valueLabel: (value) => value },
  ratings_order: {
    title: 'First in the rating order',
    name: 'Rating order',
    note: 'It may have no rating for a title: MyAnimeList only covers anime',
    valueLabel: (value) => (value ? ratingSourceLabel(value) : 'No order set'),
  },
  ratings_exclude: {
    title: 'Excluded ratings',
    valueLabel: (value) => (value ? ratingSourceLabel(value) : 'None excluded'),
  },
  position: { title: 'Badge position', images: 'Not for logos', valueLabel: positionName },
  badge_direction: { title: 'Badge direction', images: 'Not for logos', valueLabel: from(BADGE_DIRECTION_LABELS) },
  split: { title: 'Split badges', images: 'Posters', valueLabel: onOff },
  badge_style: { title: 'Badge style', valueLabel: badgeStyleLabel },
  label_style: { title: 'Label style', valueLabel: from(LABEL_STYLE_LABELS) },
  badge_size: { title: 'Badge size', valueLabel: from(BADGE_SIZE_LABELS) },
  font_size: { title: 'Font size', valueLabel: from(FONT_SIZE_LABELS) },
  badge_shape: { title: 'Badge shape', valueLabel: from(BADGE_SHAPE_LABELS) },
  badge_background: { title: 'Badge background', valueLabel: from(BADGE_BACKGROUND_LABELS) },
  edge_inset_x: { title: 'Horizontal edge inset', images: 'Backdrops', valueLabel: inset },
  edge_inset_y: { title: 'Vertical edge inset', images: 'Backdrops', valueLabel: inset },
}

/** Those that are new to this page come last, under the name of their parameter. */
export function describeSettings<T>(settings: Record<string, T>): (SettingInfo & { key: string; name: string; usage: T })[] {
  const known = Object.keys(SETTINGS).filter((key) => key in settings)
  const unknown = Object.keys(settings).filter((key) => !(key in SETTINGS))
  return [...known, ...unknown].map((key) => ({
    ...(SETTINGS[key] ?? { title: key, valueLabel: (value: string) => value }),
    key,
    name: settingName(key),
    usage: settings[key]!,
  }))
}

export const settingName = (key: string) => SETTINGS[key]?.name ?? SETTINGS[key]?.title ?? key

/** "Badge shape: Pill" */
export function choiceLabel({ setting, value }: SettingChoice): string {
  if (value === undefined) return settingName(setting)
  const label = SETTINGS[setting]?.valueLabel(value) ?? value
  // Only the first source of an order is known.
  return `${settingName(setting)}: ${setting === 'ratings_order' && value ? `${label} first` : label}`
}

/** Of the settings that applied to any request, those that none changed. */
export const neverChanged = (used: Record<string, { requests: number }>, changed: string[]) =>
  Object.keys(SETTINGS).filter((key) => used[key]?.requests && !changed.includes(key)).map(settingName)
