import { describe, it, expect } from 'vitest'
import { mount, type VueWrapper } from '@vue/test-utils'
import SegmentedControl from '@/components/SegmentedControl.vue'
import PositionPicker from '@/components/PositionPicker.vue'
import ToggleSwitch from '@/components/ToggleSwitch.vue'
import NumberStepper from '@/components/NumberStepper.vue'
import StatusNote from '@/components/StatusNote.vue'
import PageHeader from '@/components/PageHeader.vue'
import { Checkbox } from '@/components/ui/checkbox'

const emitted = (w: VueWrapper) => (w.emitted('update:modelValue') ?? []).map((e) => e[0])

describe('SegmentedControl', () => {
  const options = [
    { value: 'xs', label: 'XS', ariaLabel: 'Extra small' },
    { value: 's', label: 'S', ariaLabel: 'Small' },
    { value: 'm', label: 'M', ariaLabel: 'Medium' },
  ]
  const mountIt = (props = {}) =>
    mount(SegmentedControl, {
      props: { options, modelValue: 's', ...props },
      attrs: { 'aria-label': 'Badge size', 'data-testid': 'size' },
      attachTo: document.body,
    })

  it('is a labelled radio group with one checked option', () => {
    const w = mountIt()
    const group = w.get('[role="radiogroup"]')
    expect(group.attributes('aria-label')).toBe('Badge size')
    expect(group.attributes('data-testid')).toBe('size')
    expect(w.findAll('[role="radio"]').map((r) => r.attributes('aria-checked'))).toEqual(['false', 'true', 'false'])
    expect(w.get('[data-testid="size-m"]').attributes('aria-label')).toBe('Medium')
    w.unmount()
  })

  it('emits the clicked value', async () => {
    const w = mountIt()
    await w.get('[data-testid="size-m"]').trigger('click')
    expect(emitted(w)).toEqual(['m'])
    w.unmount()
  })

  it('moves with the arrow keys', async () => {
    const w = mountIt()
    await w.get('[data-testid="size-s"]').trigger('keydown', { key: 'ArrowRight' })
    expect(emitted(w)).toEqual(['m'])
    expect(document.activeElement).toBe(w.get('[data-testid="size-m"]').element)
    await w.get('[data-testid="size-m"]').trigger('keydown', { key: 'ArrowRight' })
    expect(emitted(w)).toEqual(['m', 'xs'])
    w.unmount()
  })

  it('does nothing when disabled', async () => {
    const w = mountIt({ disabled: true })
    await w.get('[data-testid="size-m"]').trigger('click')
    expect(emitted(w)).toEqual([])
    w.unmount()
  })
})

describe('PositionPicker', () => {
  const mountIt = (modelValue: string | undefined, props = {}) =>
    mount(PositionPicker, {
      props: { modelValue, ...props },
      attrs: { 'aria-label': 'Badge position', 'data-testid': 'pos' },
      attachTo: document.body,
    })

  it('offers eight named positions and prints the chosen one', () => {
    const w = mountIt('bc')
    expect(w.findAll('[role="radio"]').map((r) => r.attributes('aria-label'))).toEqual([
      'Top left', 'Top center', 'Top right', 'Left', 'Right', 'Bottom left', 'Bottom center', 'Bottom right',
    ])
    expect(w.get('[aria-checked="true"]').attributes('data-testid')).toBe('pos-bc')
    expect(w.get('[data-testid="pos-name"]').text()).toBe('Bottom center')
    w.unmount()
  })

  it('can leave the name to the caller', () => {
    const w = mountIt('bc', { showName: false })
    expect(w.text()).toBe('')
    w.unmount()
  })

  it.each([
    ['tl', 'ArrowRight', 'tc'],
    ['tl', 'ArrowDown', 'l'],
    ['tc', 'ArrowDown', 'bc'],
    ['l', 'ArrowRight', 'r'],
    ['bc', 'ArrowUp', 'tc'],
  ])('from %s, %s selects %s', async (from, key, to) => {
    const w = mountIt(from)
    await w.get(`[data-testid="pos-${from}"]`).trigger('keydown', { key })
    expect(emitted(w)).toEqual([to])
    expect(document.activeElement?.getAttribute('data-position')).toBe(to)
    w.unmount()
  })

  it('stops at the edge', async () => {
    const w = mountIt('tl')
    await w.get('[data-testid="pos-tl"]').trigger('keydown', { key: 'ArrowUp' })
    expect(emitted(w)).toEqual([])
    w.unmount()
  })

  it('stays reachable by Tab without a value', () => {
    const w = mountIt(undefined)
    expect(w.findAll('[tabindex="0"]')).toHaveLength(1)
    w.unmount()
  })
})

