<script setup lang="ts">
import { computed, onMounted, ref, watch } from 'vue'
import { ChevronRight } from 'lucide-vue-next'
import NumberStepper from '@/components/NumberStepper.vue'
import PositionPicker from '@/components/PositionPicker.vue'
import SegmentedControl from '@/components/SegmentedControl.vue'
import { Button } from '@/components/ui/button'
import { Collapsible, CollapsibleContent, CollapsibleTrigger } from '@/components/ui/collapsible'
import { Input } from '@/components/ui/input'
import { FREE_API_KEY } from '@/lib/constants'
import { positionName } from '@/lib/positions'
import { useAuthStore } from '@/stores/auth'
import CopyButton from './CopyButton.vue'
import ImageOptionFields from './ImageOptionFields.vue'
import PreviewImage from './PreviewImage.vue'
import UrlText from './UrlText.vue'
import { exampleFor, idProblem, STARTER_IDS, type ExampleImage } from './examples'
import { apiKeyText, serverUrl } from './server'
import { imagePath, primaryDefaults, useImageOptions, type IdType, type ImageType } from './useImageOptions'

const auth = useAuthStore()
const live = computed(() => auth.freeApiKeyEnabled)
const defaults = computed(() => auth.freeKeyDefaults)
const opts = useImageOptions(defaults, { explicit: true })
// Previews wait for the server's own settings, so they are requested only once.
const settled = ref(!!defaults.value)
onMounted(async () => {
  if (live.value) await auth.loadFreeKeyDefaults()
  settled.value = true
})

const idType = ref<IdType>('imdb')
const idInput = ref(STARTER_IDS.imdb.title)
const id = computed(() => idInput.value.trim())

const TYPE_NAMES: Record<ImageType, string> = { poster: 'Poster', logo: 'Logo', backdrop: 'Backdrop', episode: 'Episode' }
const ID_TYPES = [
  { value: 'imdb', label: 'IMDb' },
  { value: 'tmdb', label: 'TMDB' },
  { value: 'tvdb', label: 'TVDB' },
] as const
const IMAGE_TYPES = (Object.keys(TYPE_NAMES) as ImageType[]).map((value) => ({ value, label: TYPE_NAMES[value] }))
const LABEL_STYLES = [
  { value: 'i', label: 'Icon' },
  { value: 't', label: 'Text' },
  { value: 'o', label: 'Official' },
]
const BADGE_SIZES = [
  { value: 'xs', label: 'XS', ariaLabel: 'Extra small' },
  { value: 's', label: 'S', ariaLabel: 'Small' },
  { value: 'm', label: 'M', ariaLabel: 'Medium' },
  { value: 'l', label: 'L', ariaLabel: 'Large' },
  { value: 'xl', label: 'XL', ariaLabel: 'Extra large' },
]
const DIRECTIONS = [
  { value: 'd', label: 'Default' },
  { value: 'h', label: 'Horizontal' },
  { value: 'v', label: 'Vertical' },
]

const ratingsLimit = computed({
  get: () => Number(opts.values.ratings_limit),
  set: (n) => { opts.values.ratings_limit = String(n) },
})

// Keep the starting ID one that works for the chosen ID and image type, until
// the visitor enters their own.
watch([idType, () => opts.imageType], ([type, image], [oldType, oldImage]) => {
  const starter = (t: IdType, i: ImageType) => STARTER_IDS[t][i === 'episode' ? 'episode' : 'title']
  if (id.value === starter(oldType, oldImage)) idInput.value = starter(type, image)
})

const problem = computed(() => idProblem(idType.value, id.value))

const path = computed(() => imagePath(idType.value, opts.imageType, id.value || '{id}', opts.query))
const url = computed(() => `${serverUrl()}/${apiKeyText(live.value)}${path.value}`)

/** The same title's other image types, shown beside the builder. */
const companions = computed(() =>
  (['backdrop', 'logo', 'poster'] as const)
    .filter((type) => type !== opts.imageType)
    .slice(0, 2)
    .map((type) => {
      const query = opts.companionQuery(type)
      return { type, query, path: imagePath(idType.value, type, id.value || '{id}', query) }
    }),
)

const liveUrlFor = (p: string) => (live.value && settled.value && !problem.value ? `${serverUrl()}/${FREE_API_KEY}${p}` : null)
const pending = computed(() => live.value && !settled.value && !problem.value)
const altFor = (type: ImageType) => `${TYPE_NAMES[type]} of ${id.value} with rating badges`

// --- Bundled images, for servers where visitors can't render their own ---

// The option changed last decides which one is shown.
const lastChanged = ref<string>()
watch(() => ({ ...opts.values }), (now, before) => {
  lastChanged.value = Object.keys(now).find((key) => now[key] !== before[key])
})
watch(() => opts.imageType, () => { lastChanged.value = undefined }, { flush: 'post' })

/** Query parameters that some bundled image shows; any other makes them inexact. */
const PICTURED = ['position', 'label_style', 'badge_size', 'badge_direction', 'ratings_limit', 'badge_style', 'blur']
const hasOther = (query: string) => [...new URLSearchParams(query).keys()].some((key) => !PICTURED.includes(key))

