//! Test-fixture `// LANGUAGE:` directives.

/// `// LANGUAGE: +X -Y` directives → the `-XXLanguage:` flags the reference test runner passes to
/// kotlinc, preceded by the JVM property that admits a test-only feature when one is named, as the
/// runner's own compiler runs under it. Each feature is spelled as the pinned reference release
/// knows it (`+CompanionBlocks` is `+CompanionBlocksAndExtensions` before 2.5). Krusty reads the
/// directives from the source itself.
pub fn kotlinc_args(src: &str) -> Vec<String> {
    kotlinc_args_for(krusty::kotlin_version::environment_release(), src)
}

/// [`kotlinc_args`] for the reference release `release`, which a test pins itself.
pub fn kotlinc_args_for(release: krusty::kotlin_version::KotlinVersion, src: &str) -> Vec<String> {
    let table = krusty::features::FeatureTable::for_version(release)
        .expect("the reference release has a feature table");
    let flags = language_tokens(src)
        .flat_map(|token| table.language_arguments(token))
        .collect::<Vec<_>>();
    let mut arguments =
        krusty::conformance::reference_jvm_properties(flags.iter().map(String::as_str));
    arguments.extend(flags);
    arguments
}

/// The features `src`'s `// LANGUAGE:` directives switch on or off, as krusty reads them.
pub fn feature_settings(src: &str) -> Vec<krusty::features::FeatureSetting> {
    language_tokens(src)
        .filter_map(|token| {
            let (enabled, name) = match token.as_bytes().first()? {
                b'+' => (true, &token[1..]),
                b'-' => (false, &token[1..]),
                _ => return None,
            };
            Some(krusty::features::FeatureSetting {
                feature: name.to_string(),
                enabled,
            })
        })
        .collect()
}

fn language_tokens(src: &str) -> impl Iterator<Item = &str> {
    src.lines()
        .enumerate()
        .filter_map(|(index, line)| {
            let line = if index == 0 {
                line.strip_prefix('\u{feff}').unwrap_or(line)
            } else {
                line
            };
            line.trim().strip_prefix("// LANGUAGE:")
        })
        .flat_map(str::split_whitespace)
        .map(|token| token.trim_end_matches(','))
}