describe('ToggleSwitch', () => {
  it('is a switch that emits the new state', async () => {
    const w = mount(ToggleSwitch, { props: { modelValue: false }, attrs: { 'aria-label': 'Blur', 'data-testid': 'blur' } })
    const sw = w.get('[data-testid="blur"]')
    expect(sw.attributes('role')).toBe('switch')
    expect(sw.attributes('aria-checked')).toBe('false')
    await sw.trigger('click')
    expect(emitted(w)).toEqual([true])
  })
})

describe('NumberStepper', () => {
  const mountIt = (modelValue: number | undefined, props = {}) =>
    mount(NumberStepper, {
      props: { modelValue, min: 0, max: 10, label: 'ratings', ...props },
      attrs: { id: 'n', 'data-testid': 'n' },
    })

  it('steps within its limits', async () => {
    const w = mountIt(9)
    await w.get('[aria-label="Increase ratings"]').trigger('click')
    expect(emitted(w)).toEqual([10])
    expect(w.get('[data-testid="n-increase"]').attributes('disabled')).toBeDefined()
    await w.get('[data-testid="n-decrease"]').trigger('click')
    expect(emitted(w)).toEqual([10, 9])
  })

  it('accepts typing', async () => {
    const w = mountIt(3)
    await w.get('input').setValue('7')
    expect(emitted(w)).toEqual([7])
    expect(w.get('input').attributes('aria-valuenow')).toBe('7')
  })

  it('never emits NaN and restores the value on leaving an empty field', async () => {
    const w = mountIt(3)
    for (const text of ['', 'abc', '-', '1.5', 'NaN']) await w.get('input').setValue(text)
    expect(emitted(w)).toEqual([])
    await w.get('input').trigger('blur')
    expect(w.get('input').element.value).toBe('3')
  })

  it('clamps an out-of-range entry on leaving the field', async () => {
    const w = mountIt(3)
    await w.get('input').setValue('99')
    expect(emitted(w)).toEqual([])
    await w.get('input').trigger('blur')
    expect(emitted(w)).toEqual([10])
    expect(w.get('input').element.value).toBe('10')
  })

  it('copes with a missing or NaN value', async () => {
    for (const value of [undefined, NaN]) {
      const w = mountIt(value, { min: 2 })
      expect(w.get('input').element.value).toBe('')
      await w.get('input').trigger('keydown', { key: 'ArrowUp' })
      expect(emitted(w)).toEqual([2])
    }
  })

  it('follows outside changes', async () => {
    const w = mountIt(3)
    await w.setProps({ modelValue: 5 })
    expect(w.get('input').element.value).toBe('5')
  })
})

describe('Checkbox', () => {
  it('shows a mixed state', async () => {
    const w = mount(Checkbox, { props: { modelValue: 'indeterminate' } })
    expect(w.get('[role="checkbox"]').attributes('aria-checked')).toBe('mixed')
    expect(w.find('.lucide-minus').exists()).toBe(true)
    await w.setProps({ modelValue: true })
    expect(w.find('.lucide-minus').exists()).toBe(false)
    expect(w.find('.lucide-check').exists()).toBe(true)
  })
})

describe('StatusNote', () => {
  it('announces each state from one live region', async () => {
    const w = mount(StatusNote, { props: { status: 'idle' } })
    expect(w.get('[role="status"]').text()).toBe('')
    await w.setProps({ status: 'saving' })
    expect(w.text()).toBe('Saving...')
    await w.setProps({ status: 'saved' })
    expect(w.text()).toBe('Saved')
    await w.setProps({ status: 'error', error: 'Bad language' })
    expect(w.text()).toBe('Bad language')
  })
})

describe('PageHeader', () => {
  it('renders title, detail and actions', () => {
    const w = mount(PageHeader, { props: { title: 'Posters', detail: '2 cached' }, slots: { actions: '<button>Go</button>' } })
    expect(w.get('h1').text()).toBe('Posters')
    expect(w.get('p').text()).toBe('2 cached')
    expect(w.get('button').text()).toBe('Go')
  })
})
