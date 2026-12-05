// The browser client of a released command. The release compiles an entry that sets it before the command starts
// (scripts/release.ts), so no file of the source is rewritten to carry it. From a checkout it is not set, and the
// client is bundled from source.
export function browserRuntime(): string | null {
  const carried = (globalThis as { __SKELPY_RUNTIME__?: unknown }).__SKELPY_RUNTIME__;
  return typeof carried === "string" ? carried : null;
}
