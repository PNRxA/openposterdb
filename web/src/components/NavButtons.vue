<script setup lang="ts">
import { Button } from "@/components/ui/button";
import { BookOpen, Github } from "lucide-vue-next";

withDefaults(defineProps<{ primaryLabel?: string; primaryTo?: string }>(), {
  primaryLabel: "Sign in",
  primaryTo: "/login",
});
</script>

<template>
  <div class="flex flex-wrap items-center justify-center gap-2.5">
    <Button as-child size="lg">
      <router-link :to="primaryTo">{{ primaryLabel }}</router-link>
    </Button>
    <Button as-child variant="outline" size="lg">
      <router-link to="/docs">
        <BookOpen />
        API docs
      </router-link>
    </Button>
    <Button as-child variant="outline" size="lg">
      <a
        href="https://github.com/PNRxA/openposterdb"
        target="_blank"
        rel="noopener noreferrer"
      >
        <Github />
        GitHub
      </a>
    </Button>
  </div>
</template>