const example = computed<ExampleImage | null>(() =>
  live.value
    ? null
    : exampleFor({
        type: opts.imageType,
        idType: idType.value,
        id: id.value,
        values: opts.values,
        other: hasOther(opts.query),
        lastChanged: lastChanged.value,
      }),
)
function companionExample(type: ImageType, query: string): ExampleImage | null {
  if (live.value) return null
  return exampleFor({
    type,
    idType: idType.value,
    id: id.value,
    values: { ...primaryDefaults(null, type), label_style: opts.values.label_style },
    other: hasOther(query),
  })
}

const moreOpen = ref(false)
</script>

<template>
  <section aria-label="Image URL builder" class="builder">
    <div
      class="area-controls flex flex-col gap-5 p-4 md:px-6 md:py-5 lg:gap-4 lg:px-8 wide:px-12 wide:py-8"
      :class="opts.imageType === 'logo' ? 'lg:gap-9' : 'lg:justify-between'"
    >
      <div role="group" aria-labelledby="builder-id">
        <p id="builder-id" class="mb-1.75 font-semibold">Title ID</p>
        <div class="grid gap-2.5 lg:grid-cols-[11.25rem_minmax(0,1fr)]">
          <SegmentedControl
            v-model="idType"
            :options="ID_TYPES"
            full-width
            aria-label="ID type"
            data-testid="builder-id-type"
            class="lg:h-9 [&_button]:sm:px-2"
          />
          <Input
            id="builder-id-value"
            v-model="idInput"
            aria-label="Title ID"
            autocomplete="off"
            autocapitalize="off"
            spellcheck="false"
            class="font-mono"
            :aria-invalid="!!problem || undefined"
            :aria-describedby="problem ? 'builder-id-problem' : undefined"
          />
        </div>
        <p id="builder-id-problem" role="status" class="text-sm text-destructive" :class="problem && 'mt-1.5'">{{ problem }}</p>
      </div>

      <div>
        <p id="builder-image" class="mb-1.75 font-semibold">Image</p>
        <SegmentedControl
          v-model="opts.imageType"
          :options="IMAGE_TYPES"
          full-width
          aria-labelledby="builder-image"
          data-testid="builder-image-type"
        />
      </div>

      <div v-if="opts.imageType !== 'logo'" class="flex items-center justify-between gap-4">
        <div>
          <p id="builder-position" class="font-semibold">Badge position</p>
          <p class="text-muted-foreground" aria-hidden="true">{{ positionName(opts.values.position!) }}</p>
        </div>
        <PositionPicker
          v-model="opts.values.position"
          :show-name="false"
          aria-labelledby="builder-position"
          data-testid="builder-position"
        />
      </div>

      <div>
        <p id="builder-label" class="mb-1.75 font-semibold">Label style</p>
        <SegmentedControl
          v-model="opts.values.label_style"
          :options="LABEL_STYLES"
          full-width
          aria-labelledby="builder-label"
          data-testid="builder-label-style"
        />
      </div>

      <div>
        <p id="builder-size" class="mb-1.75 font-semibold">Badge size</p>
        <SegmentedControl
          v-model="opts.values.badge_size"
          :options="BADGE_SIZES"
          full-width
          aria-labelledby="builder-size"
          data-testid="builder-badge-size"
        />
      </div>

      <div v-if="opts.imageType !== 'logo'">
        <p id="builder-direction" class="mb-1.75 font-semibold">Badge direction</p>
        <SegmentedControl
          v-model="opts.values.badge_direction"
          :options="DIRECTIONS"
          full-width
          aria-labelledby="builder-direction"
          data-testid="builder-badge-direction"
        />
      </div>

      <div class="flex items-center justify-between gap-4">
        <label for="builder-ratings-limit" class="font-semibold">Number of ratings</label>
        <NumberStepper
          id="builder-ratings-limit"
          v-model="ratingsLimit"
          :min="0"
          :max="10"
          label="number of ratings"
          data-testid="builder-ratings-limit"
        />
      </div>
    </div>

    <div class="area-stage grid content-center justify-items-center gap-3 border-y bg-muted p-4 md:border-b-0 md:border-l md:p-6 lg:border-t-0 lg:border-r">
      <PreviewImage
        :type="opts.imageType"
        :live-url="liveUrlFor(path)"
        :pending="pending"
        :example="example"
        :alt="altFor(opts.imageType)"
        eager
        main
        :class="opts.imageType === 'poster' ? 'stage-poster' : opts.imageType === 'logo' ? 'w-full max-w-lg' : 'w-full max-w-3xl'"
      />
      <p v-if="example" data-testid="example-note" class="max-w-md text-center text-sm text-balance text-foreground-soft">
        {{ example.note }}
        <template v-if="auth.setupRequired === null">The server can't be reached, so there is no live preview.</template>
        <template v-else>This server's free API key is off, so there is no live preview.</template>
      </p>
    </div>

    <div class="area-url flex flex-col gap-2.5 border-b px-4 py-3.5 md:flex-row md:items-stretch md:gap-4 md:border-t md:px-6 md:py-4 lg:px-8 wide:px-12">
      <div class="flex min-w-0 flex-1 flex-col justify-center gap-1.5">
        <code
          data-testid="builder-url"
          aria-label="Image URL"
          class="flex min-h-14 items-center rounded-md border-[1.5px] border-foreground px-3.5 py-2 text-xs leading-5 select-all md:text-sm wide:text-base"
        ><span class="min-w-0 [overflow-wrap:anywhere]">{{ serverUrl() }}/<b class="rounded-sm bg-tint font-semibold text-primary" :class="live && 'whitespace-nowrap'">{{ apiKeyText(live) }}</b><UrlText :text="path" /></span></code>
        <p v-if="live" class="text-sm text-muted-foreground">
          Uses this server's free API key, <code class="font-mono whitespace-nowrap text-foreground select-all">{{ FREE_API_KEY }}</code>: read-only, with the server's default settings.
        </p>
        <p v-else class="text-sm text-muted-foreground">
          Replace <code class="font-mono text-foreground">{api_key}</code> with your API key.
        </p>
      </div>
      <CopyButton :text="url" label="Copy URL" :disabled="!!problem" class="h-12 px-6 text-base md:h-auto md:min-h-14 lg:h-14" />
    </div>

    <div class="area-also grid md:grid-cols-2 md:border-b lg:grid-cols-1 lg:grid-rows-[auto_1fr] lg:border-b-0">
      <figure
        v-for="c in companions"
        :key="c.type"
        class="flex min-w-0 flex-col border-b px-4 py-4 md:border-b-0 md:px-6 md:not-first:border-l lg:px-8 lg:py-3.5 lg:not-first:border-t lg:not-first:border-l-0 wide:px-12 wide:py-5.5"
        :data-testid="`companion-${c.type}`"
      >
        <figcaption class="mb-2.5 flex items-center justify-between gap-3">
          <span class="font-semibold">{{ TYPE_NAMES[c.type] }}</span>
          <CopyButton
            :text="`${serverUrl()}/${apiKeyText(live)}${c.path}`"
            label="Copy URL"
            variant="outline"
            :disabled="!!problem"
            :aria-label="`Copy ${TYPE_NAMES[c.type].toLowerCase()} URL`"
          />
        </figcaption>
        <div class="grid flex-1 content-center justify-items-center">
          <PreviewImage
            :type="c.type"
            :live-url="liveUrlFor(c.path)"
            :pending="pending"
            :example="companionExample(c.type, c.query)"
            :alt="altFor(c.type)"
            :class="c.type === 'backdrop' ? 'w-full' : c.type === 'logo' ? 'w-full max-w-60 lg:max-w-75 wide:max-w-100' : 'w-full max-w-40'"
          />
        </div>
        <code class="mt-2.5 text-xs text-muted-foreground"><UrlText :text="c.path" /></code>
        <p v-if="!live" class="mt-1 text-xs text-muted-foreground">{{ companionExample(c.type, c.query)!.note }}</p>
      </figure>
    </div>

    <Collapsible v-model:open="moreOpen" class="area-more border-b px-4 md:px-6 lg:px-8 wide:px-12">
      <CollapsibleTrigger as-child>
        <Button variant="ghost" class="-ml-2.5 my-1.5 px-2.5 text-md">
          <ChevronRight class="transition-transform" :class="moreOpen && 'rotate-90'" aria-hidden="true" />
          More options
        </Button>
      </CollapsibleTrigger>
      <CollapsibleContent class="pt-2 pb-7">
        <ImageOptionFields :opts="opts" secondary-only />
      </CollapsibleContent>
    </Collapsible>
  </section>
