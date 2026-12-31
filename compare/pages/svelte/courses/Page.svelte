<!-- The page of projects/courses/Home.skyview, in Svelte. -->
<script>
  import { sentence } from '../../live.js'
  import { kept, orders } from '../../programs.js'
  import { live } from '../live.svelte.js'

  const { call, held } = live({ orders: orders.courses })

  let name = $state('')

  // What the server answers a call is said to the person when it refused it.
  const asked = async (answer) => (held.says = sentence(await answer))
</script>

{#if held.page}
  <main class="sky-page">
    <div class="sky-column" style="--gap: 12px">
      <p>Courses</p>
      <p>Your number: {held.page.caller}</p>
      <label class="sky-field"
        ><span class="sky-label">Your name</span>
        <input bind:value={name} placeholder="Name" />
      </label>
      {#each held.page.all_courses as course (course.id)}
        <div class="sky-contents">
          <div class="sky-row" style="--gap: 8px">
            <p>{course.title}</p>
            <button type="button" onclick={() => asked(call('enrol', course.id, name))}>enrol</button>
          </div>
        </div>
      {/each}
      {#each held.page.seats_left as count (count.id)}
        <div class="sky-contents">
          {#if count.title !== null}
            <p>{count.title}: {count.left} seats left</p>
          {:else}
            <p>{count.left} seats left</p>
          {/if}
        </div>
      {/each}
      <p>Mine</p>
      {#each held.page.mine as place (place.id)}
        <div class="sky-contents">
          <div class="sky-row" style="--gap: 8px">
            <p>{kept(place.name)}: {place.state}</p>
            {#if place.mark !== null}
              <div class="sky-contents">
                <p>mark {place.mark}</p>
              </div>
            {/if}
            <button type="button" onclick={() => asked(call('withdraw', place.id))}>withdraw</button>
          </div>
        </div>
      {/each}
      <button type="button" onclick={() => asked(call('forget_me'))}>forget me</button>
      <p>My class</p>
      {#each held.page.my_class as place (place.id)}
        <div class="sky-contents">
          <div class="sky-row" style="--gap: 8px">
            <p>{place.turn}. {kept(place.name)}: {place.state}</p>
            {#if place.mark !== null}
              <div class="sky-contents">
                <p>marked {place.mark}</p>
              </div>
            {/if}
            <button type="button" onclick={() => asked(call('mark', place.id, 8))}>give 8</button>
          </div>
        </div>
      {/each}
    </div>
  </main>
{/if}
<!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_noninteractive_element_interactions -->
<p id="says" role="alert" onclick={() => (held.says = '')}>{held.says}</p>
