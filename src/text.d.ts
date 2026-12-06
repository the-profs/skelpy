// A Markdown file imported as text, which Bun bundles into the binary: the documentation `skelpy mcp` serves.
declare module "*.md" {
  const text: string;
  export default text;
}
