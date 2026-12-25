import { afterEach, describe, expect, it } from 'vitest'
import { bucketName, lateStart, segments } from '@/components/stats/chart'
import { axisLabel, axisTicks, bytes, clock, dayAndClock, hitRate, longDay, percent, recent, shortDay } from '@/components/stats/format'
import { badgeStyleLabel, languageLabel, ratingSourceLabel, serviceLabel, sizeLabel } from '@/components/stats/labels'

describe('percent', () => {
  it('has at most one decimal', () => {
    expect(percent(1, 3)).toBe('33.3%')
    expect(percent(0, 3)).toBe('0%')
    expect(percent(3, 3)).toBe('100%')
  })

  it('does not round to none or all', () => {
    expect(percent(1, 100_000)).toBe('<0.1%')
    expect(percent(99_999, 100_000)).toBe('>99.9%')
  })

  it('is a dash when there is nothing to divide', () => {
    expect(percent(0, 0)).toBe('—')
    expect(hitRate({ hits: 0, renders: 0 })).toBe('—')
    expect(hitRate({ hits: 3, renders: 1 })).toBe('75%')
  })
})

describe('axis', () => {
  it.each([
    [0, [0, 1]],
    [1, [0, 1]],
    [3, [0, 1, 2, 3]],
    [9, [0, 5, 10]],
    [100, [0, 25, 50, 75, 100]],
    [8044, [0, 2500, 5000, 7500, 10_000]],
  ])('covers %i in whole steps', (max, ticks) => {
    expect(axisTicks(max)).toEqual(ticks)
  })

  it('shortens large values only', () => {
    expect(axisLabel(5000, 7500)).toBe('5,000')
    expect(axisLabel(5000, 10_000)).toBe('5K')
  })
})

describe('bytes', () => {
  it.each([
    [0, '0 B'],
    [999, '999 B'],
    [1000, '1 kB'],
    [12_345_678, '12.3 MB'],
    [999_499_999, '999 MB'],
    [999_500_000, '1 GB'],
    [4_560_000_000_000, '4.56 TB'],
    [2e18, '2,000 PB'],
  ])('writes %i as %s', (value, text) => {
    expect(bytes(value)).toBe(text)
  })

  it('has one unit and even steps on an axis', () => {
    const labels = (max: number) => {
      const ticks = axisTicks(max)
      return ticks.map((tick) => bytes(tick, ticks[ticks.length - 1]))
    }
    expect(labels(8.3e9)).toEqual(['0 GB', '2.5 GB', '5 GB', '7.5 GB', '10 GB'])
    expect(labels(9e8)).toEqual(['0 GB', '0.25 GB', '0.5 GB', '0.75 GB', '1 GB'])
    expect(labels(7e8)).toEqual(['0 MB', '200 MB', '400 MB', '600 MB', '800 MB'])
  })
})

describe('times', () => {
  it('have the date unless it is today', () => {
    const now = new Date()
    expect(recent(now)).toBe(clock(now))
    const before = new Date(now.getTime() - 86400_000 * 2)
    expect(recent(before)).toBe(dayAndClock(before))
  })

  it('names buckets', () => {
    const day = Date.UTC(2026, 11, 24) / 1000
    expect(bucketName(day, 86400, true)).toEqual({ label: 'Dec 24', title: 'Thu, Dec 24, 2026 (so far)' })
    const start = new Date(day * 1000)
    const end = new Date((day + 3600) * 1000)
    expect(bucketName(day, 3600, false)).toEqual({ label: clock(start), title: `${dayAndClock(start)} to ${clock(end)}` })
  })

  it('says when counts begin only if they miss a whole bucket', () => {
    const range = { buckets: [{ start: 86400 }], bucket_secs: 86400 }
    expect(lateStart(null, range)).toBe('')
    expect(lateStart(86400 * 2 - 1, range)).toBe('')
    expect(lateStart(86400 * 2, range)).toBe('Sat, Jan 3, 1970')
    expect(lateStart(86400 * 2, { buckets: [], bucket_secs: 86400 })).toBe('')
  })
})

describe('days', () => {
  const zone = process.env.TZ
  afterEach(() => {
    if (zone === undefined) delete process.env.TZ
    else process.env.TZ = zone
  })

  it.each(['America/Los_Angeles', 'UTC', 'Australia/Sydney'])('stay UTC days in %s', (tz) => {
    process.env.TZ = tz
    for (const time of ['00:00', '23:59']) {
      const date = new Date(`2026-12-24T${time}:00Z`)
      expect(shortDay(date)).toMatch(/24/)
      expect(longDay(date)).toMatch(/Thu.*24/)
    }
  })
})

describe('segments', () => {
  it('stacks with a gap and skips zeros', () => {
    expect(segments([50, 0, 30, 20], 1)).toEqual([
      { index: 0, start: 0, size: 48 },
      { index: 2, start: 50, size: 28 },
      { index: 3, start: 80, size: 20 },
    ])
  })

  it('takes the room for small values from the largest', () => {
    const list = segments([9000, 1, 1, 1, 1], 176 / 10_000)
    expect(list.map((s) => s.index)).toEqual([0, 1, 2, 3, 4])
    expect(list.slice(1).map((s) => s.size)).toEqual([1, 1, 1, 1])
    // 1px each and four gaps of 2px.
    expect(list[0]!.size).toBeCloseTo(9004 * (176 / 10_000) - 12)
  })

  it('draws the largest values in a bar too short for all', () => {
    expect(segments([1, 5, 0, 3, 1], 0.2)).toEqual([
      { index: 1, start: 0, size: 1 },
      { index: 3, start: 1, size: 1 },
    ])
    expect(segments([3, 1], 0.001)).toEqual([{ index: 0, start: 0, size: 1 }])
    expect(segments([0, 0], 1)).toEqual([])
  })

  it.each([
    [[9000, 1, 1, 1, 1]],
    [[1, 1, 1, 1, 9000]],
    [[1, 1, 1, 1, 1]],
    [[5, 4, 3, 2, 1]],
    [[400, 1, 300, 0, 2]],
    [[0, 0, 0, 0, 7]],
    [[50, 50, 1, 1, 1]],
  ])('never overlaps, hides or outgrows a bar of %j', (values) => {
    const total = values.reduce((sum, value) => sum + value, 0)
    const wrong: string[] = []
    for (let length = 0; length <= 176; length += 0.25) {
      const list = segments(values, length / total)
      let end = 0
      for (const { start, size } of list) {
        if (start < end - 1e-6 || size < 1) wrong.push(`segment at ${start} in ${length}px`)
        end = start + size
      }
      // The top of the bar is where the axis says it is.
      if (Math.abs(end - Math.max(1, length)) > 1e-6) wrong.push(`ends at ${end} in ${length}px`)
      if (length >= 5 && list.length < values.filter(Boolean).length) wrong.push(`hides some in ${length}px`)
    }
    expect(wrong).toEqual([])
  })
})

describe('labels', () => {
  it('names known codes and passes on the others', () => {
    expect(languageLabel('pt-BR')).toBe('Portuguese (Brazil)')
    expect(sizeLabel('very-large')).toBe('Very large')
    expect(badgeStyleLabel('h')).toBe('Horizontal')
    expect(ratingSourceLabel('lb')).toBe('Letterboxd')
    expect(serviceLabel('omdb')).toBe('OMDb')
    expect(serviceLabel('new')).toBe('new')
    expect(languageLabel('xx')).toBe('xx')
  })
})
