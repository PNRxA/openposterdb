import { afterEach, describe, expect, it } from 'vitest'
import { mount, type VueWrapper } from '@vue/test-utils'
import RatingSourceList from '@/components/settings/RatingSourceList.vue'
import { ALL_RATING_SOURCES } from '@/lib/constants'

let wrapper: VueWrapper
afterEach(() => wrapper.unmount())

function mountList(order: string[] = ['imdb', 'tmdb', 'rt'], excluded: string[] = []) {
  wrapper = mount(RatingSourceList, {
    attachTo: document.body,
    props: {
      order,
      excluded,
      'onUpdate:order': (v: string[]) => wrapper.setProps({ order: v }),
      'onUpdate:excluded': (v: string[]) => wrapper.setProps({ excluded: v }),
    },
  })
  return wrapper
}

const rows = () => wrapper.findAll('li')
const labels = () => wrapper.findAll('[data-source-label]').map((l) => l.text())
const move = (name: string, direction: 'up' | 'down') => wrapper.find(`[aria-label="Move ${name} ${direction}"]`)
const show = (key: string) => wrapper.find(`[data-testid="source-${key}"]`)

describe('RatingSourceList', () => {
  it('lists the sources in order, numbered from 1', () => {
    mountList()
    expect(labels()).toEqual(['IMDb', 'TMDB', 'Rotten Tomatoes (Critics)'])
    expect(rows().map((r) => r.find('span').text())).toEqual(['1', '2', '3'])
  })

  it('gives all 10 sources a logo, two move buttons and a switch', () => {
    mountList(ALL_RATING_SOURCES.map((s) => s.key))
    expect(rows()).toHaveLength(10)
    for (const row of rows()) {
      expect(row.find('img').attributes('src')).toMatch(/^\/icons\/official\/\w+\.webp$/)
      expect(row.findAll('[data-move]')).toHaveLength(2)
      expect(row.findAll('[role="switch"]')).toHaveLength(1)
    }
  })

  it('falls back to the key for a source it does not know', () => {
    mountList(['unknown_source'])
    expect(labels()).toEqual(['unknown_source'])
    expect(wrapper.find('img').exists()).toBe(false)
  })

  it('can move every source except the first up and the last down', () => {
    mountList()
    const disabled = wrapper.findAll<HTMLButtonElement>('[data-move]').map((b) => b.element.disabled)
    expect(disabled).toEqual([true, false, false, false, false, true])
  })

  it('cannot move a source that is alone', () => {
    mountList(['imdb'])
    expect(wrapper.findAll<HTMLButtonElement>('[data-move]').map((b) => b.element.disabled)).toEqual([true, true])
  })

  it('moves a source up and down', async () => {
    mountList()
    await move('TMDB', 'up').trigger('click')
    expect(wrapper.emitted('update:order')).toEqual([[['tmdb', 'imdb', 'rt']]])
    await move('TMDB', 'down').trigger('click')
    await move('TMDB', 'down').trigger('click')
    expect(labels()).toEqual(['IMDb', 'Rotten Tomatoes (Critics)', 'TMDB'])
  })

  it('does nothing when a disabled move button is clicked', async () => {
    mountList(['imdb', 'tmdb'])
    await move('IMDb', 'up').trigger('click')
    await move('TMDB', 'down').trigger('click')
    expect(wrapper.emitted('update:order')).toBeUndefined()
  })

  it('keeps focus on the source it moved and announces the new position', async () => {
    mountList()
    await move('TMDB', 'up').trigger('click')
    // Now first, so its "up" is disabled and "down" takes the focus.
    expect(document.activeElement?.getAttribute('aria-label')).toBe('Move TMDB down')
    expect(wrapper.find('[aria-live]').text()).toBe('TMDB, position 1 of 3')
  })

  it('strikes through excluded sources only and switches them off', () => {
    mountList(['imdb', 'tmdb', 'rt'], ['tmdb'])
    const struck = wrapper.findAll('[data-source-label]').map((l) => l.classes().includes('line-through'))
    expect(struck).toEqual([false, true, false])
    expect(show('tmdb').attributes('aria-checked')).toBe('false')
    expect(show('imdb').attributes('aria-checked')).toBe('true')
  })

  it('can still move an excluded source', async () => {
    mountList(['imdb', 'tmdb', 'rt'], ['tmdb'])
    await move('TMDB', 'up').trigger('click')
    expect(wrapper.emitted('update:order')![0]).toEqual([['tmdb', 'imdb', 'rt']])
  })

  it('excludes and includes sources, keeping the excluded keys in one order', async () => {
    mountList()
    await show('rt').trigger('click')
    await show('imdb').trigger('click')
    expect(wrapper.emitted('update:excluded')).toEqual([[['rt']], [['imdb', 'rt']]])
    await show('rt').trigger('click')
    expect(wrapper.emitted('update:excluded')![2]).toEqual([['imdb']])
    expect(wrapper.emitted('update:order')).toBeUndefined()
  })
})
