// A widget (roadmap 3.10): code that Skelpy does not write, declared with its props and its events, used as a tag,
// and checked where it is used. The browser part, the frame and what it cannot reach, is scripts/widget.ts.
import { describe, expect, test } from "bun:test";
import { mapText, programMap } from "../src/tools/map.ts";
import { mistakesOf, programOf } from "./helpers.ts";

const app = `export record Point {
  id: Id
  day: Int
  sold: Int
}
shared points: List[Point] = []
export view PointRow(Point) {
  allow anyone
  id
  day
  sold
}
export flow all_points(points) as PointRow limit 50
export effect note(day: Int) {
  allow anyone
}
`;

const files = (use: string, declare = `import widget Chart from "widgets/chart.js" {\n    points: List[Point]\n    title: Option[Text]\n    on pick(day: Int)\n  }`) => ({
  "sky.json": '{ "name": "w", "version": "0.1.0", "main": "app.sky" }',
  "app.sky": app,
  "widgets/chart.js": "export default function chart(root, props, emit) {}\n",
  // What the widget is not given, the screen shows, so the import is used either way.
  "Home.skyview": `<skelpy setup screen home>\n  import app { all_points, note${declare.includes("Point") ? ", Point" : ""} }\n  ${declare}\n  local picked = 0\n</skelpy>\n\n<template>\n  <main>\n    ${use}\n    <p s-for="row in all_points key row.id">{row.day} {picked}</p>\n    <button type="button" @click="note(1)">Note</button>\n  </main>\n</template>\n`,
});
const said = (use: string, declare?: string) => mistakesOf(() => programOf(files(use, declare))).map((one) => one.reason);

describe("a widget", () => {
  test("is given its props and runs an action for each event, and the map says the screen runs it", () => {
    const prog = programOf(files(`<Chart :points="all_points" @pick="note(day)" class="chart" />`));
    const text = mapText(programMap(prog));
    expect(text).toContain("runs code that is not Skelpy's, in a frame of its own, given only its props: Chart, widgets/chart.js");
    expect(text).toContain("screen Home runs widgets/chart.js, which reads only what it is given and reaches nothing of the page or the server");
    // The call its event makes is the screen's, as a button's is.
    expect(programMap(prog).screens[0]!.calls).toEqual(["note"]);
  });

  test("is drawn by a component that declares it, in the screen the component is put in", () => {
    const box = '<skelpy setup>\n  props(t: Text)\n  import widget Chart from "widgets/chart.js" {\n    title: Option[Text]\n  }\n</skelpy>\n<template>\n  <div><Chart :title="t" /></div>\n</template>\n';
    const home = '<skelpy setup screen home>\n  import ui.Box\n</skelpy>\n\n<template>\n  <main><Box t="x" /></main>\n</template>\n';
    const prog = programOf({ ...files(""), "Home.skyview": home, "ui/Box.skyview": box });
    expect(mapText(programMap(prog))).toContain("screen Home runs widgets/chart.js");
  });

  test("is checked where it is used", () => {
    expect(said(`<Chart :points="all_points" />`)).toEqual([]);
    expect(said(`<Chart />`)).toEqual(["Chart needs points"]);
    expect(said(`<Chart :points="all_points" :colour="1" />`)).toEqual(["Chart takes no colour"]);
    expect(said(`<Chart :points="all_points" @hover="picked = 1" />`)).toEqual(["Chart has no event hover"]);
    expect(said(`<Chart :points="1" />`)).toEqual(["points of Home.Chart is List[Point], found Int"]);
    expect(said(`<Chart :points="all_points" onload="x" />`)).toEqual(["onload runs code, and a view acts by @load or another event of its own"]);
    expect(said(`<Chart :points="all_points" width="300" />`)).toEqual(["Chart takes no width"]);
    expect(said(`<Chart :points="all_points"><p>Hi</p></Chart>`)).toEqual(["Chart draws what it shows itself, and is given nothing inside it"]);
    expect(said(`<Chart :points="all_points" @pick="picked = days" />`)).toEqual(["unknown name days"]);
  });

  test("is declared with a file of JavaScript, and gives its actions what a window sends", () => {
    expect(said(`<Chart :points="all_points" />`, `import widget Chart from "widgets/chart.ts"`)[0]).toBe("a widget is a file of JavaScript, .js");
    expect(said(`<Chart :points="all_points" />`, `import widget Chart from "widgets/none.js"`)[0]).toBe("widgets/none.js is not in the program's folder");
    expect(said(`<Chart />`, `import widget Chart from "widgets/chart.js" {\n    on pick(days: List[Int])\n  }`)).toEqual([]);
    expect(said(`<Chart @pick="picked = 1" />`, `import widget Chart from "widgets/chart.js" {\n    on pick(days: List[Int])\n  }`)).toEqual(["days of the event pick is List[Int], and a widget gives an Int, a Text, a Bool, or an Id"]);
  });
});
