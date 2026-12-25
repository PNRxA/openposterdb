import type { CdnCounts, RequestCounts } from '@/lib/api'
import { clock, dayAndClock, longDay, shortDay } from './format'

export interface ChartSeries {
  label: string
  /** CSS color. */
  color: string
}

export interface ChartPoint {
  /** For the axis. */
  label: string
  /** For the tooltip and the table, where there is room. */
  title: string
  /** One per series. */
  values: number[]
}

export const pointTotal = (point: ChartPoint) => point.values.reduce((sum, value) => sum + value, 0)

/** How a request can end, in stacking order. */
const OUTCOMES: (ChartSeries & { key: keyof RequestCounts })[] = [
  { key: 'hits', label: 'Hits', color: 'var(--chart-1)' },
  { key: 'renders', label: 'Rendered', color: 'var(--chart-2)' },
  { key: 'redirects', label: 'Redirects', color: 'var(--chart-3)' },
  { key: 'client_errors', label: 'Client errors', color: 'var(--chart-4)' },
  { key: 'server_errors', label: 'Server errors', color: 'var(--chart-5)' },
]
/** What hits are called depends on where the server keeps its images. */
export const outcomeSeries = (hits: string): ChartSeries[] =>
  OUTCOMES.map((outcome) => (outcome.key === 'hits' ? { ...outcome, label: hits } : outcome))
export const outcomeValues = (counts: RequestCounts) => OUTCOMES.map(({ key }) => counts[key])

/**
 * Who answered a request at the CDN, in stacking order. What was sent on has
 * another color than the server's renders, as it can be a hit there. Any two of
 * these colors can be told apart, so the middle one may be zero.
 */
const CDN_OUTCOMES: (ChartSeries & { value: (counts: CdnCounts) => number })[] = [
  { label: 'From the CDN', color: 'var(--chart-1)', value: (c) => c.hits },
  { label: 'Sent on to the server', color: 'var(--chart-3)', value: sentOn },
  { label: 'Answered by Cloudflare itself', color: 'var(--chart-2)', value: (c) => c.no_cache },
]
export function sentOn({ requests, hits, no_cache }: CdnCounts): number {
  return requests - hits - no_cache
}
/** Most sites have none of the last kind, so it is left out unless there are any. */
export const cdnOutcomes = (totals: CdnCounts) => (totals.no_cache ? CDN_OUTCOMES : CDN_OUTCOMES.slice(0, 2))

/** What a bucket of an hour or a UTC day is called. */
export function bucketName(start: number, secs: number, soFar: boolean): { label: string; title: string } {
  const from = new Date(start * 1000)
  const hourly = secs < 86400
  const title = hourly ? `${dayAndClock(from)} to ${clock(new Date((start + secs) * 1000))}` : longDay(from)
  return { label: hourly ? clock(from) : shortDay(from), title: soFar ? `${title} (so far)` : title }
}

/** When the counts begin, if that is after the first bucket. Otherwise empty. */
export function lateStart(
  since: number | null | undefined,
  { buckets: [first], bucket_secs }: { buckets: { start: number }[]; bucket_secs: number },
): string {
  if (!since || !first || since < first.start + bucket_secs) return ''
  const date = new Date(since * 1000)
  return bucket_secs < 86400 ? dayAndClock(date) : longDay(date)
}

/**
 * Stacked segments in pixels, bottom or left one first. They never overlap or
 * go beyond the bar's length, which is at least 1px. Anything above zero stays
 * visible at 1px or more, at the cost of the largest segments. In a bar too
 * short for that, only the largest values are drawn.
 */
export function segments(values: number[], scale: number): { index: number; start: number; size: number }[] {
  let shown = values.flatMap((value, index) => (value > 0 ? [{ value, index }] : []))
  if (!shown.length) return []
  const length = Math.max(1, shown.reduce((sum, { value }) => sum + value, 0) * scale)
  const room = Math.floor(length)
  if (shown.length > room) {
    const kept = new Set([...shown].sort((a, b) => b.value - a.value).slice(0, room))
    shown = shown.filter((segment) => kept.has(segment))
  }
  const count = shown.length
  // The gap between segments narrows where there is no room for it.
  const gap = [2, 1, 0].find((px) => count + (count - 1) * px <= length)!
  const sizes = shown.map(({ value }, i) => Math.max(1, value * scale - (i < count - 1 ? gap : 0)))

  // The end of the bar has to stay true to the axis: what the small segments
  // got extra, or left out ones had, goes off or on the largest.
  let excess = sizes.reduce((sum, size) => sum + size, 0) + (count - 1) * gap - length
  const largestFirst = sizes.map((_, i) => i).sort((a, b) => sizes[b]! - sizes[a]!)
  for (const i of largestFirst) {
    const size = Math.max(1, sizes[i]! - excess)
    excess -= sizes[i]! - size
    sizes[i] = size
  }

  let end = 0
  return shown.map(({ index }, i) => {
    const start = end
    end += sizes[i]! + gap
    return { index, start, size: sizes[i]! }
  })
}
