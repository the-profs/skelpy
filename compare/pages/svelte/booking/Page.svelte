<!-- The page of projects/booking/Page.skyview, in Svelte. -->
<script>
  import { sentence } from '../../live.js'
  import { kept, orders } from '../../programs.js'
  import { live } from '../live.svelte.js'

  const { call, held } = live({ orders: orders.booking })

  let party = $state(2)
  let name = $state('')
  let phone = $state('')

  const money = (cents) => `EUR ${(cents / 100).toFixed(2)}`
  // What the server answers a call is said to the person when it refused it.
  const asked = async (answer) => (held.says = sentence(await answer))
</script>

{#if held.page}
  <main class="sky-page">
    <div class="sky-column" style="--gap: 12px">
      <p>Tonight</p>
      <p>deposit {money(held.page.quoted)}</p>
      {#each held.page.open_slots as slot (slot.id)}
        <div class="sky-contents">
          <div class="sky-row" style="--gap: 8px">
            <p>{slot.label}: {slot.seats_left} seats</p>
            <button type="button" onclick={() => asked(call('request', slot.id, party, name, phone))}>book</button>
          </div>
        </div>
      {/each}
      <div class="sky-row" style="--gap: 8px">
        <button type="button" onclick={() => (party = party - 1)}>fewer</button>
        <p>{party} guests</p>
        <button type="button" onclick={() => (party = party + 1)}>more</button>
      </div>
      <label class="sky-field"
        ><span class="sky-label">Name</span>
        <input bind:value={name} placeholder="Your name" />
      </label>
      <label class="sky-field"
        ><span class="sky-label">Phone</span>
        <input bind:value={phone} placeholder="Your phone" />
      </label>
      {#each held.page.mine as booking (booking.id)}
        <div class="sky-contents">
          <div class="sky-column" style="--gap: 8px">
            <p>{kept(booking.name)}: {booking.party} guests, {booking.state}</p>
            <div class="sky-row" style="--gap: 8px">
              <button type="button" onclick={() => asked(call('cancel'))}>cancel</button>
              <button type="button" onclick={() => asked(call('forget_me'))}>forget me</button>
            </div>
          </div>
        </div>
      {/each}
    </div>
  </main>
{/if}
<!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_noninteractive_element_interactions -->
<p id="says" role="alert" onclick={() => (held.says = '')}>{held.says}</p>
