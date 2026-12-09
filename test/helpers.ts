// What the tests of the language share: a program of many files, the mistakes a program makes, and folders that
// are removed when each test ends.
import { afterEach } from "bun:test";
import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from "fs";
import { tmpdir } from "os";
import { dirname, join } from "path";
import type { Program } from "../src/check/program.ts";
import { CompileError, CompileErrors } from "../src/errors/errors.ts";
import { mapTree, resolveProgram } from "../src/package/package.ts";

// A program of many files, given by name, read from `entry`.
export function programOf(files: Record<string, string>, entry = "app.sky"): Program {
  return resolveProgram(files[entry]!, mapTree(new Map(Object.entries(files))), entry);
}

// Every mistake that making a program finds, none when it compiles.
export function mistakesOf(make: () => unknown): CompileError[] {
  try {
    make();
    return [];
  } catch (err) {
    if (!(err instanceof CompileError)) throw err;
    return err instanceof CompileErrors ? err.all : [err];
  }
}

// New folders for the tests of a file, each removed when its test ends, and with the files given written into it,
// each in its folder.
// On Windows a process that was just stopped may hold its folder for a moment, so a removal is tried again.
export function folders(prefix: string): (files?: Record<string, string>) => string {
  const made: string[] = [];
  afterEach(() => {
    for (const dir of made.splice(0)) rmSync(dir, { recursive: true, force: true, maxRetries: 10, retryDelay: 100 });
  });
  return (files = {}) => {
    const dir = mkdtempSync(join(tmpdir(), `skelpy-${prefix}-`));
    made.push(dir);
    for (const [name, text] of Object.entries(files)) {
      mkdirSync(dirname(join(dir, name)), { recursive: true });
      writeFileSync(join(dir, name), text);
    }
    return dir;
  };
}
