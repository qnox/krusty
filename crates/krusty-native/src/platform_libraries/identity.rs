//! Whether krusty's platform library is the same library as the stock one it stands in for.
//!
//! Both are interop libraries made from one `.def` file by one Kotlin release's rules, so their
//! manifests agree on the module, the release and format versions, the target, and every `.def`
//! property that decides which C declarations exist and how they link. The producer's own record of
//! what it read (`includedHeaders`, the forward declarations) and how its bodies call C
//! (`ir_provider`) are krusty's to differ in, and are not compared.

use krusty::klib::KlibManifest;
use std::path::{Path, PathBuf};

/// The manifest fields the two libraries must agree on, in the order a disagreement is reported.
const FIELDS: [&str; 15] = [
    "unique_name",
    "interop",
    "compiler_version",
    "abi_version",
    "metadata_version",
    "builtins_platform",
    "native_targets",
    "depends",
    "package",
    "headers",
    "headerFilter",
    "compilerOpts",
    "linkerOpts",
    "excludedFunctions",
    "excludedMacros",
];

/// The first identity field on which krusty's platform library disagrees with the stock one.
#[derive(Debug, PartialEq, Eq)]
pub struct PlatformLibraryMismatch {
    pub module: String,
    pub stock: PathBuf,
    pub replacement: PathBuf,
    pub field: &'static str,
    pub stock_value: Option<String>,
    pub replacement_value: Option<String>,
}

impl std::fmt::Display for PlatformLibraryMismatch {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let value = |value: &Option<String>| match value {
            Some(value) => format!("`{value}`"),
            None => "absent".to_owned(),
        };
        write!(
            formatter,
            "krusty's platform library {} cannot stand in for Kotlin/Native's `{}` at {}: their \
             manifests' `{}` differ (Kotlin/Native: {}, krusty: {})",
            self.replacement.display(),
            self.module,
            self.stock.display(),
            self.field,
            value(&self.stock_value),
            value(&self.replacement_value),
        )
    }
}

impl std::error::Error for PlatformLibraryMismatch {}

/// The first identity field `stock` (read from `stock_path`) and `replacement` (from
/// `replacement_path`) disagree on, if any. A field's value is its words: the manifest writers
/// differ only in how they space a list.
pub(crate) fn mismatch(
    module: &str,
    (stock_path, stock): (&Path, &KlibManifest),
    (replacement_path, replacement): (&Path, &KlibManifest),
) -> Option<PlatformLibraryMismatch> {
    let field = FIELDS
        .into_iter()
        .find(|field| words(stock, field) != words(replacement, field))?;
    Some(PlatformLibraryMismatch {
        module: module.to_owned(),
        stock: stock_path.to_path_buf(),
        replacement: replacement_path.to_path_buf(),
        field,
        stock_value: stock.get(field).map(str::to_owned),
        replacement_value: replacement.get(field).map(str::to_owned),
    })
}

fn words<'a>(manifest: &'a KlibManifest, field: &str) -> Option<Vec<&'a str>> {
    manifest
        .get(field)
        .map(|value| value.split_whitespace().collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    const STOCK: &str = "\
abi_version=2.4.0
builtins_platform=NATIVE
compilerOpts=-D_ANSI_SOURCE -D_POSIX_C_SOURCE\\=199309
compiler_version=2.4.21
depends=stdlib
excludedFunctions=ns_sign ns_verify
excludedMacros=p_section
exportForwardDeclarations=cnames.structs.__locale_data
headers=alloca.h ar.h
includedHeaders=usr/include/alloca.h
interop=true
ir_provider=kotlin.native.cinterop
linkerOpts=-lresolv -lm
metadata_version=2.4.0
native_targets=linux_x64
package=platform.posix
short_name=posix
unique_name=org.jetbrains.kotlin.native.platform.posix
";

    fn manifest(text: &str) -> KlibManifest {
        KlibManifest::parse(text.as_bytes()).expect("a manifest")
    }

    fn compare(replacement: &str) -> Option<PlatformLibraryMismatch> {
        mismatch(
            "org.jetbrains.kotlin.native.platform.posix",
            (Path::new("stock"), &manifest(STOCK)),
            (Path::new("krusty"), &manifest(replacement)),
        )
    }

    #[test]
    fn the_producer_record_and_call_mode_are_not_identity() {
        let replacement = STOCK
            .replace(
                "includedHeaders=usr/include/alloca.h",
                "includedHeaders=elsewhere",
            )
            .replace(
                "exportForwardDeclarations=cnames.structs.__locale_data\n",
                "",
            )
            .replace("ir_provider=kotlin.native.cinterop\n", "")
            .replace("short_name=posix\n", "")
            .replace("headers=alloca.h ar.h", "headers=alloca.h   ar.h");
        assert_eq!(compare(&replacement), None);
    }

    #[test]
    fn every_identity_field_is_compared_and_named() {
        for field in FIELDS {
            let line = STOCK
                .lines()
                .find(|line| line.split_once('=').is_some_and(|(key, _)| key == field));
            let (replacement, stock_value) = match line {
                Some(line) => (
                    STOCK.replace(&format!("{line}\n"), &format!("{line} changed\n")),
                    Some(manifest(STOCK).get(field).expect("present").to_owned()),
                ),
                None => (format!("{STOCK}{field}=added\n"), None),
            };
            let found = compare(&replacement).expect("a changed field is a mismatch");
            assert_eq!(
                (found.field, found.stock_value, found.replacement_value),
                (
                    field,
                    stock_value.clone(),
                    Some(match &stock_value {
                        Some(value) => format!("{value} changed"),
                        None => "added".to_owned(),
                    })
                ),
            );
        }
    }

    #[test]
    fn a_mismatch_names_the_field_both_values_and_both_libraries() {
        let found = compare(&STOCK.replace("linkerOpts=-lresolv -lm\n", ""))
            .expect("a missing field is a mismatch");
        assert_eq!(
            found.to_string(),
            "krusty's platform library krusty cannot stand in for Kotlin/Native's \
             `org.jetbrains.kotlin.native.platform.posix` at stock: their manifests' `linkerOpts` \
             differ (Kotlin/Native: `-lresolv -lm`, krusty: absent)"
        );
    }
}
