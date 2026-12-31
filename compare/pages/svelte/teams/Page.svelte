<!-- The pages of projects/teams, in Svelte: the screen the window is at, and what it says over it. -->
<script>
  import { arrived } from '../../live.js'
  import Projects from './Projects.svelte'
  import Start from './Start.svelte'
  import { held } from './window.svelte.js'

  // The page starts at its heading when it comes to another screen, and not when it loads or is sent its screen
  // again.
  const within = $derived(held.page?.in)
  let loaded = false
  $effect(() => {
    if (within === undefined) return
    if (loaded) arrived()
    loaded = true
  })
</script>

{#if held.page}
  {#if held.page.in}
    {#key held.page.in}
      <Projects page={held.page} />
    {/key}
  {:else}
    <Start page={held.page} />
  {/if}
{/if}
<!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_noninteractive_element_interactions -->
<p id="says" role="alert" onclick={() => (held.says = '')}>{held.says}</p>
