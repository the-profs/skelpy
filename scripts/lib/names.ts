// What modules of JavaScript say that nothing holds: each name one reads that nothing binds, and each place where one
// is not JavaScript. TypeScript reads the modules as a browser does, with what a browser names. The linker writes
// what it joins with a short name in place of each name of the module's own (crates/skelpy-front/src/link.rs), by
// the words alone: a name of the browser's it took for the module's, or a name bound in one function and the
// browser's in another, would be written as a name nothing binds, and is said here.
import { mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { basename, join } from "node:path";
import ts from "typescript";

// Each module by a name of its own, as `front.js` or `screens/Page.js`: the lines that say what is wrong, none when
// nothing is.
export function unheld(modules: Map<string, string>): string[] {
  const dir = mkdtempSync(join(tmpdir(), "skelpy-names-"));
  try {
    // Each is written to a file named by a number and the last of its name, which TypeScript says it back by.
    const files = new Map<string, string>();
    for (const [name, source] of modules) {
      const file = `${files.size}-${basename(name)}`;
      writeFileSync(join(dir, file), source);
      files.set(file, name);
    }
    const program = ts.createProgram([...files.keys()].map((file) => join(dir, file)), {
      allowJs: true,
      checkJs: true,
      noEmit: true,
      target: ts.ScriptTarget.ES2024,
      module: ts.ModuleKind.ESNext,
      moduleResolution: ts.ModuleResolutionKind.Bundler,
      lib: ["lib.es2024.d.ts", "lib.dom.d.ts", "lib.dom.iterable.d.ts"],
      types: [],
      skipLibCheck: true,
    });
    const out: string[] = [];
    for (const source of program.getSourceFiles()) {
      const name = files.get(basename(source.fileName));
      if (name === undefined) continue;
      // What is not JavaScript at all, and of what TypeScript says of its types only a name it cannot find: the
      // sources say no types, so the rest is what it cannot know of them.
      const said = [...program.getSyntacticDiagnostics(source), ...program.getSemanticDiagnostics(source).filter((one) => one.code === 2304 || one.code === 2552)];
      for (const one of said) {
        const at = one.start === undefined ? "" : ` at ${source.text.slice(Math.max(0, one.start - 30), one.start + 30).replace(/\n/g, " ")}`;
        out.push(`${name}: ${ts.flattenDiagnosticMessageText(one.messageText, " ")}${at}`);
      }
    }
    return out;
  } finally {
    rmSync(dir, { recursive: true, force: true, maxRetries: 10, retryDelay: 100 });
  }
}
