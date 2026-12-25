import { mount } from '@vue/test-utils'
import { describe, expect, it } from 'vitest'
import StackedColumns from '@/components/stats/StackedColumns.vue'

/** Width of the vertical axis, which the bars don't have. */
const GUTTER = 44

function labels(width: number, count: number, text: string) {
  const points = Array.from({ length: count }, () => ({ label: text, title: text, values: [1] }))
  const wrapper = mount(StackedColumns, {
    props: { points, series: [{ label: 'Images', color: 'red' }], active: null, width },
  })
  const plot = width - GUTTER
  return wrapper.findAll<HTMLElement>('[data-testid="axis-label"]').map(({ element }) => {
    const center = (parseFloat(element.style.left) / 100) * plot
    const half = (text.length * 7) / 2
    return element.style.left ? { left: center - half, right: center + half } : { left: plot - 2 * half, right: plot }
  })
}

describe('StackedColumns', () => {
  it('makes room for values with a unit', () => {
    const point = { label: 'Dec 24', title: 'Dec 24', values: [1] }
    const at = (format?: (value: number) => string) => {
      const props = { points: [point], series: [{ label: 'Bandwidth', color: 'red' }], active: null, width: 300, format }
      return parseFloat(mount(StackedColumns, { props }).get<HTMLElement>('[data-testid="columns"]').element.style.left)
    }
    expect(at()).toBe(GUTTER)
    expect(at((value) => `${value}.25 GB`)).toBeGreaterThan(GUTTER)
  })

  it.each(['10:00 AM', '10:00 a.m.', 'Dec 24'])('keeps labels like %s apart and in the plot at any width', (text) => {
    const wrong: string[] = []
    for (const count of [7, 24, 30, 90]) {
      for (const width of [280, 343, 380, 444, 560, 700, 820, 1000, 1168, 1400]) {
        const list = labels(width, count, text)
        const apart = list.every((label, i) => i === 0 || label.left > list[i - 1]!.right)
        const inside = list[list.length - 1]!.right <= width - GUTTER
        if (list.length < 2 || !apart || !inside) wrong.push(`${count} bars at ${width}px`)
      }
    }
    expect(wrong).toEqual([])
  })
})
