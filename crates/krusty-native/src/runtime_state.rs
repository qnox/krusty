//! The runtime's mutable global state is classified, so that code which adds some must say who may
//! touch it.
//!
//! `runtime/state.tsv` names every symbol the prebuilt runtime objects define in a writable data
//! section, with the rule that keeps it consistent (`docs/NATIVE.md`, "Runtime state and threads").
//! The table is read from the compiled objects, not from the C text, so a global cannot hide in a
//! macro or a function-local `static`.

use std::collections::BTreeSet;

use object::{Object as _, ObjectSection as _, ObjectSymbol as _, SectionKind, SymbolKind};

use crate::runtime_objects;

const TAGS: &[&str] = &["lock", "thread", "world-stopped", "init-once", "atomic"];

/// `(object, symbol)` rows of the table, as `object<TAB>symbol`, with each row's tag.
fn classified() -> Vec<(String, String)> {
    let mut rows = Vec::new();
    for line in include_str!("../runtime/state.tsv").lines() {
        if line.starts_with('#') || line.is_empty() {
            continue;
        }
        let columns: Vec<&str> = line.split('\t').collect();
        assert_eq!(columns.len(), 4, "state.tsv row needs four columns: {line}");
        assert!(
            TAGS.contains(&columns[2]),
            "state.tsv row `{line}` names a tag outside {TAGS:?}"
        );
        assert!(!columns[3].is_empty(), "state.tsv row `{line}` has no note");
        rows.push((columns[0].to_string(), columns[1].to_string()));
    }
    rows
}

/// A function-local `static` is named `owner.N` by the compiler; the table names it `owner`.
fn without_local_suffix(name: &str) -> &str {
    match name.rsplit_once('.') {
        Some((owner, digits))
            if !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit()) =>
        {
            owner
        }
        _ => name,
    }
}

fn defined_mutable_globals() -> BTreeSet<(String, String)> {
    let mut found = BTreeSet::new();
    for target in crate::NativeTarget::ALL {
        let Some(objects) = runtime_objects(*target) else {
            continue;
        };
        for (file, bytes) in objects {
            let parsed = object::File::parse(*bytes).expect("a runtime object parses");
            let stem = file
                .strip_prefix("krusty_")
                .and_then(|name| name.strip_suffix(".o"))
                .expect("a runtime object is named krusty_<source>.o");
            for symbol in parsed.symbols() {
                if symbol.is_undefined()
                    || matches!(symbol.kind(), SymbolKind::Section | SymbolKind::File)
                {
                    continue;
                }
                let Some(index) = symbol.section_index() else {
                    continue;
                };
                let writable = matches!(
                    parsed.section_by_index(index).expect("its section").kind(),
                    SectionKind::Data
                        | SectionKind::UninitializedData
                        | SectionKind::Tls
                        | SectionKind::UninitializedTls
                );
                let name = symbol.name().expect("a symbol name");
                // `$d` marks data inside a code section and `.L…` is a constant pool entry the
                // compiler made: neither is a variable of the runtime.
                if writable && !name.is_empty() && !name.starts_with('$') && !name.starts_with(".L")
                {
                    found.insert((stem.to_string(), without_local_suffix(name).to_string()));
                }
            }
        }
    }
    found
}

#[test]
fn every_mutable_runtime_global_is_classified() {
    if !crate::prebuilt_available() {
        assert!(
            std::env::var_os("CI").is_none(),
            "CI must build the native runtime, but krusty was built without a C compiler for it"
        );
        return;
    }
    let table = classified();
    let listed: BTreeSet<(String, String)> = table.iter().cloned().collect();
    assert_eq!(table.len(), listed.len(), "state.tsv names a symbol twice");
    let present = defined_mutable_globals();
    let unclassified: Vec<String> = present
        .difference(&listed)
        .map(|(file, symbol)| format!("{file}\t{symbol}"))
        .collect();
    let stale: Vec<String> = listed
        .difference(&present)
        .map(|(file, symbol)| format!("{file}\t{symbol}"))
        .collect();
    assert_eq!(
        (unclassified, stale),
        (Vec::<String>::new(), Vec::<String>::new()),
        "runtime/state.tsv must list exactly the mutable globals the runtime defines: the first \
         list is globals with no row (add one with its tag), the second is rows with no global"
    );
}
