type Task = () => Promise<void>

/** Thumbnails are resized on the server on demand, so only a few are requested at once. */
export const THUMB_CONCURRENCY = 6

/**
 * Full images that may have to come from the CDN or be made again, which can take
 * seconds. Fewer than the six connections that a browser opens to one HTTP/1.1
 * server, so that quick thumbnails and opened images still get through.
 */
export const FULL_IMAGE_CONCURRENCY = 3

function createQueue(limit: number) {
  const waiting: Task[] = []
  let running = 0

  function pump() {
    while (running < limit && waiting.length) {
      const task = waiting.shift()!
      running++
      task().finally(() => {
        running--
        pump()
      })
    }
  }

  /** Queue a load. The returned function drops it again and tells whether it could: not once it has started. */
  return (task: Task): (() => boolean) => {
    waiting.push(task)
    pump()
    return () => {
      const index = waiting.indexOf(task)
      if (index === -1) return false
      waiting.splice(index, 1)
      return true
    }
  }
}

export const enqueueThumb = createQueue(THUMB_CONCURRENCY)
export const enqueueFullImage = createQueue(FULL_IMAGE_CONCURRENCY)
