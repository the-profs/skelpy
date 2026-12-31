<!-- The page of projects/teams/Projects.skyview, in Vue. -->
<script setup>
import { ref, watchEffect } from 'vue'
import { once, sentence } from '../../live.js'
import { call, go, held } from './window.js'

const props = defineProps({ page: { type: Object, required: true } })

const title = ref('')
const number = ref('')
// Why the last person was not added, which the page says where its template reads it.
const refused = ref('')
const adds = once((titled) => call('add_project', titled))
const joins = once((person) => call('add_member', person))

// The tab is named by the heading of the screen, or by the program while it has none.
watchEffect(() => {
  document.title = props.page.here[0]?.name || 'teams'
})

async function add() {
  const answer = await adds(title.value)
  if (!answer) return
  held.says = sentence(answer)
  if (answer.ok !== undefined) title.value = ''
}

async function join() {
  const answer = await joins(number.value)
  if (!answer) return
  refused.value = answer.reject ?? ''
  held.says = answer.reject === undefined ? sentence(answer) : ''
  if (answer.ok !== undefined) number.value = ''
}

const finish = async (id) => (held.says = sentence(await call('finish', id)))
</script>

<template>
  <main class="page">
    <button type="button" class="back" @click="go(null)">your companies</button>
    <h1 v-for="company in page.here" :key="company.id">{{ company.name }}</h1>
    <ul class="list" role="list">
      <!-- A row that did not change is not drawn again when another does. -->
      <li v-for="project in page.all_projects" :key="project.id" v-memo="[project.title, project.done]">
        <span>{{ project.title }}</span>
        <span v-if="project.done" class="done">done</span>
        <button v-else type="button" @click="finish(project.id)">finish</button>
      </li>
    </ul>
    <!-- A form sends its call by its button, and nothing by Enter. -->
    <form class="row" @submit.prevent>
      <label>New project <input v-model="title" /></label>
      <button type="button" @click="add">add</button>
    </form>
    <p>{{ page.members }} members</p>
    <form class="row" @submit.prevent>
      <label>Number of a person <input v-model="number" /></label>
      <button type="button" @click="join">add member</button>
    </form>
    <p v-if="refused" class="refused">{{ refused }}</p>
  </main>
</template>
