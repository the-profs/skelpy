<!-- The page of projects/booking/Page.skyview, in Vue. -->
<script setup>
import { ref } from 'vue'
import { sentence } from '../../live.js'
import { kept, orders } from '../../programs.js'
import { live } from '../live.js'

const { call, held } = live({ orders: orders.booking })

const party = ref(2)
const name = ref('')
const phone = ref('')

const money = (cents) => `EUR ${(cents / 100).toFixed(2)}`
// What the server answers a call is said to the person when it refused it.
const asked = async (answer) => (held.says = sentence(await answer))
</script>

<template>
  <main v-if="held.page" class="sky-page">
    <div class="sky-column" style="--gap: 12px">
      <p>Tonight</p>
      <p>deposit {{ money(held.page.quoted) }}</p>
      <div v-for="slot in held.page.open_slots" :key="slot.id" class="sky-contents">
        <div class="sky-row" style="--gap: 8px">
          <p>{{ slot.label }}: {{ slot.seats_left }} seats</p>
          <button type="button" @click="asked(call('request', slot.id, party, name, phone))">book</button>
        </div>
      </div>
      <div class="sky-row" style="--gap: 8px">
        <button type="button" @click="party = party - 1">fewer</button>
        <p>{{ party }} guests</p>
        <button type="button" @click="party = party + 1">more</button>
      </div>
      <label class="sky-field"
        ><span class="sky-label">Name</span>
        <input v-model="name" placeholder="Your name" />
      </label>
      <label class="sky-field"
        ><span class="sky-label">Phone</span>
        <input v-model="phone" placeholder="Your phone" />
      </label>
      <div v-for="booking in held.page.mine" :key="booking.id" class="sky-contents">
        <div class="sky-column" style="--gap: 8px">
          <p>{{ kept(booking.name) }}: {{ booking.party }} guests, {{ booking.state }}</p>
          <div class="sky-row" style="--gap: 8px">
            <button type="button" @click="asked(call('cancel'))">cancel</button>
            <button type="button" @click="asked(call('forget_me'))">forget me</button>
          </div>
        </div>
      </div>
    </div>
  </main>
  <p id="says" role="alert" @click="held.says = ''">{{ held.says }}</p>
</template>
