import { readLibraries } from "./libraries.mjs";

const jspiMissing =
    "This browser is too old to run the compiler: it lacks WebAssembly JSPI " +
    "(JavaScript Promise Integration). Use Chrome or Edge 137 or later, Safari 27 or later, " +
    "or Firefox 153 or later.";

const assets = new URL("/demo-assets/", self.location.origin);

async function loadAsset(name) {
    const response = await fetch(new URL(name, assets));
    if (!response.ok) throw new Error(`Could not load ${name} (HTTP ${response.status})`);
    return response;
}

async function prepareCompiler() {
    if (typeof WebAssembly.Suspending !== "function" || typeof WebAssembly.promising !== "function") {
        throw new Error(jspiMissing);
    }
    const bindings = new URL("compiler.js", assets);
    const [module, archiveHost, archive, manifest] = await Promise.all([
        import(/* @vite-ignore */ bindings.href),
        import(/* @vite-ignore */ new URL("archive-host.mjs", assets).href),
        loadAsset("compiler_bg.wasm.gz"),
        loadAsset("libraries.json").then((response) => response.json()),
    ]);
    const binary = new Response(archive.body.pipeThrough(new DecompressionStream("gzip")), {
        headers: { "Content-Type": "application/wasm" },
    });
    const [exports, { stdlib, dependencies }] = await Promise.all([
        module.default({ module_or_path: binary }),
        readLibraries(manifest, async (name) => {
            const response = await loadAsset(name);
            return [name, new Uint8Array(await response.arrayBuffer())];
        }),
    ]);
    archiveHost.useMemory(exports.memory);
    for (const library of [stdlib, ...dependencies]) module.stage_archive(new module.Archive(...library));
    // Inflating and digesting suspend on the browser's own APIs, so the open runs as a promising export.
    await WebAssembly.promising(exports.krusty_open)();
    return module.Compiler.opened();
}

let compiler;
self.onmessage = async ({ data: { id, source, warm } }) => {
    try {
        compiler ??= prepareCompiler();
        if (warm) {
            // The error, if any, is reported to the Run that awaits the same promise.
            compiler.then(() => self.postMessage({ phase: "ready" }), () => {});
            return;
        }
        const instance = await compiler;
        self.postMessage({ id, phase: "compiling" });
        const result = instance.compile(source);
        try {
            const { diagnostics, wasm, loader } = result;
            self.postMessage({ id, diagnostics, wasm, loader }, wasm ? [wasm.buffer] : []);
        } finally {
            result.free();
        }
    } catch (error) {
        self.postMessage({ id, error: String(error) });
    }
};
