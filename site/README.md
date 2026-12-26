# krusty website

The Compose playground is on the homepage. Run the sample or edit it with Auto-run enabled to
load the compiler and libraries. Krusty compiles Kotlin in a browser worker and runs the generated
Wasm in a sandbox. Each successful run starts a fresh composition and shows its text output.

Build the browser assets and serve the Astro site from the repository root.

```sh
rustup target add wasm32-unknown-unknown
cargo install --locked wasm-bindgen-cli --version 0.2.125
./site/scripts/build-demo.sh
npm --prefix site ci
npm --prefix site run dev -- --host 127.0.0.1
```

Open [http://127.0.0.1:4321/#playground](http://127.0.0.1:4321/#playground). Use Node.js 22.23.4 or newer to
build the site and a browser with WebAssembly GC to execute the generated programs.

The compiler is built from `krusty-browser`, which uses the common compiler and Kotlin/Wasm
backend. The standard library, Compose runtime, and their dependencies are separate assets fetched
at build time. The build uses the newest release in `kotlin-versions` and the Wasm conformance
dependencies in `src/plugins/compose/boxes/corpus.txt`.
The site serves the stripped compiler as a gzip artifact and decompresses it in the browser.

Run the browser compiler's integration test after generating the assets.

```sh
KRUSTY_BROWSER_TEST=1 node --test site/test/compose-demo.test.mjs
```

Run `npm --prefix site run build` to generate the static site in `site/dist/`.
