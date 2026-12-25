<script setup lang="ts">
import { ArrowLeft } from "lucide-vue-next";
import NavButtons from "@/components/NavButtons.vue";
import PublicHeader from "@/components/PublicHeader.vue";

defineProps<{ title: string; updated: string }>();
</script>

<template>
  <PublicHeader />
  <main class="mx-auto max-w-265 px-4 pt-4.5 pb-12 md:px-6 md:pt-9 md:pb-16 lg:px-8 lg:pt-14 lg:pb-20 wide:max-w-275 wide:pt-18">
    <div class="pb-7 md:pb-11">
      <router-link
        to="/"
        class="inline-flex min-h-11 items-center gap-2 font-[550] hover:text-primary lg:min-h-9"
      >
        <ArrowLeft class="size-4.25" aria-hidden="true" />
        Back
      </router-link>
      <h1 class="mt-1 text-3xl leading-tight font-bold tracking-[-0.025em] md:mt-3.5 md:text-[2.375rem]">{{ title }}</h1>
      <p class="mt-2.5 text-muted-foreground">Last updated: {{ updated }}</p>
    </div>

    <slot />

    <div class="border-t pt-7.5">
      <NavButtons class="justify-start! max-md:*:flex-auto max-md:*:first:basis-full" />
    </div>
  </main>
</template>
