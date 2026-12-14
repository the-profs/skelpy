// The most a request's body may hold on each route, before it is decoded or its sender known: what the operator
// sends, a call with its arguments; what /account takes, a code or a device; and a frame of a window's socket. A
// node of a cluster takes more, a copy of another's state (`CLUSTER_BYTES`, serve/cluster.ts).
export const OPERATOR_BYTES = 1 << 20;
export const ACCOUNT_BYTES = 4 << 10;
export const WINDOW_FRAME_BYTES = 1 << 20;

// A request's body read as it arrives, and refused past a limit before it is all read: each route of the server says
// how much it takes, so a sender no one knows yet cannot make the server hold more.
export async function readBody(req: Request, max: number): Promise<Uint8Array | null> {
  const declared = Number(req.headers.get("content-length") ?? "0");
  if (declared > max) return null;
  if (!req.body) return new Uint8Array(0);
  const chunks: Uint8Array[] = [];
  let size = 0;
  const reader = req.body.getReader();
  for (;;) {
    const { value, done } = await reader.read();
    if (done) break;
    size += value.byteLength;
    if (size > max) {
      await reader.cancel();
      return null;
    }
    chunks.push(value);
  }
  return Buffer.concat(chunks);
}

