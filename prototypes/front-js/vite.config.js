// One build for each program and each host: HOST names the folder of hosts/, PROGRAM the program's folder in it, and
// the page is written to dist/<host>/<program>, with the tool and the options the pages of the three frameworks are
// built with (compare/pages/*/vite.config.js).
import { defineConfig } from 'vite'

const { HOST: host, PROGRAM: program } = process.env
if (!host || !program) throw new Error('HOST names the host, port or skelpy, and PROGRAM the program: booking, teams, or courses')

export default defineConfig({
  root: `hosts/${host}/${program}`,
  build: { outDir: `../../../dist/${host}/${program}`, emptyOutDir: true, modulePreload: { polyfill: false } },
})
