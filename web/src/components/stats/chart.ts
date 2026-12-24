import type { RequestCounts } from '@/lib/api'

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
  { key: 'hits', label: 'From cache', color: 'var(--chart-1)' },
  { key: 'renders', label: 'Rendered', color: 'var(--chart-2)' },
  { key: 'redirects', label: 'Redirects', color: 'var(--chart-3)' },
  { key: 'client_errors', label: 'Client errors', color: 'var(--chart-4)' },
  { key: 'server_errors', label: 'Server errors', color: 'var(--chart-5)' },
]
export const OUTCOME_SERIES: ChartSeries[] = OUTCOMES
export const outcomeValues = (counts: RequestCounts) => OUTCOMES.map(({ key }) => counts[key])

const GAP = 2

/**
 * Stacked segments in pixels, bottom or left one first. A 2px gap separates
 * them, and anything above zero stays visible.
 */
export function segments(values: number[], scale: number): { index: number; start: number; size: number }[] {
  const shown = values.flatMap((value, index) => (value > 0 ? [{ value, index }] : []))
  let sum = 0
  return shown.map(({ value, index }, i) => {
    const start = sum * scale
    sum += value
    return { index, start, size: Math.max(1, value * scale - (i < shown.length - 1 ? GAP : 0)) }
  })
}
