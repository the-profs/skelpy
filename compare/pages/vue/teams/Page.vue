<!-- The pages of projects/teams, in Vue: the screen the window is at, and what it says over it. -->
<script setup>
import { watch } from 'vue'
import { arrived } from '../../live.js'
import Projects from './Projects.vue'
import Start from './Start.vue'
import { held } from './window.js'

// The page starts at its heading when it comes to another screen, and not when it loads.
watch(
  () => held.page?.in,
  (_within, was) => was !== undefined && arrived(),
  { flush: 'post' },
)
</script>

<template>
  <template v-if="held.page">
    <Projects v-if="held.page.in" :key="held.page.in" :page="held.page" />
    <Start v-else :page="held.page" />
  </template>
  <p id="says" role="alert" @click="held.says = ''">{{ held.says }}</p>
</template>
