/** Thumbnails are resized on the server on demand, so only a few are requested at once. */
export const THUMB_CONCURRENCY = 6

type Task = () => Promise<void>

const waiting: Task[] = []
let running = 0

function pump() {
  while (running < THUMB_CONCURRENCY && waiting.length) {
    const task = waiting.shift()!
    running++
    task().finally(() => {
      running--
      pump()
    })
  }
}

/** Queue a load. The returned function drops it again if it hasn't started. */
export function enqueueThumb(task: Task): () => void {
  waiting.push(task)
  pump()
  return () => {
    const index = waiting.indexOf(task)
    if (index !== -1) waiting.splice(index, 1)
  }
}
