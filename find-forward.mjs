import { readFileSync, readdirSync, statSync } from "fs";
import { join } from "path";

function walk(dir, out = []) {
  for (const name of readdirSync(dir)) {
    if (name === "node_modules" || name === ".git") continue;
    const p = join(dir, name);
    if (statSync(p).isDirectory()) walk(p, out);
    else if (name.endsWith(".ts")) out.push(p);
  }
  return out;
}

const fn = /(?:export\s+)?(?:async\s+)?function\s+(\w+)\s*\(([^)]*)\)[^{]*\{([^{}]*)\}/g;
for (const file of walk("src")) {
  const text = readFileSync(file, "utf8");
  for (const match of text.matchAll(fn)) {
    const body = match[3].trim();
    const lines = body.split("\n").map((line) => line.trim()).filter(Boolean);
    if (lines.length === 1 && /^return\s+[A-Za-z_][\w.]*\s*\([^;]*\);?$/.test(lines[0])) {
      console.log(`${file}: ${match[1]} -> ${lines[0]}`);
    }
  }
}
