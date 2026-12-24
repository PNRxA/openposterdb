import { ID_TYPE_LABELS, type IdType } from '@/components/images/useImageListState'
import { IMAGE_SIZE_LABELS, type ImageSize } from '@/lib/cacheKey'
import { ALL_RATING_SOURCES, BADGE_STYLE_LABELS, IMAGE_SOURCE_LABELS, LANGUAGES } from '@/lib/constants'

/** What the server's codes are called. Codes that are new to this page are shown as they are. */
const SERVICES: Record<string, string> = {
  tmdb: 'TMDB',
  fanart: 'Fanart.tv',
  mdblist: 'MDBList',
  omdb: 'OMDb',
  trakt: 'Trakt',
}

export const serviceLabel = (service: string) => SERVICES[service] ?? service
export const idTypeLabel = (value: string) => ID_TYPE_LABELS[value as IdType] ?? value
export const sizeLabel = (value: string) => IMAGE_SIZE_LABELS[value as ImageSize] ?? value
export const languageLabel = (value: string) => LANGUAGES.find((l) => l.code === value)?.name ?? value
export const badgeStyleLabel = (value: string) => BADGE_STYLE_LABELS[value] ?? value
export const imageSourceLabel = (value: string) => IMAGE_SOURCE_LABELS[value] ?? value
export const ratingSourceLabel = (value: string) => ALL_RATING_SOURCES.find((s) => s.key === value)?.label ?? value
