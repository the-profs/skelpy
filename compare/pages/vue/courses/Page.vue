<!-- The page of projects/courses/Home.skyview, in Vue. -->
<script setup>
import { ref } from 'vue'
import { sentence } from '../../live.js'
import { kept, orders } from '../../programs.js'
import { live } from '../live.js'

const { call, held } = live({ orders: orders.courses })

const name = ref('')

// What the server answers a call is said to the person when it refused it.
const asked = async (answer) => (held.says = sentence(await answer))
</script>

<template>
  <main v-if="held.page" class="sky-page">
    <div class="sky-column" style="--gap: 12px">
      <p>Courses</p>
      <p>Your number: {{ held.page.caller }}</p>
      <label class="sky-field"
        ><span class="sky-label">Your name</span>
        <input v-model="name" placeholder="Name" />
      </label>
      <div v-for="course in held.page.all_courses" :key="course.id" class="sky-contents">
        <div class="sky-row" style="--gap: 8px">
          <p>{{ course.title }}</p>
          <button type="button" @click="asked(call('enrol', course.id, name))">enrol</button>
        </div>
      </div>
      <div v-for="count in held.page.seats_left" :key="count.id" class="sky-contents">
        <p v-if="count.title !== null">{{ count.title }}: {{ count.left }} seats left</p>
        <p v-else>{{ count.left }} seats left</p>
      </div>
      <p>Mine</p>
      <div v-for="place in held.page.mine" :key="place.id" class="sky-contents">
        <div class="sky-row" style="--gap: 8px">
          <p>{{ kept(place.name) }}: {{ place.state }}</p>
          <div v-if="place.mark !== null" class="sky-contents">
            <p>mark {{ place.mark }}</p>
          </div>
          <button type="button" @click="asked(call('withdraw', place.id))">withdraw</button>
        </div>
      </div>
      <button type="button" @click="asked(call('forget_me'))">forget me</button>
      <p>My class</p>
      <div v-for="place in held.page.my_class" :key="place.id" class="sky-contents">
        <div class="sky-row" style="--gap: 8px">
          <p>{{ place.turn }}. {{ kept(place.name) }}: {{ place.state }}</p>
          <div v-if="place.mark !== null" class="sky-contents">
            <p>marked {{ place.mark }}</p>
          </div>
          <button type="button" @click="asked(call('mark', place.id, 8))">give 8</button>
        </div>
      </div>
    </div>
  </main>
  <p id="says" role="alert" @click="held.says = ''">{{ held.says }}</p>
</template>
