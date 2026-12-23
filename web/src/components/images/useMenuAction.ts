/**
 * Runs a menu item's action once the menu has closed and handed focus back to
 * its trigger. A dialog opened earlier would take the vanishing item as the
 * place to return focus to.
 */
export function useMenuAction() {
  let pending: (() => void) | undefined
  return {
    choose(action: () => void) {
      pending = action
    },
    /** Bind to `@close-auto-focus` of the menu content. */
    onClosed() {
      const action = pending
      pending = undefined
      // The trigger is focused in a timeout queued about now; run after it.
      if (action) setTimeout(() => setTimeout(action))
    },
  }
}
