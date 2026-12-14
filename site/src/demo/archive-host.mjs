// The browser's SHA-256 for the compiler's archive host (crates/krusty-browser/src/host.rs).
//
// The compiler is synchronous WebAssembly; the browser's SHA-256 is asynchronous. JSPI lets the
// compiler call it as if it were blocking: the export below is a suspending import, and the
// export that opens the libraries is wrapped with `WebAssembly.promising`. The generated bindings
// import this module by its relative path, so it sits next to them.
//
// Evaluating the module needs JSPI; compiler-worker.js checks for JSPI before it imports the bindings.

let memory;

/** How many times the compiler suspended for the browser's SHA-256. */
export const stats = { sha256: 0 };

/** Point the imports at the compiler instance's memory, once it is instantiated. */
export function useMemory(instanceMemory) {
    memory = instanceMemory;
}

const bytes = (pointer, length) => new Uint8Array(memory.buffer, pointer, length);

/** Write the SHA-256 digest of the bytes to `digest`. */
export const sha256 = new WebAssembly.Suspending(async (data, length, digest) => {
    stats.sha256 += 1;
    const input = bytes(data, length).slice();
    bytes(digest, 32).set(new Uint8Array(await crypto.subtle.digest("SHA-256", input)));
});
