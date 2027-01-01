// Page: written by the prototype of the compiler (prototypes/front-js/tools/compile.mjs) from the screen of the same name.
import { T, attr, put, rm } from "../../runtime/front.js"
import { B, S, contains, ne, not } from "../../runtime/values.js"
const t0 = T("<p class=\"sky-hint\" id=\"hint-address\">An address has an @</p>")
const t1 = T("<main class=\"sky-page\"><div class=\"sky-column\" style=\"--gap: 8px\"><label class=\"sky-field\"><span class=\"sky-label\">Email</span><input placeholder=\"you@example.com\" aria-describedby=\"hint-address\"><!></label><p> </p></div></main>")
export default {
  n: { "address": 2, "joined": 4 },
  k: { "address": "" },
  r: {  },
  t: 0,
  m: (w) => { const e = w.e; function pure0_has_at(a0) { return contains(a0, "@") }; return (() => { const r0 = t1.cloneNode(true); const a = r0.firstChild, b = r0.lastChild; const n1 = r0.firstChild, n2 = n1.firstChild, n4 = n2.firstChild, n5 = (n4.firstChild).nextSibling, n6 = n5.nextSibling, n10 = n4.nextSibling, n12 = n10.firstChild; const f3 = { o: false, r() { w.s("address", "") } }; n5.addEventListener("input", () => w.s("address", n5.value)); n5.addEventListener("keydown", (event) => { if (event.key === "Enter" && !event.isComposing && event.keyCode !== 229) { event.preventDefault(); if (B(pure0_has_at(e.address))) { w.c("join", [e.address], f3) } } }); let k8 = 0, g9; let c11; const p = (d) => { let v; if (d & 2) attr(n5, "aria-invalid", (B(ne(e.address, "")) && B(not(pure0_has_at(e.address)))), S); if (d & 2) (v = e.address) !== n5.value && (n5.value = v); if (d & 2) { const k = B((B(ne(e.address, "")) && B(not(pure0_has_at(e.address))))) ? 1 : 2; if (k !== k8) { g9 && rm(g9); g9 = (k8 = k) === 1 ? (() => { const r7 = t0.cloneNode(true); const a = r7.firstChild, b = r7.lastChild; const p = (d) => {  }; p(-1); return { a, b, p } })() : undefined; g9 && put(g9, n6.parentNode, n6) } else g9 && g9.p(d) }; if (d & 4) (v = S(e.joined) + " joined") !== c11 && (n12.data = c11 = v) }; p(-1); return { a, b, p } })() },
}
