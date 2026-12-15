# Inherited member ownership across Kotlin/Wasm archives

Kotlin/Wasm 2.5.0 compiled the two owners and the caller. The initializer of `Holder` captures the inherited `ChildCounter.count` member signature in an anonymous function. `ChildCounter` has no serialized declaration for `count`. The two producer archives deliberately publish the same class signature with different direct supertypes. `caller_with_manifest.klib` adds a manifest edge to the original owner. It shares the caller’s Kotlin-produced metadata and IR with `caller.klib`.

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
