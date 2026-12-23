import { existsSync, readFileSync } from 'node:fs'
import { resolve } from 'node:path'
import { describe, expect, it } from 'vitest'
import { EXAMPLE_TITLES, exampleFor, idProblem, STARTER_IDS } from '@/components/landing/examples'
import { BUILT_IN_DEFAULTS, type IdType, type ImageType } from '@/components/landing/useImageOptions'

const ask = (type: ImageType, changes: Record<string, string> = {}, more: Partial<Parameters<typeof exampleFor>[0]> = {}) =>
  exampleFor({
    type,
    idType: 'imdb',
    id: type === 'episode' ? STARTER_IDS.imdb.episode : STARTER_IDS.imdb.title,
    values: { ...BUILT_IN_DEFAULTS[type], ...changes },
    other: false,
    lastChanged: Object.keys(changes).pop(),
    ...more,
  })

/** Bundled as .jpg or .png; the build turns them into .webp. */
const bundled = (src: string) => {
  const base = resolve(__dirname, '../../../../public', src.slice(1).replace(/\.webp$/, ''))
  return existsSync(`${base}.jpg`) || existsSync(`${base}.png`)
}

describe('idProblem', () => {
  it('accepts every starting ID', () => {
    for (const type of ['imdb', 'tmdb', 'tvdb'] as IdType[]) {
      expect(idProblem(type, STARTER_IDS[type].title)).toBe('')
      expect(idProblem(type, STARTER_IDS[type].episode)).toBe('')
    }
  })
  it('takes season and episode in either case, like the server', () => {
    expect(idProblem('imdb', 'episode-tt14786934-s1e1')).toBe('')
    expect(idProblem('tmdb', 'episode-1396-s1e1')).toBe('')
    expect(idProblem('tvdb', 'episode-81189-s3e5')).toBe('')
    expect(idProblem('tmdb', 'Episode-1396-S1E1')).toContain('TMDB IDs look like')
  })
  it('explains a wrong or missing one', () => {
    expect(idProblem('imdb', '')).toBe('Enter a title ID.')
    expect(idProblem('imdb', '10323')).toContain('IMDb IDs look like')
    expect(idProblem('tmdb', '234')).toContain('TMDB IDs look like')
    expect(idProblem('tvdb', 'movie-1')).toContain('TVDB IDs')
  })
})

describe('exampleFor', () => {
  it('says so when the image was made with the chosen options', () => {
    for (const type of ['poster', 'logo', 'backdrop', 'episode'] as ImageType[]) {
      expect(ask(type).note).toBe('Example image made with these options.')
    }
  })

  it('never claims a match when something differs', () => {
    const cases = [
      ask('poster', { ratings_limit: '5' }),
      ask('poster', { badge_direction: 'v' }),
      ask('poster', { position: 'tl', badge_size: 'l' }),
      ask('poster', {}, { other: true }),
      ask('poster', {}, { id: 'tt0111161' }),
      ask('backdrop', { position: 'bl' }),
      ask('logo', { label_style: 't' }),
      ask('episode', { position: 'bl' }),
      ask('episode', {}, { id: 'tt1' }),
    ]
    for (const example of cases) expect(example.note).not.toContain('made with these options')
  })

  it('shows the option changed last on a blank image', () => {
    expect(ask('poster', { position: 'tl' })).toMatchObject({ src: '/examples/pos-tl.webp' })
    expect(ask('poster', { label_style: 't' }).src).toBe('/examples/label-text.webp')
    expect(ask('backdrop', { badge_size: 'xl' }).src).toBe('/examples/size-backdrop-xl.webp')
  })

  it('knows the size of every blank logo', () => {
    const list = [
      ...['xs', 's', 'l', 'xl'].map((badge_size) => ask('logo', { badge_size })),
      ...['h', 'v'].map((badge_style) => ask('logo', { badge_style })),
    ]
    for (const { src, width, height } of list) {
      const png = readFileSync(resolve(__dirname, '../../../../public', src.slice(1).replace('.webp', '.png')))
      expect([src, width, height]).toEqual([src, png.readUInt32BE(16), png.readUInt32BE(20)])
    }
  })

  it('names the title shown in place of an unknown one', () => {
    expect(ask('poster', {}, { id: 'tt0111161' }).note).toContain('not of the title you entered')
  })

  it('only points at bundled files', () => {
    const list = [
      ...EXAMPLE_TITLES.flatMap((t) => (['poster', 'logo', 'backdrop'] as const).map((type) => ask(type, {}, { id: t.imdb }))),
      ...['tl', 'tc', 'tr', 'l', 'r', 'bl', 'br'].map((position) => ask('poster', { position })),
      ...['i', 't'].map((label_style) => ask('poster', { label_style })),
      ...(['poster', 'logo', 'backdrop'] as const).flatMap((type) => [
        ...['xs', 's', 'l', 'xl'].map((badge_size) => ask(type, { badge_size })),
        ...['h', 'v'].map((badge_style) => ask(type, { badge_style })),
      ]),
      ask('episode'), ask('episode', { blur: 'true' }), ask('episode', { badge_style: 'h' }),
    ]
    expect(list.map((e) => e.src).filter((src) => !bundled(src))).toEqual([])
  })
})
