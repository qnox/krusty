# Inherited member ownership across Kotlin/Wasm archives

Kotlin/Wasm 2.5.0 compiled the two owners and the caller. The initializer of `Holder` captures the inherited `ChildCounter.count` member signature in an anonymous function. `ChildCounter` has no serialized declaration for `count`. The two producer archives deliberately publish the same class signature with different direct supertypes. `caller_with_manifest.klib` adds a manifest edge to the original owner. It shares the caller’s Kotlin-produced metadata and IR with `caller.klib`.

The Kotlin/Wasm archives are not committed. The tests build them from the sources here with the newest supported kotlinc-wasm (`krusty_test_support::fixture_klib`, which also removes the caller's `depends` entry on the owner and writes `caller_with_manifest`). The commands below are what that producer runs; the Native archives are built the same way by kotlinc-native of the oldest supported release.



Set `stdlib` to the Kotlin/Wasm JS standard library and run these commands from this directory.

```sh
work=$(mktemp -d)
kotlinc-wasm -Xwasm-target=wasm-js -nopack -ir-output-name inherited_owner -ir-output-dir "$work/owner" -libraries "$stdlib" -Xklib-relative-path-base="$PWD" "$PWD/Owner.kt"
kotlinc-wasm -Xwasm-target=wasm-js -nopack -ir-output-name inherited_alternate -ir-output-dir "$work/alternate" -libraries "$stdlib" -Xklib-relative-path-base="$PWD" "$PWD/Alternative.kt"
kotlinc-wasm -Xwasm-target=wasm-js -nopack -ir-output-name inherited_caller -ir-output-dir "$work/caller" -libraries "$stdlib:$work/owner" -Xklib-relative-path-base="$PWD" "$PWD/Caller.kt"
sed -i '/^depends=/d' "$work/caller/default/manifest"
cp -r "$work/caller" "$work/caller_with_manifest"
printf 'depends=inherited_owner\n' >> "$work/caller_with_manifest/default/manifest"
for module in owner alternate caller caller_with_manifest; do
    (cd "$work/$module" && zip -0 -q -r "$work/$module.klib" default)
done
kotlinc-wasm -Xwasm-target=wasm-js -nopack -ir-output-name main -ir-output-dir "$work/main" -libraries "$stdlib:$work/owner.klib:$work/caller.klib" Main.kt
kotlinc-wasm -Xwasm-target=wasm-js -Xinclude="$work/main" -Xir-produce-js -Xpartial-linkage-loglevel=ERROR -ir-output-name main -ir-output-dir "$work/app" -libraries "$stdlib:$work/owner.klib:$work/caller.klib"
node "$work/app/main.mjs"
```

The program prints `OK`.

## Kotlin/Native

The Native `owner` and `caller` archives are not committed; the e2e test builds them. They are `Owner.kt` and `Caller.kt` compiled by kotlinc-native 2.4.21, the oldest supported release, so every supported kotlinc-native reads them. The caller's manifest drops the `depends` entry for the owner. kotlinc-native links the program and prints `OK`.

```sh
work=$(mktemp -d)
kotlinc-native -p library -nopack -module-name inherited_owner -Xklib-relative-path-base="$PWD" -o "$work/owner" Owner.kt
kotlinc-native -p library -nopack -module-name inherited_caller -Xklib-relative-path-base="$PWD" -l "$work/owner" -o "$work/caller" Caller.kt
sed -i '/^depends=/c\depends=stdlib' "$work/caller/default/manifest"
for module in owner caller; do
    (cd "$work/$module" && zip -0 -q -r "$work/$module.klib" default)
done
kotlinc-native -p program -o "$work/app" -l "$work/owner.klib" -l "$work/caller.klib" Main.kt
"$work/app.kexe"
```
