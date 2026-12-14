// The browser's SHA-256 for the compiler's archive host (crates/krusty-browser/src/host.rs).
//
// The compiler is synchronous WebAssembly; the browser's SHA-256 is asynchronous. JSPI lets the
// compiler call it as if it were blocking: the export below is a suspending import, and the
// export that opens the libraries is wrapped with `WebAssembly.promising`. The compiler passes an
// archive's entries in one call, which digests them concurrently, so it suspends once per archive.
// The generated bindings import this module by its relative path, so it sits next to them.
//
// Evaluating the module needs JSPI; compiler-worker.js checks for it before it imports the bindings.

let memory;

/** How many times the compiler suspended for SHA-256, and how many entries those requests covered. */
export const stats = { sha256: 0, sha256Entries: 0, sha256Ms: 0 };

/** Point the imports at the compiler instance's memory, once it is instantiated. */
export function useMemory(instanceMemory) {
    memory = instanceMemory;
}

const bytes = (pointer, length) => new Uint8Array(memory.buffer, pointer, length);

/** Digest `count` inputs with SHA-256; see `sha256_many` in host.rs for the layout of `jobs`. */
export const sha256_many = new WebAssembly.Suspending(async (count, jobs) => {
    const started = performance.now();
    const view = new Uint32Array(memory.buffer, jobs, count * 3).slice();
    const inputs = Array.from({ length: count }, (_, i) =>
        bytes(view[i * 3], view[i * 3 + 1]).slice());
    const digests = await Promise.all(inputs.map((input) => crypto.subtle.digest("SHA-256", input)));
    digests.forEach((digest, i) => bytes(view[i * 3 + 2], 32).set(new Uint8Array(digest)));
    stats.sha256 += 1;
    stats.sha256Entries += count;
    stats.sha256Ms += performance.now() - started;
});
