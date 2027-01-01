// One build for each program: PROGRAM names its folder, BUILT the folder `skelpy build` wrote the program's screens
// to, and the page is written to dist/<program>. The screens and what they are drawn with are modules as any other
// of the page, which the page's own tool packs with it.
import { defineConfig } from 'vite'

const program = process.env.PROGRAM
const built = process.env.BUILT
if (!program) throw new Error('PROGRAM names the program to build: booking, teams, or courses')
if (!built) throw new Error('BUILT names the folder `skelpy build` wrote the screens of the program to')

export default defineConfig({
  root: program,
  resolve: { alias: { built } },
  // The browsers these pages are for load modules as they are, so nothing is added to teach them to.
  build: { outDir: `../dist/${program}`, emptyOutDir: true, modulePreload: { polyfill: false } },
})
