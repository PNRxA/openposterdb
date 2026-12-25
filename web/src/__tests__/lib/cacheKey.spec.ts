import { describe, it, expect } from 'vitest'
import { describeCacheKey, imageWidth, parseCacheKey } from '@/lib/cacheKey'

const describeKey = (key: string) => describeCacheKey(parseCacheKey(key))

describe('parseCacheKey', () => {
  it('reads a poster key', () => {
    expect(parseCacheKey('imdb/tt0017925@ilr.pbc.sh.lo.dd.bm.shr.bgd.zm')).toEqual({
      idType: 'imdb',
      titleId: 'tt0017925',
      kind: 'poster',
      variant: { raw: '', provider: null, lang: null, textless: false, fallback: false },
      sources: ['imdb', 'lb', 'rt'],
      ratingCount: 3,
      position: 'bc',
      labelStyle: 'o',
      badgeStyle: 'h',
      direction: 'd',
      badgeSize: 'm',
      shape: 'r',
      background: 'd',
      fontSize: null,
      letterboxdTenPoint: false,
      imageSize: 'medium',
      edgeInsetX: 0,
      edgeInsetY: 0,
      split: false,
      fit: null,
      blur: false,
      unknown: [],
    })
  })

  it('reads every optional poster token in the order the server writes them', () => {
    // {rs}{ps}{bs}{ls}{bd}{bsz}{shp}{bgd}{fs}{lb}{split}{fit}{is}
    const key = parseCacheKey('tmdb/movie-550@milcartkde.ptl.sh.lt.dv.bxl.shp.bgt.txs.lb10.x1.fb.zvl')
    expect(key).toMatchObject({
      idType: 'tmdb',
      titleId: 'movie-550',
      sources: ['mal', 'imdb', 'lb', 'mc', 'rta', 'rt', 'tmdb', 'trakt', 'mdblist', 'ebert'],
      position: 'tl',
      badgeStyle: 'h',
      labelStyle: 't',
      direction: 'v',
      badgeSize: 'xl',
      shape: 'p',
      background: 't',
      fontSize: 'xs',
      letterboxdTenPoint: true,
      split: true,
      fit: 'blur',
      blur: false,
      imageSize: 'very-large',
      unknown: [],
    })
  })

  it('reads a logo key, which has no position or direction', () => {
    expect(parseCacheKey('imdb/tt1_l_t_pt-BR@ilrma.sv.lo.bm.shr.bgd.zl')).toMatchObject({
      titleId: 'tt1',
      kind: 'logo',
      variant: { raw: '_l_t_pt-BR', provider: 'tmdb', lang: 'pt-BR' },
      position: null,
      direction: null,
      badgeStyle: 'v',
      imageSize: 'large',
    })
  })

  it('reads a backdrop key with edge insets', () => {
    expect(parseCacheKey('imdb/tt1_b_f@i.ptr.sv.li.dv.bs.shr.bgk.tl.eh12.ev5.zs')).toMatchObject({
      kind: 'backdrop',
      variant: { provider: 'fanart', lang: null },
      badgeSize: 's',
      background: 'k',
      fontSize: 'l',
      edgeInsetX: 12,
      edgeInsetY: 5,
      imageSize: 'small',
    })
  })

  it('tells spoiler blur from a large badge and from the blur fit', () => {
    const key = parseCacheKey('tmdb/episode-1396-S1E1_e_t@i.ptr.sv.lo.dv.bl.shr.bgn.blur.zm')
    expect(key).toMatchObject({ kind: 'episode', badgeSize: 'l', blur: true, fit: null, background: 'n' })
    expect(parseCacheKey('tt1@i.fb.zm')).toMatchObject({ fit: 'blur', blur: false })
  })

  it.each([
    ['_t_tl', { provider: 'tmdb', lang: null, textless: true, fallback: false }],
    ['_t_de', { provider: 'tmdb', lang: 'de', textless: false, fallback: false }],
    ['_t_de_tl', { provider: 'tmdb', lang: 'de', textless: true, fallback: false }],
    ['_f_tl', { provider: 'fanart', lang: null, textless: true, fallback: false }],
    ['_f_en', { provider: 'fanart', lang: 'en', textless: false, fallback: false }],
    ['_f_fallback', { provider: 'fanart', lang: null, textless: false, fallback: true }],
    ['_f_fallback_t_de_tl', { provider: 'fanart', lang: 'de', textless: true, fallback: true }],
  ])('reads poster variant %s', (raw, expected) => {
    const key = parseCacheKey(`imdb/tt1${raw}@i.pbc.zm`)
    expect(key.kind).toBe('poster')
    expect(key.titleId).toBe('tt1')
    expect(key.variant).toEqual({ raw, ...expected })
  })

  it('gives what it can for older keys without shape and background', () => {
    // As written before the v003 (shape/background) cache migration.
    expect(parseCacheKey('tt1234567@mil.pbc.sh.li.dh.bm.zm')).toMatchObject({
      badgeStyle: 'h',
      shape: null,
      background: null,
      imageSize: 'medium',
      unknown: [],
    })
  })

  it('collects unknown tokens and skips unknown sources', () => {
    const key = parseCacheKey('tt1@iZ.pxx.new9.lo.zm')
    expect(key.sources).toEqual(['imdb'])
    expect(key.ratingCount).toBe(2)
    expect(key.unknown).toEqual(['pxx', 'new9'])
    expect(key.labelStyle).toBe('o')
  })

  it.each(['', '/', '@', 'imdb/', 'imdb/tt0111161', '_@.', 'imdb/tt1@', 'a_b_c'])(
    'does not throw on %j',
    (key) => {
      expect(() => describeKey(key)).not.toThrow()
    },
  )

  it('returns only the ID for a key without settings', () => {
    const key = parseCacheKey('imdb/tt0111161')
    expect(key).toMatchObject({ idType: 'imdb', titleId: 'tt0111161', kind: null, ratingCount: null })
    expect(describeCacheKey(key)).toEqual({ summary: '', detail: '' })
  })
})

