<script setup lang="ts">
import { ref } from 'vue'
import { Trash2 } from 'lucide-vue-next'
import ClearAllDialog from '@/components/images/ClearAllDialog.vue'
import { KINDS } from '@/components/images/kinds'
import { Button } from '@/components/ui/button'
import { adminApi } from '@/lib/api'
import type { ImageKind } from '@/lib/cacheKey'

/** Clears every cached image of one type, after asking. */
defineProps<{ kind: ImageKind; total?: number }>()
const emit = defineEmits<{ cleared: [message: string] }>()

const CLEAR = {
  poster: adminApi.clearPosters,
  logo: adminApi.clearLogos,
  backdrop: adminApi.clearBackdrops,
  episode: adminApi.clearEpisodes,
}

const open = ref(false)
</script>

<template>
  <Button variant="destructive-outline" @click="open = true">
    <Trash2 />
    Clear {{ KINDS[kind].plural }}
  </Button>
  <ClearAllDialog
    v-model:open="open"
    :kind="kind"
    :total="total"
    :clear-all-fn="CLEAR[kind]"
    @cleared="(message) => emit('cleared', message)"
  />
</template>
