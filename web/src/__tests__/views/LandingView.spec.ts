import { describe, it, expect, beforeEach } from 'vitest'
import { mount } from '@vue/test-utils'
import { createPinia, setActivePinia } from 'pinia'
import LandingView from '@/views/LandingView.vue'
import { DEFAULT_RATINGS_ORDER } from '@/lib/constants'

function mountView() {
  return mount(LandingView, {
    global: {
      stubs: {
        UrlBuilder: { template: '<div data-testid="url-builder" />' },
        'router-link': { template: '<a :href="to"><slot /></a>', props: ['to'] },
      },
    },
  })
}

describe('LandingView', () => {
  beforeEach(() => {
    setActivePinia(createPinia())
  })

  it('renders the title and description', () => {
    const wrapper = mountView()
    expect(wrapper.find('h1').text()).toContain('OpenPosterDB')
    expect(wrapper.text()).toContain('Self-hosted posters, logos and backdrops')
  })

  it('starts with the URL builder', () => {
    expect(mountView().find('main > :first-child').attributes('data-testid')).toBe('url-builder')
  })

  it('shows examples of the four image types', () => {
    const sources = mountView().findAll('img').map((i) => i.attributes('src'))
    for (const name of ['nosferatu', 'backdrop-metropolis', 'logo-the-general', 'episode-bonanza', 'episode-bonanza-blur']) {
      expect(sources).toContain(`/examples/${name}.webp`)
    }
  })

  it("lists the rating sources in the server's default order", () => {
    const codes = mountView().findAll('ol[aria-label="Supported rating sources"] code').map((c) => c.text())
    expect(codes.join(',')).toBe(DEFAULT_RATINGS_ORDER)
  })

  it('names the features', () => {
    const text = mountView().text()
    expect(text).toContain('Create and manage API keys')
    expect(text).toContain('in memory and on disk')
    expect(text).toContain('Drop-in replacement for RPDB')
  })

  it('shows media server and self-hosting instructions', () => {
    const wrapper = mountView()
    expect(wrapper.text()).toContain('https://plex.openposterdb.com/{api_key}/movie')
    expect(wrapper.text()).toContain('Replace {api_key} with your API key.')
    expect(wrapper.text()).toContain('jellyfin-plugin-openposterdb/main/manifest.json')
    expect(wrapper.text()).toContain('-p 3000:3000')
    expect(wrapper.text()).toContain('reverse_proxy openposterdb:3000')
    // Nothing free to use here, so the templates ask for a key.
    expect(wrapper.text()).toContain('/{api_key}/imdb/poster-default/{imdb_id}.jpg')
  })

  it('links to sign in, docs, terms, privacy policy, GitHub and the services used', () => {
    const wrapper = mountView()
    const hrefs = wrapper.findAll('a').map((a) => a.attributes('href'))
    for (const href of ['/login', '/docs', '/legal', '/privacy', '#host', 'https://github.com/PNRxA/openposterdb', 'https://www.omdbapi.com/apikey.aspx', 'https://fanart.tv/get-an-api-key/']) {
      expect(hrefs).toContain(href)
    }
    expect(wrapper.text()).toContain('This product uses the TMDB API but is not endorsed or certified by TMDB.')
    expect(wrapper.text()).toContain('OpenPosterDB uses Trakt but is not endorsed or certified by Trakt.')
    const disclaimer = wrapper.findAll('footer p').map((p) => p.text()).find((t) => t.includes('affiliated'))
    for (const name of ['MDBList', 'OMDb', 'Fanart.tv', 'RPDB', 'Simple Icons', 'IMDb', 'Rotten Tomatoes', 'Metacritic', 'Trakt', 'Letterboxd', 'MyAnimeList', 'Roger Ebert']) {
      expect(disclaimer).toContain(name)
    }
  })
})