describe('describeCacheKey', () => {
  it.each([
    ['tt1@ilr.pbc.sh.lo.dd.bm.shr.bgd.zm', 'Official, bottom center, 3 ratings', 'Rounded, medium, horizontal'],
    ['tt1_b_t@ilrma.ptr.sv.lo.dv.bm.shr.bgd.zm', 'Official, top right, 5 ratings', 'Rounded, medium, vertical'],
    ['tt1@ilr.pbc.sh.lo.dd.bm.shr.bgd.lb10.zm', 'Official, bottom center, 3 ratings', 'Rounded, medium, horizontal, Letterboxd out of 10'],
    ['tt1_l_t_en@ilrma.sv.lo.bm.shr.bgd.zm', 'Official, 5 ratings below', 'Rounded, medium, vertical'],
    ['tt1_e_t@i.ptr.sv.lo.dv.bm.shr.bgd.blur.zm', 'Official, top right, 1 rating', 'Rounded, medium, vertical, spoiler blur'],
    ['tt1@i.pl.sh.lt.dd.bxs.shp.bgk.txl.x1.fc.zm', 'Text, left, 1 rating', 'Pill, extra small, vertical, split, dark background, extra large text, crop to 2:3'],
    ['tt1@i.pbc.sh.lo.dd.bm.shr.bgb.zm', 'Official, bottom center, 1 rating', 'Rounded, medium, horizontal, shared bar background'],
    ['tt1@ir.pbc.zm', 'Bottom center, 2 ratings', ''],
    ['tt1@.pbc.sh.lo.dd.bm.shr.bgd.zm', 'No ratings', ''],
  ])('%s', (key, summary, detail) => {
    expect(describeKey(key)).toEqual({ summary, detail })
  })
})

describe('imageWidth', () => {
  it('matches the server target widths', () => {
    expect(imageWidth('poster', 'medium')).toBe(580)
    expect(imageWidth('logo', 'very-large')).toBe(2689)
    expect(imageWidth('episode', 'small')).toBe(480)
  })

  it('is null for an unknown or unsupported size', () => {
    expect(imageWidth('poster', 'small')).toBeNull()
    expect(imageWidth('poster', null)).toBeNull()
  })
})
