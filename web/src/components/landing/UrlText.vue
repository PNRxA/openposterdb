<script setup lang="ts">
import { computed } from 'vue'

/** A URL that wraps before its query parameters rather than inside a word. */
const props = defineProps<{ text: string }>()
const parts = computed(() => props.text.match(/^\w+:\/\/[^/]+|[/?&][^/?&]*|[^/?&]+/g) ?? [])
</script>

<template>
  <span class="[overflow-wrap:anywhere]"><template v-for="(part, i) in parts" :key="i"><wbr v-if="i">{{ part }}</template></span>
</template>
