<!-- The page of projects/teams/Start.skyview, in Svelte. -->
<script>
  import { once, sentence } from '../../live.js'
  import { call, go, held } from './window.svelte.js'

  let { page } = $props()

  let name = $state('')
  const opens = once((named) => call('open_company', named))

  // A company that was made is where its person goes, and the form is as it was.
  async function make() {
    const answer = await opens(name)
    if (!answer) return
    held.says = sentence(answer)
    if (answer.ok === undefined) return
    name = ''
    go(answer.ok)
  }
</script>

<!-- The tab is named by the heading of the screen. -->
<svelte:head><title>Your companies</title></svelte:head>

<main class="page">
  <h1>Your companies</h1>
  <p class="number">Your number: <code>{page.caller}</code></p>
  <ul class="list" role="list">
    {#each page.mine as member (member.id)}
      <li>
        <span>{member.company_name ?? 'A new company'}</span>
        <button type="button" onclick={() => go(member.company)}>open</button>
      </li>
    {/each}
  </ul>
  {#if page.mine.length === 0}
    <p>You are in no company yet.</p>
  {/if}
  <!-- A form sends its call by its button, and nothing by Enter. -->
  <form class="row" onsubmit={(event) => event.preventDefault()}>
    <label>New company <input bind:value={name} /></label>
    <button type="button" onclick={make}>make</button>
  </form>
</main>