</template>

<style scoped>
/* The preview leads on phones; from md the controls sit beside it, and from lg
   the title's other images do too. */
.builder {
  display: grid;
  grid-template-columns: minmax(0, 1fr);
  grid-template-areas: 'stage' 'url' 'controls' 'more' 'also';
}
.area-controls { grid-area: controls; }
.area-stage { grid-area: stage; }
.area-url { grid-area: url; }
.area-also { grid-area: also; }
.area-more { grid-area: more; }
.stage-poster { width: 15.5rem; max-width: 100%; }

@media (width >= 48rem) {
  .builder {
    grid-template-columns: 21.25rem minmax(0, 1fr);
    grid-template-areas: 'controls stage' 'url url' 'more more' 'also also';
  }
  .stage-poster { width: 100%; max-width: 28rem; }
}
@media (width >= 64rem) {
  .builder {
    grid-template-columns: 22.75rem minmax(0, 1fr) clamp(19rem, 30vw, 27.25rem);
    /* Fills the first screen between the header and the URL. */
    grid-template-rows: minmax(calc(min(100svh, 72rem) - 13.375rem), auto);
    grid-template-areas: 'controls stage also' 'url url url' 'more more more';
  }
  .stage-poster { width: clamp(17rem, calc((100svh - 16.375rem) * 2 / 3), 36rem); }
}
@media (width >= 106.25rem) {
  .builder { grid-template-columns: 27rem minmax(0, 1fr) 38.75rem; }
}
</style>
