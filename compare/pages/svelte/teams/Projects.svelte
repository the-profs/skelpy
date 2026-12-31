<!-- The page of projects/teams/Projects.skyview, in Svelte. -->
<script>
  import { once, sentence } from '../../live.js'
  import { call, go, held } from './window.svelte.js'

  let { page } = $props()

  let title = $state('')
  let number = $state('')
  // Why the last person was not added, which the page says where its template reads it.
  let refused = $state('')
  const adds = once((titled) => call('add_project', titled))
  const joins = once((person) => call('add_member', person))

  async function add() {
    const answer = await adds(title)
    if (!answer) return
    held.says = sentence(answer)
    if (answer.ok !== undefined) title = ''
  }

  async function join() {
    const answer = await joins(number)
    if (!answer) return
    refused = answer.reject ?? ''
    held.says = answer.reject === undefined ? sentence(answer) : ''
    if (answer.ok !== undefined) number = ''
  }

  const finish = async (id) => (held.says = sentence(await call('finish', id)))
</script>

<!-- The tab is named by the heading of the screen, or by the program while it has none. -->
<svelte:head><title>{page.here[0]?.name || 'teams'}</title></svelte:head>

<main class="page">
  <button type="button" class="back" onclick={() => go(null)}>your companies</button>
  {#each page.here as company (company.id)}
    <h1>{company.name}</h1>
  {/each}
  <ul class="list" role="list">
    {#each page.all_projects as project (project.id)}
      <li>
        <span>{project.title}</span>
        {#if project.done}
          <span class="done">done</span>
        {:else}
          <button type="button" onclick={() => finish(project.id)}>finish</button>
        {/if}
      </li>
    {/each}
  </ul>
  <!-- A form sends its call by its button, and nothing by Enter. -->
  <form class="row" onsubmit={(event) => event.preventDefault()}>
    <label>New project <input bind:value={title} /></label>
    <button type="button" onclick={add}>add</button>
  </form>
  <p>{page.members} members</p>
  <form class="row" onsubmit={(event) => event.preventDefault()}>
    <label>Number of a person <input bind:value={number} /></label>
    <button type="button" onclick={join}>add member</button>
  </form>
  {#if refused}
    <p class="refused">{refused}</p>
  {/if}
</main>
