# Whole-program KLIB signature ownership

Kotlin/Wasm 2.5.0 compiled `Producer.kt` as `exact_owner` and `Caller.kt` as `caller`. Both archives use the Wasm JS target and source paths relative to this directory. The caller was compiled against the owner. Its archived manifest omits the `depends` entry to reproduce a producer manifest that carries no dependency edges. Its metadata and IR retain the compiler output.

To reproduce the inputs, point `stdlib` at the Kotlin/Wasm JS standard library and run these commands from this directory.

```sh
work=$(mktemp -d)
kotlinc-wasm -Xwasm-target=wasm-js -nopack -ir-output-name exact_owner -ir-output-dir "$work/owner" -libraries "$stdlib" -Xklib-relative-path-base="$PWD" Producer.kt
kotlinc-wasm -Xwasm-target=wasm-js -nopack -ir-output-name caller -ir-output-dir "$work/caller" -libraries "$stdlib:$work/owner" -Xklib-relative-path-base="$PWD" Caller.kt
sed -i '/^depends=/d' "$work/caller/default/manifest"
for module in owner caller; do
    (cd "$work/$module" && zip -0 -q -r "$work/$module.klib" default)
done
kotlinc-wasm -Xwasm-target=wasm-js -nopack -ir-output-name main -ir-output-dir "$work/main" -libraries "$stdlib:$work/owner.klib:$work/caller.klib" Main.kt
kotlinc-wasm -Xwasm-target=wasm-js -Xinclude="$work/main" -Xir-produce-js -Xpartial-linkage-loglevel=ERROR -ir-output-name main -ir-output-dir "$work/app" -libraries "$stdlib:$work/owner.klib:$work/caller.klib"
node "$work/app/main.mjs"
```

The program prints `OK` after writing and reading the generic interface property through the two serialized accessor signatures.
