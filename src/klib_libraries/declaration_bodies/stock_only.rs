//! Declarations a Kotlin/Native platform library declares and krusty's replacement of it does not.
//!
//! krusty compiles against its own direct-call platform libraries in place of the ones
//! Kotlin/Native ships (docs/NATIVE.md, "C interop"). A replacement records the signatures only
//! the library it replaces declares ([`crate::klib::STOCK_ONLY_SIGNATURES_ENTRY`]), so a body calling one is
//! declined by saying so. The replaced library is never read: the recorded signatures only word
//! the decline, and no call binds to them.

use crate::fx_hash::{HashMap, HashSet};
use crate::klib::STOCK_ONLY_SIGNATURES_ENTRY;
use crate::libraries::KlibDeclarationSignature;
use crate::metadata::id_signature::KlibPublicIdSignature;

use super::KlibDeclarationBodies;

/// Per replacement module, the signatures only the library it replaces declares.
#[derive(Clone, Debug, Default)]
pub(super) struct StockOnlyDeclarations(HashMap<String, HashSet<KlibPublicIdSignature>>);

/// Read an entry [`STOCK_ONLY_SIGNATURES_ENTRY`]. A line that is not a
/// rendered public signature is refused, never skipped.
pub(crate) fn parse(text: &str) -> Result<HashSet<KlibPublicIdSignature>, String> {
    text.lines()
        .enumerate()
        .map(|(index, line)| {
            KlibPublicIdSignature::from_rendered(line).ok_or_else(|| {
                format!(
                    "line {} of {STOCK_ONLY_SIGNATURES_ENTRY} is not a signature: {line:?}",
                    index + 1
                )
            })
        })
        .collect()
}

impl KlibDeclarationBodies {
    /// These bodies, knowing the signatures each replacement module's replaced library alone
    /// declares.
    pub(crate) fn with_stock_only(
        mut self,
        declarations: impl IntoIterator<Item = (String, HashSet<KlibPublicIdSignature>)>,
    ) -> Self {
        self.stock_only.0.extend(declarations);
        self
    }

    /// The replacement module, reachable from `body_module`, whose replaced library alone declares
    /// `declaration`.
    pub(crate) fn stock_only_declarer(
        &self,
        body_module: &str,
        declaration: &KlibDeclarationSignature,
    ) -> Option<&str> {
        let KlibDeclarationSignature::Public(signature) = declaration else {
            return None;
        };
        if self.stock_only.0.is_empty() {
            return None;
        }
        let reachable = self.body_provider_modules(body_module);
        let mut declarers = self
            .stock_only
            .0
            .iter()
            .filter(|(module, signatures)| {
                reachable.contains(module.as_str()) && signatures.contains(signature)
            })
            .map(|(module, _)| module.as_str());
        let declarer = declarers.next()?;
        declarers.next().is_none().then_some(declarer)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_entry_is_one_rendered_signature_a_line_and_nothing_else() {
        let line = "platform.posix/krusty_standin_stock_only|krusty_standin_stock_only(){}[100]";
        assert_eq!(
            parse(&format!("{line}\n")),
            Ok(HashSet::from_iter([KlibPublicIdSignature::from_rendered(
                line
            )
            .expect("a signature")]))
        );
        assert_eq!(parse(""), Ok(HashSet::default()));
        assert_eq!(
            parse(&format!("{line}\nnot a signature\n")),
            Err(format!(
                "line 2 of {STOCK_ONLY_SIGNATURES_ENTRY} is not a signature: \"not a signature\""
            ))
        );
    }
}
