<script setup lang="ts">
/** Sign-in and setup: the form on the left, example artwork on the right. */
</script>

<template>
  <main class="auth min-h-svh">
    <header class="area-head flex min-h-15 items-center justify-between gap-4 px-4 md:min-h-16 md:border-r md:px-7 lg:min-h-17 lg:px-12">
      <slot name="header" />
    </header>
    <div class="area-form flex flex-col px-4 pt-5.5 pb-9 md:justify-center md:border-r md:px-7 md:pt-5 md:pb-10 lg:px-12 lg:pt-6 lg:pb-12">
      <slot />
    </div>
    <div class="area-art grid gap-2.5 border-y bg-muted px-4 py-3.5 md:content-center md:gap-4 md:border-0 md:p-7 lg:gap-5 lg:p-10">
      <slot name="art" />
    </div>
  </main>
</template>

<style scoped>
.auth {
  display: grid;
  grid-template: 'head' 'art' 'form' 1fr / minmax(0, 1fr);
}
.area-head { grid-area: head; }
.area-form { grid-area: form; }
.area-art { grid-area: art; }

@media (width >= 48rem) {
  .auth { grid-template: 'head art' auto 'form art' 1fr / 25rem minmax(0, 1fr); }
  /* The art stays in view beside a form longer than the screen. */
  .area-art { position: sticky; top: 0; height: 100svh; overflow: hidden; }
}
@media (width >= 64rem) {
  .auth { grid-template-columns: 30rem minmax(0, 1fr); }
}
@media (width >= 106.25rem) {
  .auth { grid-template-columns: 32.5rem minmax(0, 1fr); }
}
</style>
