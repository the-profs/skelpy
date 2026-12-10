// The program a bench measures: its module, and its one screen, Page, a view that reads the module as `app`.
import type { Program } from "../src/check/program.ts";
import { mapTree, resolveProgram } from "../src/package/package.ts";

export function program(source: string, template: string): Program {
  const setup = template.includes("app.") ? "  import app\n" : "";
  const files = new Map([
    ["sky.json", `{ "name": "app", "version": "0.1.0", "main": "app.sky" }`],
    ["app.sky", source],
    ["Page.skyview", `<skelpy setup screen home>\n${setup}</skelpy>\n\n<template>\n  ${template}\n</template>\n`],
  ]);
  return resolveProgram(source, mapTree(files), "app.sky");
}
