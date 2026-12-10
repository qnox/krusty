//! The lines a JVM launcher prints on its own when the host exports a JVM options variable. They
//! belong to the machine, not to the program or compiler whose output a test compares.

/// The options variables whose use the launcher announces. `JAVA_TOOL_OPTIONS` and `_JAVA_OPTIONS`
/// are announced as `Picked up NAME: …`, `JDK_JAVA_OPTIONS` as `NOTE: Picked up NAME: …`.
const ANNOUNCED_VARIABLES: [&str; 3] = ["JAVA_TOOL_OPTIONS", "_JAVA_OPTIONS", "JDK_JAVA_OPTIONS"];

/// Whether `line` is a launcher's announcement of one of its options variables.
pub fn is_launcher_banner(line: &str) -> bool {
    let line = line.strip_prefix("NOTE: ").unwrap_or(line);
    ANNOUNCED_VARIABLES.iter().any(|name| {
        line.strip_prefix("Picked up ")
            .and_then(|rest| rest.strip_prefix(name))
            .is_some_and(|rest| rest.starts_with(':'))
    })
}

/// `output` without its launcher banner lines; every other line keeps its terminator.
pub fn without_launcher_banners(output: &str) -> String {
    output
        .split_inclusive('\n')
        .filter(|line| !is_launcher_banner(line))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::without_launcher_banners;

    #[test]
    fn only_the_launcher_announcements_are_banners() {
        let raw = "Picked up JAVA_TOOL_OPTIONS: -Dx=1\nPicked up _JAVA_OPTIONS: -Dy=2\n\
NOTE: Picked up JDK_JAVA_OPTIONS: -Dz=3\nerror: boom\nnot Picked up JAVA_TOOL_OPTIONS: kept\n\
Picked up other: kept\n";
        assert_eq!(
            without_launcher_banners(raw),
            "error: boom\nnot Picked up JAVA_TOOL_OPTIONS: kept\nPicked up other: kept\n"
        );
    }
}
