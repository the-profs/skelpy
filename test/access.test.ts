// What a person who uses the keyboard, or reads with low vision, meets (roadmap 4.6): the compiler refuses a click
// the keyboard cannot reach and a tabindex that changes the order Tab goes in; the window works out the contrast of a
// text as WCAG does, and a dev server writes what a window found once each, with nothing the page showed.
import { describe, expect, test } from "bun:test";
import { contrast } from "../src/client/access.ts";
import { World } from "../src/runtime/world.ts";
import { load, mistakesOf, programOf } from "./helpers.ts";

const page = (template: string) => ({
  "sky.json": '{ "name": "app", "version": "0.1.0", "main": "app.sky" }',
  "app.sky": "shared n = 0\n",
  "Home.skyview": `<skelpy setup screen>\n  local open = false\n</skelpy>\n\n<template>\n  <main>\n    ${template}\n  </main>\n</template>\n`,
});
const said = (template: string) => mistakesOf(() => programOf(page(template))).map((one) => one.reason);

describe("what the keyboard reaches", () => {
  test("a click is on an element Tab reaches and Enter presses", () => {
    expect(said(`<button type="button" @click="open = true">Open</button>`)).toEqual([]);
    expect(said(`<a href="/x" @click="open = true">Open</a>`)).toEqual([]);
    expect(said(`<div class="card" @click="open = true">Open</div>`)).toEqual(["a <div> with @click is not reached by the keyboard, and Enter does not press it"]);
    expect(said(`<li @click="open = true">Open</li>`)).toEqual(["a <li> with @click is not reached by the keyboard, and Enter does not press it"]);
    expect(said(`<a @click="open = true">Open</a>`)).toEqual(["an <a> with @click and no href is not reached by the keyboard"]);
  });

  test("the order Tab goes in is the page's", () => {
    expect(said(`<input tabindex="0" aria-label="name" />`)).toEqual([]);
    expect(said(`<p tabindex="-1">Hi</p>`)).toEqual([]);
    expect(said(`<button type="button" tabindex="2">Go</button>`)).toEqual(["a tabindex of 2 changes the order the keyboard goes in, which is the page's"]);
  });
});

describe("the contrast of a text", () => {
  test("is worked out as WCAG does", () => {
    const white: [number, number, number, number] = [255, 255, 255, 1];
    expect(contrast([0, 0, 0, 1], white)).toBeCloseTo(21, 5);
    expect(contrast([170, 170, 170, 1], white)).toBeCloseTo(2.32, 2);
    // The lightest grey on white that WCAG AA takes for a text.
    expect(contrast([118, 118, 118, 1], white)).toBeGreaterThan(4.5);
    expect(contrast([119, 119, 119, 1], white)).toBeLessThan(4.5);
  });
});

describe("what a window found", () => {
  test("is written in the server log once each, by a dev server only", () => {
    const world = new World(load("shared n = 0\n"));
    world.audit("Home", ["<p.faint> in main: its text has a contrast of 2.32 to 1"]);
    expect(world.logs).toEqual([]);
    world.audits = true;
    world.audit("Home", ["<p.faint> in main: its text has a contrast of 2.32 to 1", "<p.faint> in main: its text has a contrast of 2.32 to 1"]);
    world.audit("Home", ["<p.faint> in main: its text has a contrast of 2.32 to 1"]);
    expect(world.logs).toEqual(["access: Home: <p.faint> in main: its text has a contrast of 2.32 to 1"]);
  });
});
