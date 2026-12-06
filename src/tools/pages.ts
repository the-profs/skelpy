// The pages of the kinds of mistakes, compiled into the binary as the reference and the guide are, so what they say
// is what this version of the compiler does.
import errors from "../../docs/errors.md" with { type: "text" };

export type Page = { code: string; title: string; text: string };

export function errorPages(): Page[] {
  return errors.split(/^(?=## )/m).slice(1).map((part) => {
    const code = /^## (\S+)/.exec(part)![1]!;
    const first = part.split("\n").slice(1).find((line) => line.trim() !== "") ?? "";
    return { code, title: first.replace(/\.$/, "").split(". ")[0]!, text: part.trim() };
  });
}

// What `skelpy explain` and the documentation say before the pages: how fixes and pages are given.
export function errorsIntro(): string {
  return errors.split(/^(?=## )/m)[0]!.trim();
}
