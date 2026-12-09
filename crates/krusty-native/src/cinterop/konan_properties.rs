//! The target sysroot a Kotlin/Native distribution names in `konan/konan.properties`.
//!
//! Kotlin/Native's `cinterop` reads a target's C headers below that target's own toolchain
//! sysroot, not below the build machine's root. The distribution names the toolchain dependency
//! (`toolchainDependency.<target>`) and the sysroot inside it (`targetSysRoot.<target>`, written
//! with `$name` references to other keys). The dependency itself lives below
//! `$KONAN_DATA_DIR/dependencies` (`~/.konan/dependencies` by default), where Kotlin/Native's
//! own tools download it. Nothing here aliases a version or falls back to another directory.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use super::library::CinteropError;

/// How deep `$name` references may nest before the file is called cyclic.
const MAX_REFERENCE_DEPTH: usize = 16;

/// The `key = value` entries of a `konan.properties` file.
struct Properties(HashMap<String, String>);

impl Properties {
    /// `#` comment lines and blank lines are skipped, and a value continues onto the next line
    /// after a trailing `\`.
    fn parse(text: &str) -> Self {
        let mut entries = HashMap::new();
        let mut lines = text.lines();
        while let Some(line) = lines.next() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let mut logical = line.to_string();
            while logical.ends_with('\\') {
                logical.pop();
                logical.truncate(logical.trim_end().len());
                match lines.next() {
                    Some(next) => {
                        logical.push(' ');
                        logical.push_str(next.trim());
                    }
                    None => break,
                }
            }
            if let Some((key, value)) = logical.split_once('=') {
                entries.insert(key.trim().to_string(), value.trim().to_string());
            }
        }
        Self(entries)
    }

    /// The value of `key` with every `$name` replaced by that key's own resolved value. A name
    /// is the longest run of letters, digits, `.`, `_` and `-`.
    fn resolve(&self, key: &str, depth: usize) -> Result<Option<String>, CinteropError> {
        let Some(raw) = self.0.get(key) else {
            return Ok(None);
        };
        if depth > MAX_REFERENCE_DEPTH {
            return Err(CinteropError(format!(
                "konan.properties: `{key}` references itself"
            )));
        }
        let mut resolved = String::new();
        let mut rest = raw.as_str();
        while let Some(at) = rest.find('$') {
            resolved.push_str(&rest[..at]);
            let after = &rest[at + 1..];
            let length = after
                .find(|c: char| !(c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-')))
                .unwrap_or(after.len());
            let name = &after[..length];
            let value = self.resolve(name, depth + 1)?.ok_or_else(|| {
                CinteropError(format!(
                    "konan.properties: `{key}` references `{name}`, which is not defined"
                ))
            })?;
            resolved.push_str(&value);
            rest = &after[length..];
        }
        resolved.push_str(rest);
        Ok(Some(resolved))
    }
}

/// The sysroot of Kotlin/Native target `konan_target` below `dependencies`, as the properties file
/// `properties_text` names it. The sysroot must exist: a missing one is refused by name.
pub(super) fn target_sysroot(
    properties_text: &str,
    konan_target: &str,
    dependencies: &Path,
) -> Result<PathBuf, CinteropError> {
    let properties = Properties::parse(properties_text);
    let key = format!("targetSysRoot.{konan_target}");
    let relative = properties.resolve(&key, 0)?.ok_or_else(|| {
        CinteropError(format!(
            "the Kotlin/Native distribution names no sysroot (`{key}`) for {konan_target}"
        ))
    })?;
    let sysroot = dependencies.join(&relative);
    if !sysroot.is_dir() {
        let dependency = properties
            .resolve(&format!("toolchainDependency.{konan_target}"), 0)?
            .unwrap_or_else(|| relative.clone());
        return Err(CinteropError(format!(
            "the Kotlin/Native sysroot `{dependency}` of {konan_target} is not installed at {}; \
             build any {konan_target} program with kotlinc-native once to download it",
            sysroot.display()
        )));
    }
    Ok(sysroot)
}

/// Where Kotlin/Native keeps downloaded toolchain dependencies: `$KONAN_DATA_DIR/dependencies`,
/// else `~/.konan/dependencies`.
pub(super) fn dependencies_dir() -> Result<PathBuf, CinteropError> {
    let data = match std::env::var_os("KONAN_DATA_DIR").filter(|value| !value.is_empty()) {
        Some(dir) => PathBuf::from(dir),
        None => std::env::var_os("HOME")
            .filter(|value| !value.is_empty())
            .map(|home| PathBuf::from(home).join(".konan"))
            .ok_or_else(|| {
                CinteropError("neither KONAN_DATA_DIR nor HOME names the Kotlin/Native data".into())
            })?,
    };
    Ok(data.join("dependencies"))
}

#[cfg(test)]
mod tests {
    use super::*;

    const PROPERTIES: &str = "\
# a comment
dependenciesUrl = https://example.invalid/native
toolchainDependency.linux_x64 = gcc-8.3.0-glibc-2.19
gccToolchain.linux_x64 = $toolchainDependency.linux_x64
dependencies.linux_x64 = \\
    $toolchainDependency.linux_x64 \\
    other
targetSysRoot.linux_x64 = $gccToolchain.linux_x64/x86_64-unknown-linux-gnu/sysroot
toolchainDependency.linux_arm64 = gcc-8.3.0-glibc-2.25
targetSysRoot.linux_arm64 = $missing/sysroot
";

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("konan-props-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("scratch directory");
        dir
    }

    #[test]
    fn the_sysroot_is_the_nested_reference_below_the_dependencies() {
        let dependencies = scratch("found");
        let sysroot = dependencies.join("gcc-8.3.0-glibc-2.19/x86_64-unknown-linux-gnu/sysroot");
        std::fs::create_dir_all(&sysroot).expect("fake sysroot");
        assert_eq!(
            target_sysroot(PROPERTIES, "linux_x64", &dependencies),
            Ok(sysroot)
        );
    }

    #[test]
    fn a_continued_value_joins_its_lines() {
        let properties = Properties::parse(PROPERTIES);
        assert_eq!(
            properties.resolve("dependencies.linux_x64", 0),
            Ok(Some("gcc-8.3.0-glibc-2.19 other".to_string()))
        );
    }

    #[test]
    fn an_absent_sysroot_is_refused_by_the_dependency_name() {
        let dependencies = scratch("absent");
        let error = target_sysroot(PROPERTIES, "linux_x64", &dependencies).unwrap_err();
        assert_eq!(
            error.to_string(),
            format!(
                "the Kotlin/Native sysroot `gcc-8.3.0-glibc-2.19` of linux_x64 is not installed at \
                 {}; build any linux_x64 program with kotlinc-native once to download it",
                dependencies
                    .join("gcc-8.3.0-glibc-2.19/x86_64-unknown-linux-gnu/sysroot")
                    .display()
            )
        );
    }

    #[test]
    fn an_unnamed_target_and_an_undefined_reference_are_refused() {
        let dependencies = scratch("unnamed");
        assert_eq!(
            target_sysroot(PROPERTIES, "linux_riscv", &dependencies)
                .unwrap_err()
                .to_string(),
            "the Kotlin/Native distribution names no sysroot (`targetSysRoot.linux_riscv`) for linux_riscv"
        );
        assert_eq!(
            target_sysroot(PROPERTIES, "linux_arm64", &dependencies)
                .unwrap_err()
                .to_string(),
            "konan.properties: `targetSysRoot.linux_arm64` references `missing`, which is not defined"
        );
    }
}
