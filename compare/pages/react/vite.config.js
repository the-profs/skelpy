// One build for each program: PROGRAM names its folder, and the page is written to dist/<program>. The components
// are compiled by React Compiler, which remembers what each draws, so none is remembered by hand.
import babel from '@rolldown/plugin-babel'
import react, { reactCompilerPreset } from '@vitejs/plugin-react'
import { defineConfig } from 'vite'

const program = process.env.PROGRAM
if (!program) throw new Error('PROGRAM names the program to build: booking, teams, or courses')

export default defineConfig({
  root: program,
  plugins: [react(), babel({ presets: [reactCompilerPreset()] })],
  // The browsers these pages are for load modules as they are, so nothing is added to teach them to.
  build: { outDir: `../dist/${program}`, emptyOutDir: true, modulePreload: { polyfill: false } },
})
