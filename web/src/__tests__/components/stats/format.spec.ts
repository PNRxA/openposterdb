import { afterEach, describe, expect, it } from 'vitest'
import { segments } from '@/components/stats/chart'
import { axisLabel, axisTicks, hitRate, longDay, percent, shortDay } from '@/components/stats/format'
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

  it('keeps small values visible', () => {
    expect(segments([1000, 1], 0.1).map((s) => s.size)).toEqual([98, 1])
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
