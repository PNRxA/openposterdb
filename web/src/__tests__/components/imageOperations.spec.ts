import { describe, it, expect } from 'vitest'
import { canRefetch, clearProblem, readError, runPool } from '@/components/images/operations'

describe('canRefetch', () => {
  it.each([
    ['poster', 'imdb', 'tt0111161', true],
    ['poster', 'imdb', 'TT0111161', true],
    ['poster', 'imdb', 'episode-tt14786934-S1E1', true],
    ['poster', 'imdb', 'tt1:logo:fanart', false],
    ['poster', 'tmdb', 'movie-550', true],
    ['poster', 'tmdb', 'series-1396', true],
    ['poster', 'tmdb', '550', false],
    ['episode', 'tmdb', 'episode-1396-s1e2', true],
    ['episode', 'tmdb', 'series-1396', false],
    ['episode', 'tvdb', '79168', true],
    ['poster', 'tvdb', 'episode-81189-S3E5', true],
    ['poster', 'tvdb', '', false],
    ['poster', 'other', 'tt1', false],
  ] as const)('%s %s/%s: %s', (kind, idType, titleId, expected) => {
    expect(canRefetch(kind, { idType, titleId })).toBe(expected)
  })
})

describe('readError', () => {
  it.each([
    ["the server's message", JSON.stringify({ error: 'Invalid ID' }), 'Invalid ID'],
    ['the status for a page of a proxy', '<html>Bad gateway</html>', 'Error 502'],
    ['the status for JSON without a message', '{}', 'Error 502'],
    ['the status for an empty body', '', 'Error 502'],
  ])('gives %s', async (_, body, expected) => {
    expect(await readError(new Response(body, { status: 502 }))).toBe(expected)
  })
})

describe('clearProblem', () => {
  it('says that the clear may go on only when that can be', () => {
    expect(clearProblem({ error: 'Unauthorized', unknown: false })).toBe('Unauthorized')
    expect(clearProblem({ error: 'Error 504', unknown: true })).toBe(
      'Error 504. The server may still be clearing. Refresh later to see what is left.',
    )
  })
})

describe('runPool', () => {
  it('never runs more than the limit at once', async () => {
    let running = 0
    let most = 0
    const seen: number[] = []
    await runPool([1, 2, 3, 4, 5, 6, 7], 3, async (n) => {
      most = Math.max(most, ++running)
      await new Promise((r) => setTimeout(r, 1))
      running--
      seen.push(n)
    })
    expect(most).toBe(3)
    expect(seen.sort()).toEqual([1, 2, 3, 4, 5, 6, 7])
  })

  it('starts nothing new once stopped', async () => {
    const seen: number[] = []
    await runPool([1, 2, 3, 4], 1, async (n) => void seen.push(n), () => seen.length >= 2)
    expect(seen).toEqual([1, 2])
  })
})
