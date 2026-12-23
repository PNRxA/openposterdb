<script setup lang="ts">
import type { TabsListProps } from "reka-ui"
import type { HTMLAttributes } from "vue"
import { reactiveOmit } from "@vueuse/core"
import { TabsList } from "reka-ui"
import { cn } from "@/lib/utils"

const props = defineProps<TabsListProps & { class?: HTMLAttributes["class"] }>()

const delegatedProps = reactiveOmit(props, "class")
</script>

<template>
  <TabsList
    data-slot="tabs-list"
    v-bind="delegatedProps"
    :class="cn(
      // The rule is a shadow so the active underline can sit on top of it.
      'flex h-12 shrink-0 gap-6.5 overflow-x-auto shadow-[inset_0_-1px_0_var(--border)] [scrollbar-width:none] max-md:justify-between max-md:gap-4 lg:h-10.5',
      props.class,
    )"
  >
    <slot />
  </TabsList>
</template>
