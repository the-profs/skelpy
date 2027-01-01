// Board: written by the prototype of the compiler (prototypes/front-js/tools/compile.mjs) from the screen of the same name.
import { T, attr, each } from "../../runtime/front.js"
import { S, div, has, keyed, length, list, map, mul, place, range, rem } from "../../runtime/values.js"
import { Tuple } from "../../runtime/kinds.js"
const t0 = T("<button></button>")
const t1 = T("<main class=\"life\"><h1> </h1><div class=\"board\"><!></div><p> </p><button>Next</button></main>")
export default {
  n: { "generation": 2, "alive": 4 },
  k: {  },
  r: {  },
  t: 6,
  m: (w) => { const e = w.e; function pure0_side() { return 12 }; function pure1_cells() { return map(range(0, mul(pure0_side(), pure0_side())), (g7) => new Tuple([rem(g7, pure0_side()), div(g7, pure0_side())])) }; return (() => { const r0 = t1.cloneNode(true); const a = r0.firstChild, b = r0.lastChild; const n1 = r0.firstChild, n2 = n1.firstChild, n4 = n2.firstChild, n5 = n2.nextSibling, n6 = n5.firstChild, n12 = n5.nextSibling, n14 = n12.firstChild, n15 = n12.nextSibling; let c3; const b11 = each(n6, (r8) => { const r9 = t0.cloneNode(true); const a = r9.firstChild, b = r9.lastChild; const n10 = r9.firstChild; n10.addEventListener("click", (event) => { event.preventDefault(); w.c("turn", [place(r8, 0), place(r8, 1)]) }); const p = (d, x) => { r8 = x; if (d & 5) attr(n10, "aria-pressed", has(e.alive, new Tuple([place(r8, 0), place(r8, 1)])), S); if (d & 1) attr(n10, "aria-label", S(place(r8, 0)) + ", " + S(place(r8, 1)), S) }; p(-1, r8); return { a, b, p } }, (r8) => keyed(new Tuple([place(r8, 0), place(r8, 1)])), 4); let c13; n15.addEventListener("click", (event) => { event.preventDefault(); w.c("step", []) }); const p = (d) => { let v; if (d & 2) (v = "Generation " + S(e.generation)) !== c3 && (n4.data = c3 = v); if (d === -1) attr(n5, "style", "--side: " + S(pure0_side()), S); if (d & 4) { b11(list(pure1_cells()), d) }; if (d & 4) (v = S(length(e.alive)) + " cells are alive") !== c13 && (n14.data = c13 = v) }; p(-1); return { a, b, p } })() },
}
