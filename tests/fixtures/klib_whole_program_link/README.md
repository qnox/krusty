# Whole-program KLIB signature ownership

Kotlin/Wasm 2.5.0 compiled `Producer.kt` as `exact_owner` and `Caller.kt` as `caller`. Both archives use the Wasm JS target and source paths relative to this directory. The caller was compiled against the owner. Its archived manifest omits the `depends` entry to reproduce a producer manifest that carries no dependency edges. Its metadata and IR retain the compiler output.

The Kotlin/Wasm archives are not committed. The tests build them from the sources here with the newest supported kotlinc-wasm (`krusty_test_support::fixture_klib`, which also removes the caller's `depends` entry on the owner). The commands below are what that producer runs; the Native archives are built the same way by kotlinc-native of the oldest supported release.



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

## Kotlin/Native

The Native `owner` and `caller` archives are not committed; the e2e test builds them. They are the same two sources compiled by kotlinc-native 2.4.21, the oldest supported release, so every supported kotlinc-native reads them. As above, the caller's manifest drops the `depends` entry for the owner. kotlinc-native 2.4.21 and 2.5.0 both link the program and print `OK`, so Kotlin/Native resolves an exact owner outside the producer's manifest the same way Kotlin/Wasm does.

```sh
work=$(mktemp -d)
kotlinc-native -p library -nopack -module-name exact_owner -Xklib-relative-path-base="$PWD" -o "$work/owner" Producer.kt
kotlinc-native -p library -nopack -module-name caller -Xklib-relative-path-base="$PWD" -l "$work/owner" -o "$work/caller" Caller.kt
sed -i '/^depends=/c\depends=stdlib' "$work/caller/default/manifest"
for module in owner caller; do
    (cd "$work/$module" && zip -0 -q -r "$work/$module.klib" default)
done
kotlinc-native -p program -o "$work/app" -l "$work/owner.klib" -l "$work/caller.klib" Main.kt
"$work/app.kexe"
```
