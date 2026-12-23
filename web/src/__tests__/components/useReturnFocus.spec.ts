import { afterEach, describe, expect, it } from 'vitest'
import { ref } from 'vue'
import { useReturnFocus } from '@/components/images/useReturnFocus'

describe('useReturnFocus', () => {
  afterEach(() => { document.body.innerHTML = '' })

  function openFrom(selector: string) {
    document.body.innerHTML = '<main><h1>Posters</h1><button id="row">Purge</button></main>'
    const open = ref(false)
    const restore = useReturnFocus(open)
    document.querySelector<HTMLElement>(selector)?.focus()
    open.value = true
    return () => restore(new Event('close', { cancelable: true }))
  }

  it('returns focus to what opened the dialog', () => {
    const close = openFrom('#row')
    ;(document.activeElement as HTMLElement).blur()
    close()
    expect(document.activeElement?.id).toBe('row')
  })

  it('goes to the page heading when the opener is gone', () => {
    const close = openFrom('#row')
    document.querySelector('#row')!.remove()
    close()
    expect(document.activeElement?.tagName).toBe('H1')
  })

  it('goes to the page heading when nothing had focus', () => {
    openFrom('#none')()
    expect(document.activeElement?.tagName).toBe('H1')
  })
})
