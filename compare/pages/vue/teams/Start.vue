<!-- The page of projects/teams/Start.skyview, in Vue. -->
<script setup>
import { ref } from 'vue'
import { once, sentence } from '../../live.js'
import { call, go, held } from './window.js'

defineProps({ page: { type: Object, required: true } })

const name = ref('')
const opens = once((named) => call('open_company', named))

// The tab is named by the heading of the screen.
document.title = 'Your companies'

// A company that was made is where its person goes, and the form is as it was.
async function make() {
  const answer = await opens(name.value)
  if (!answer) return
  held.says = sentence(answer)
  if (answer.ok === undefined) return
  name.value = ''
  go(answer.ok)
}
</script>

<template>
  <main class="page">
    <h1>Your companies</h1>
    <p class="number">Your number: <code>{{ page.caller }}</code></p>
    <ul class="list" role="list">
      <li v-for="member in page.mine" :key="member.id">
        <span>{{ member.company_name ?? 'A new company' }}</span>
        <button type="button" @click="go(member.company)">open</button>
      </li>
    </ul>
    <p v-if="page.mine.length === 0">You are in no company yet.</p>
    <!-- A form sends its call by its button, and nothing by Enter. -->
    <form class="row" @submit.prevent>
      <label>New company <input v-model="name" /></label>
      <button type="button" @click="make">make</button>
    </form>
  </main>
</template>
