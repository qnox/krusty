//! Reading a `META-INF/*.kotlin_module` file: the packages it lists and the facades of each.

use super::Pb;

/// Parse a `META-INF/*.kotlin_module` file → `(package fq-name /slashed/, [facade internal names])`.
/// The counterpart of [`crate::metadata::module::build_kotlin_module`]: a length-prefixed
/// big-endian `i32` version (`[len, maj, min, patch]`), a flags word from metadata 1.4 on, then a
/// `Module` protobuf whose field 1 is
/// repeated `PackageParts { package_fq_name = 1 (dotted), short_class_name = 2 (repeated) }`. The
/// package name is returned slashed (`kotlin/collections`) and each facade as a full internal name
/// (`kotlin/collections/CollectionsKt`) so the caller can resolve it directly.
pub fn read_kotlin_module(bytes: &[u8]) -> Vec<(String, Vec<String>)> {
    let Ok((module, _)) = crate::metadata::decode::module_message(bytes) else {
        return Vec::new();
    };
    let mut pb = Pb::new(module);
    // Two carriers matter: the `PackageParts` messages (field 1) and the module-level `jvm_package_name`
    // table (field 3) — the `@JvmPackageName` relocation targets that a `PackageParts` references by
    // index. Collect both, then parse each `PackageParts` against the table.
    let mut parts: Vec<&[u8]> = Vec::new();
    let mut jvm_pkgs: Vec<String> = Vec::new();
    while !pb.at_end() {
        let Some(tag) = pb.varint() else { break };
        match (tag >> 3, tag & 7) {
            (1, 2) => {
                let Some(n) = pb.varint() else { break };
                let Some(msg) = pb.bytes(n as usize) else {
                    break;
                };
                parts.push(msg);
            }
            (3, 2) => {
                let Some(n) = pb.varint() else { break };
                let Some(msg) = pb.bytes(n as usize) else {
                    break;
                };
                jvm_pkgs.push(String::from_utf8_lossy(msg).replace('.', "/"));
            }
            (_, w) => {
                if pb.skip(w).is_none() {
                    break;
                }
            }
        }
    }
    parts
        .into_iter()
        .filter_map(|msg| parse_package_parts(msg, &jvm_pkgs))
        .collect()
}

/// Decode one `PackageParts` message → slashed DECLARED package + full facade internal names. A facade
/// whose class was relocated by `@JvmPackageName` (`kotlin.collections`'s `UArraysKt` emitted into
/// `kotlin/collections/unsigned/`) is still cataloged under its DECLARED package (`@JvmPackageName` is an
/// emit directive, invisible to name resolution) but its internal name uses the JVM location so its
/// `@Metadata` reads from the right class. Fields: `package_fq_name = 1`, `short_class_name = 2`,
/// `class_with_jvm_package_name_short_name = 5`, `class_with_jvm_package_name_package_id = 6` (packed
/// indices into the module `jvm_package_name` table; a list shorter than field 5 repeats its last entry).
fn parse_package_parts(body: &[u8], jvm_pkgs: &[String]) -> Option<(String, Vec<String>)> {
    let mut pb = Pb::new(body);
    let mut pkg: Option<String> = None;
    let mut parts: Vec<String> = Vec::new();
    let mut jvm_shorts: Vec<String> = Vec::new();
    let mut jvm_ids: Vec<usize> = Vec::new();
    while !pb.at_end() {
        let tag = pb.varint()?;
        match (tag >> 3, tag & 7) {
            (1, 2) => {
                let n = pb.varint()? as usize;
                pkg = Some(std::str::from_utf8(pb.bytes(n)?).ok()?.replace('.', "/"));
            }
            (2, 2) => {
                let n = pb.varint()? as usize;
                parts.push(std::str::from_utf8(pb.bytes(n)?).ok()?.to_string());
            }
            (5, 2) => {
                let n = pb.varint()? as usize;
                jvm_shorts.push(std::str::from_utf8(pb.bytes(n)?).ok()?.to_string());
            }
            (6, 2) => {
                let n = pb.varint()? as usize;
                let mut packed = Pb::new(pb.bytes(n)?);
                while !packed.at_end() {
                    jvm_ids.push(packed.varint()? as usize);
                }
            }
            (_, w) => pb.skip(w)?,
        }
    }
    let pkg = pkg?;
    let join = |p: &str, f: &str| {
        if p.is_empty() {
            f.to_string()
        } else {
            format!("{p}/{f}")
        }
    };
    let mut facades: Vec<String> = parts.iter().map(|f| join(&pkg, f)).collect();
    for (k, short) in jvm_shorts.iter().enumerate() {
        // The class is relocated to `jvm_pkgs[id]`; an id list shorter than the shorts repeats its last
        // entry (kotlinc's encoding). No id at all → treat as the declared package.
        let idx = jvm_ids.get(k).or_else(|| jvm_ids.last()).copied();
        let loc = idx
            .and_then(|i| jvm_pkgs.get(i))
            .map_or(pkg.as_str(), |s| s.as_str());
        facades.push(join(loc, short));
    }
    Some((pkg, facades))
}
