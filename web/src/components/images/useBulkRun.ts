import { computed, onScopeDispose, ref, shallowRef } from 'vue'
import { BULK_CONCURRENCY, runPool } from './operations'

export interface BulkFailure {
  id: string
  message: string
}

const warnBeforeLeaving = (event: Event) => event.preventDefault()

/** State of one bulk job: progress, stopping, and what went wrong per item. */
export function useBulkRun() {
  const phase = ref<'idle' | 'running' | 'finished'>('idle')
  const total = ref(0)
  const finished = ref(0)
  const failures = shallowRef<BulkFailure[]>([])
  const stopping = ref(false)
  const notStarted = computed(() => total.value - finished.value)

  function reset() {
    phase.value = 'idle'
    total.value = 0
    finished.value = 0
    failures.value = []
    stopping.value = false
  }

  /** `fn` resolves to a failure, or null when the item went through. */
  async function run<T>(items: readonly T[], fn: (item: T) => Promise<BulkFailure | null>) {
    reset()
    phase.value = 'running'
    total.value = items.length
    // Closing or reloading the page would end the job halfway.
    window.addEventListener('beforeunload', warnBeforeLeaving)
    await runPool(
      items,
      BULK_CONCURRENCY,
      async (item) => {
        const failure = await fn(item)
        if (failure) failures.value = [...failures.value, failure]
        finished.value++
      },
      () => stopping.value,
    )
    window.removeEventListener('beforeunload', warnBeforeLeaving)
    phase.value = 'finished'
  }

  /** Lets running items finish and starts no more. */
  function stop() {
    stopping.value = true
  }
  // Nobody would see the rest of the results after leaving the page.
  onScopeDispose(stop)

  return { phase, total, finished, failures, stopping, notStarted, reset, run, stop }
}
