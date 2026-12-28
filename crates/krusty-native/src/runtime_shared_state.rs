//! Which runtime functions reach shared state, as the table `runtime/entries.tsv` lists them.

/// Whether the runtime function `symbol` reaches shared state, so that a thread running without
/// the lock must take it back around a call of it.
pub(crate) fn reaches(symbol: &str) -> bool {
    static SYMBOLS: std::sync::OnceLock<std::collections::HashSet<&'static str>> =
        std::sync::OnceLock::new();
    SYMBOLS
        .get_or_init(|| {
            include_str!("../runtime/entries.tsv")
                .lines()
                .filter(|line| !line.starts_with('#') && !line.is_empty())
                .filter_map(|line| line.split_once('\t').map(|(symbol, _)| symbol))
                .collect()
        })
        .contains(symbol)
}
