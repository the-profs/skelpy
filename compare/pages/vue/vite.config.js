// One build for each program: PROGRAM names its folder, and the page is written to dist/<program>. The page uses
// none of the options of Vue 2, so they are left out of what a browser is sent, as Vue says to.
import vue from '@vitejs/plugin-vue'
import { defineConfig } from 'vite'

const program = process.env.PROGRAM
if (!program) throw new Error('PROGRAM names the program to build: booking, teams, or courses')

export default defineConfig({
  root: program,
  plugins: [vue()],
  define: { __VUE_OPTIONS_API__: false, __VUE_PROD_DEVTOOLS__: false, __VUE_PROD_HYDRATION_MISMATCH_DETAILS__: false },
  // The browsers these pages are for load modules as they are, so nothing is added to teach them to.
  build: { outDir: `../dist/${program}`, emptyOutDir: true, modulePreload: { polyfill: false } },
})
