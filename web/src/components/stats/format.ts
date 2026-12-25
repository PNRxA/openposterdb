/** "0.4%". Never rounds to 0% or 100% what isn't; a dash when there is nothing to divide. */
export function percent(part: number, whole: number): string {
  if (!whole) return '—'
  const share = (part / whole) * 100
  const text = (n: number) => `${n.toLocaleString(undefined, { maximumFractionDigits: 1 })}%`
  if (share > 0 && share < 0.1) return `<${text(0.1)}`
  if (share > 99.9 && share < 100) return `>${text(99.9)}`
  return text(share)
}

/** Share of the served images that didn't have to be made. */
export function hitRate({ hits, renders }: { hits: number; renders: number }): string {
  return percent(hits, hits + renders)
}

const BYTE_UNITS = ['B', 'kB', 'MB', 'GB', 'TB', 'PB']
/** "12.3 GB", in the unit that suits `max`: the values of an axis share that of the largest. */
export function bytes(value: number, max = value): string {
  let unit = 0
  let size = 1
  // From 999.5 on, three digits would round to 1,000.
  while (max / size >= 999.5 && unit < BYTE_UNITS.length - 1) {
    size *= 1000
    unit++
  }
  return `${(value / size).toLocaleString(undefined, { maximumSignificantDigits: 3 })} ${BYTE_UNITS[unit]}`
}

/** Whole, evenly spaced axis values from 0 to at least `max`. */
export function axisTicks(max: number): number[] {
  const rough = Math.max(1, max / 4)
  const magnitude = 10 ** Math.floor(Math.log10(rough))
  const step = [1, 2, 2.5, 5, 10].map((n) => n * magnitude).find((n) => n >= rough && Number.isInteger(n))!
  const count = Math.max(1, Math.ceil(max / step))
  return Array.from({ length: count + 1 }, (_, i) => i * step)
}

/** Axis labels are written out up to 10,000 and shortened beyond, all in one style. */
export function axisLabel(value: number, max: number): string {
  return value.toLocaleString(undefined, max < 10_000 ? {} : { notation: 'compact' })
}

// The server's days are UTC days. In the reader's time zone they could show as the day before.
const utc = (date: Date, options: Intl.DateTimeFormatOptions) =>
  date.toLocaleDateString(undefined, { ...options, timeZone: 'UTC' })

/** "Dec 24", for a UTC day. */
export const shortDay = (date: Date) => utc(date, { day: 'numeric', month: 'short' })
/** "Thu, Dec 24, 2026", for a UTC day. */
export const longDay = (date: Date) =>
  utc(date, { weekday: 'short', day: 'numeric', month: 'short', year: 'numeric' })

/** Local time of day. */
export const clock = (date: Date) => date.toLocaleTimeString(undefined, { hour: '2-digit', minute: '2-digit' })
/** Local date and time. */
export const dayAndClock = (date: Date) =>
  `${date.toLocaleDateString(undefined, { weekday: 'short', day: 'numeric', month: 'short' })}, ${clock(date)}`
/** Local time of day, with the date unless it is today. */
export const recent = (date: Date) =>
  date.toDateString() === new Date().toDateString() ? clock(date) : dayAndClock(date)
