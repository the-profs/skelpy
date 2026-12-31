// One build for each program: PROGRAM names its folder, and the page is written to dist/<program>.
import { svelte } from '@sveltejs/vite-plugin-svelte'
import { defineConfig } from 'vite'

const program = process.env.PROGRAM
if (!program) throw new Error('PROGRAM names the program to build: booking, teams, or courses')

export default defineConfig({
  root: program,
  plugins: [svelte()],
  // The browsers these pages are for load modules as they are, so nothing is added to teach them to.
  build: { outDir: `../dist/${program}`, emptyOutDir: true, modulePreload: { polyfill: false } },
})
