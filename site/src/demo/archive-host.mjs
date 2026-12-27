// The browser's SHA-256 for the compiler's archive host (crates/krusty-browser/src/host.rs).
//
// The compiler is synchronous WebAssembly; the browser's SHA-256 is asynchronous. JSPI lets the
// compiler call it as if it were blocking: the export below is a suspending import, and the
// export that opens the libraries is wrapped with `WebAssembly.promising`. The compiler digests
// each archive as one buffer, so it suspends once per archive.
// The generated bindings import this module by its relative path, so it sits next to them.
//
// Evaluating the module needs JSPI; compiler-worker.js checks for it before it imports the bindings.

let memory;

/** How many times the compiler suspended for SHA-256, and how long those requests took. */
export const stats = { sha256: 0, sha256Bytes: 0, sha256Ms: 0 };

/** Point the imports at the compiler instance's memory, once it is instantiated. */
export function useMemory(instanceMemory) {
    memory = instanceMemory;
}

const bytes = (pointer, length) => new Uint8Array(memory.buffer, pointer, length);

/** Digest `length` bytes at `pointer` with SHA-256 into the 32 bytes at `digest`. */
export const sha256 = new WebAssembly.Suspending(async (pointer, length, digest) => {
    const started = performance.now();
    const input = bytes(pointer, length).slice();
    const result = await crypto.subtle.digest("SHA-256", input);
    bytes(digest, 32).set(new Uint8Array(result));
    stats.sha256 += 1;
    stats.sha256Bytes += length;
    stats.sha256Ms += performance.now() - started;
});
