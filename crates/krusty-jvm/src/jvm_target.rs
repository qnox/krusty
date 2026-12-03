//! The `-jvm-target` values kotlinc accepts, and the class-file major version each one writes.

use krusty::kotlin_version::{KotlinVersion, Quirk, ReferenceProfile};

/// The newest `-jvm-target` the reference release accepts.
fn newest(release: KotlinVersion) -> u16 {
    if ReferenceProfile::of_release(release).has(Quirk::JvmTargetsEndAt26) {
        26
    } else {
        28
    }
}

/// Map a kotlinc `-jvm-target` value to the class-file major version it produces under the
/// reference `release`, or to kotlinc's own error for a value it refuses: `1.6` is named as no
/// longer supported, and anything else outside `1.8` and `9` up to the release's newest target
/// (including the bare `6`, `7` and `8`) is an unknown target.
pub fn class_major(value: &str, release: KotlinVersion) -> Result<u16, String> {
    let newest = newest(release);
    match value {
        "1.8" => Ok(52),
        "1.6" => Err(
            "JVM target 1.6 is no longer supported. Please migrate to JVM target 1.8 or above"
                .to_string(),
        ),
        _ => value
            .parse::<u16>()
            .ok()
            .filter(|&n| (9..=newest).contains(&n) && n.to_string() == value)
            .map(|n| n + 44)
            .ok_or_else(|| {
                let supported = (9..=newest)
                    .map(|n| n.to_string())
                    .collect::<Vec<_>>()
                    .join(", ");
                format!("unknown JVM target version: {value}\nSupported versions: 1.8, {supported}")
            }),
    }
}
