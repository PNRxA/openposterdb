import { watch, type Ref } from 'vue'

/** Somewhere sensible for focus whose element is gone: the top of the page's content. */
export function focusPageHeading() {
  const heading = document.querySelector<HTMLElement>('main h1')
  if (!heading) return
  heading.tabIndex = -1
  heading.focus({ preventScroll: true })
}

/**
 * Gives focus back to whatever had it when the dialog opened. The dialog
 * primitive only does so for its own trigger, and these open from code.
 * Bind the result to `@close-auto-focus` of the dialog content.
 */
export function useReturnFocus(open: Ref<boolean>) {
  let opener: Element | null = null
  watch(
    open,
    (isOpen) => {
      if (isOpen) opener = document.activeElement
    },
    { flush: 'sync', immediate: true },
  )
  return (event: Event) => {
    event.preventDefault()
    if (opener instanceof HTMLElement && opener.isConnected && opener !== document.body) opener.focus()
    else focusPageHeading()
    opener = null
  }
}
