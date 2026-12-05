// The text of a `.sky` file as the compiler and a package hash read it: without a byte order mark, and with
// every line ending a `\n`. A file saved on Windows, or checked out there with `autocrlf`, is the same program
// and the same package as the one written elsewhere.
export function readSource(text: string): string {
  const bare = text.charCodeAt(0) === 0xfeff ? text.slice(1) : text;
  return bare.includes("\r") ? bare.replace(/\r\n?/g, "\n") : bare;
}
