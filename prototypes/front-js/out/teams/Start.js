// Start: written by the prototype of the compiler (prototypes/front-js/tools/compile.mjs) from the screen of the same name.
import { T, each, put, rm } from "../../runtime/front.js"
import { B, S, eq, field, keyed, list } from "../../runtime/values.js"
import { Some } from "../../runtime/kinds.js"
const t0 = T("<span> </span>")
const t1 = T("<span>A new company</span>")
const t2 = T("<li><!><button type=\"button\">open</button></li>")
const t3 = T("<p>You are in no company yet.</p>")
const t4 = T("<main class=\"page\"><h1>Your companies</h1><p class=\"number\">Your number: <code> </code></p><ul class=\"list\" role=\"list\"><!></ul><!><form class=\"row\"><label>New company <input></label><button type=\"button\">make</button></form></main>")
export default {
  n: { "caller": 2, "mine": 4, "mine#Start.1": 8, "name": 16 },
  k: { "name": "" },
  r: {  },
  t: 30,
  m: (w) => { const e = w.e; return (() => { const r0 = t4.cloneNode(true); const a = r0.firstChild, b = r0.lastChild; const n1 = r0.firstChild, n2 = (n1.firstChild).nextSibling, n3 = (n2.firstChild).nextSibling, n5 = n3.firstChild, n6 = n2.nextSibling, n7 = n6.firstChild, n23 = n6.nextSibling, n28 = n23.nextSibling, n29 = n28.firstChild, n30 = (n29.firstChild).nextSibling, n31 = n29.nextSibling; let c4; const b22 = each(n7, (r8) => { const r9 = t2.cloneNode(true); const a = r9.firstChild, b = r9.lastChild; const n10 = r9.firstChild, n11 = n10.firstChild, n21 = n11.nextSibling; let x12, x13; let k19 = 0, g20; n21.addEventListener("click", (event) => { event.preventDefault(); w.g("Projects", [], field(r8, "company")) }); const p = (d, x) => { r8 = x; let v; if (d & 1) { const k = B(((x12 = field(r8, "company_name")) instanceof Some && (x13 = x12.value, true))) ? 1 : 2; if (k !== k19) { g20 && rm(g20); g20 = (k19 = k) === 1 ? (() => { const r14 = t0.cloneNode(true); const a = r14.firstChild, b = r14.lastChild; const n15 = r14.firstChild, n17 = n15.firstChild; let c16; const p = (d) => { let v; if (d & 1) (v = S(x13)) !== c16 && (n17.data = c16 = v) }; p(-1); return { a, b, p } })() : (() => { const r18 = t1.cloneNode(true); const a = r18.firstChild, b = r18.lastChild; const p = (d) => {  }; p(-1); return { a, b, p } })(); g20 && put(g20, n11.parentNode, n11) } else g20 && g20.p(d | 1) } }; p(-1, r8); return { a, b, p } }, (r8) => keyed(field(r8, "id")), 0); let k25 = 0, g26; const f27 = { o: false, r() { w.s("name", "") } }; n30.addEventListener("input", () => w.s("name", n30.value)); n31.addEventListener("click", (event) => { event.preventDefault(); w.c("open_company", [e.name], f27) }); const p = (d) => { let v; if (d & 2) (v = S(e.caller)) !== c4 && (n5.data = c4 = v); if (d & 4) { b22(list(e.mine), d) }; if (d & 8) { const k = B(eq(e["mine#Start.1"], 0)) ? 1 : 2; if (k !== k25) { g26 && rm(g26); g26 = (k25 = k) === 1 ? (() => { const r24 = t3.cloneNode(true); const a = r24.firstChild, b = r24.lastChild; const p = (d) => {  }; p(-1); return { a, b, p } })() : undefined; g26 && put(g26, n23.parentNode, n23) } else g26 && g26.p(d) }; if (d & 16) (v = e.name) !== n30.value && (n30.value = v) }; p(-1); return { a, b, p } })() },
}
