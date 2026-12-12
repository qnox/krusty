import assert from "node:assert/strict";
import { readFile } from "node:fs/promises";
import { test } from "node:test";
import { gunzipSync } from "node:zlib";

const assets = new URL("../public/demo-assets/", import.meta.url);

test("the browser compiler runs a Compose program and reports the next edit's diagnostics", {
    skip: !process.env.KRUSTY_BROWSER_TEST,
}, async () => {
    const { default: init, Archive, Compiler } = await import(new URL("compiler.js", assets));
    await init({ module_or_path: gunzipSync(await readFile(new URL("compiler_bg.wasm.gz", assets))) });
    const { readLibraries } = await import("../src/demo/libraries.mjs");
    const manifest = JSON.parse(await readFile(new URL("libraries.json", assets), "utf8"));
    const { stdlib, dependencies } = await readLibraries(manifest, async (name) => {
        const bytes = await readFile(new URL(name, assets));
        return new Archive(name, bytes);
    });
    const compiler = new Compiler(stdlib, dependencies);
    try {
        const sample = await readFile(new URL("../src/demo/Main.kt", import.meta.url), "utf8");
        for (const [source, expected] of [[sample, "Hello, Compose!"], [sample.replace("Hello,", "Welcome,"), "Welcome, Compose!"]]) {
            const result = compiler.compile(source);
            try {
                assert.equal(result.diagnostics, "");
                const loader = await import("data:text/javascript;base64," + Buffer.from(result.loader).toString("base64"));
                let output = "";
                await loader.run(result.wasm, (text) => { output += text; });
                assert.equal(output, expected + "\n");
            } finally {
                result.free();
            }
        }
        const invalid = compiler.compile("fun main() { missing() }");
        try {
            assert.equal(invalid.diagnostics, "Main.kt:1:14: error: unresolved reference 'missing'.\nfun main() { missing() }\n             ^^^^^^^\n");
            assert.equal(invalid.wasm, undefined);
            assert.equal(invalid.loader, undefined);
        } finally {
            invalid.free();
        }
    } finally {
        compiler.free();
    }
});
