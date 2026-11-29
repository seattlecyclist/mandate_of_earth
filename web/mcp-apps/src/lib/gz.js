// Data the build gzipped and inlined as base64 (build.mjs), unpacked in the browser without any fetch.
export function gunzip(b64) {
  const bytes = Uint8Array.from(atob(b64), (c) => c.charCodeAt(0));
  return new Response(new Blob([bytes]).stream().pipeThrough(new DecompressionStream("gzip")));
}
