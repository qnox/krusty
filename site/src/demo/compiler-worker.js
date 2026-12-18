import { readLibraries } from "./libraries.mjs";

const assets = new URL("/demo-assets/", self.location.origin);

async function loadAsset(name) {
    const response = await fetch(new URL(name, assets));
    if (!response.ok) throw new Error(`Could not load ${name} (HTTP ${response.status})`);
    return response;
}

async function prepareCompiler() {
    const bindings = new URL("compiler.js", assets);
    const [module, archive, manifest] = await Promise.all([
        import(/* @vite-ignore */ bindings.href),
        loadAsset("compiler_bg.wasm.gz"),
        loadAsset("libraries.json").then((response) => response.json()),
    ]);
    const binary = new Response(archive.body.pipeThrough(new DecompressionStream("gzip")), {
        headers: { "Content-Type": "application/wasm" },
    });
    const [, { stdlib, dependencies }] = await Promise.all([
        module.default({ module_or_path: binary }),
        readLibraries(manifest, async (name) => {
            const response = await loadAsset(name);
            return [name, new Uint8Array(await response.arrayBuffer())];
        }),
    ]);
    return new module.Compiler(
        new module.Archive(...stdlib),
        dependencies.map((library) => new module.Archive(...library)),
    );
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
