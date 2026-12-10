//! The checked member call edges of library declarations, kept with the provider that declares
//! them.
//!
//! An edge states what a member inherits from its override family: its semantic role and the
//! declarations it overrides. It is a function of the libraries' declarations and the API level
//! they are read at, and names no identity a compilation assigned, so every compilation over the
//! same libraries, on any thread, reads the one check instead of walking the member's hierarchy
//! again.

use std::sync::RwLock;

use crate::fx_hash::HashMap;
use crate::ir::CheckedMemberCallEdge;
use crate::language_version::LanguageVersion;
use crate::libraries::KlibDependencyCallable;

#[derive(Default)]
pub struct MemberCallEdges {
    edges: RwLock<HashMap<(LanguageVersion, KlibDependencyCallable), CheckedMemberCallEdge>>,
}

impl MemberCallEdges {
    /// The edge of `member` read at `api_version`, from `check` on its first request. A member
    /// whose check fails keeps no edge, so the next request reports the failure again. `check`
    /// reads the libraries, so no lock is held across it.
    pub fn get_or_check<E>(
        &self,
        api_version: LanguageVersion,
        member: &KlibDependencyCallable,
        check: impl FnOnce() -> Result<CheckedMemberCallEdge, E>,
    ) -> Result<CheckedMemberCallEdge, E> {
        let key = (api_version, member.clone());
        if let Some(edge) = self
            .edges
            .read()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .get(&key)
        {
            return Ok(edge.clone());
        }
        let edge = check()?;
        Ok(self
            .edges
            .write()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .entry(key)
            .or_insert(edge)
            .clone())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::libraries::KlibDeclarationSignature;
    use crate::metadata::id_signature::KlibPublicIdSignature;

    fn member(name: &str) -> KlibDependencyCallable {
        KlibDependencyCallable {
            module: "lib".to_owned(),
            declaration: KlibDeclarationSignature::Public(
                KlibPublicIdSignature::classifier(crate::types::type_name("demo/Owner"))
                    .member_function(name, name),
            ),
        }
    }

    const API: LanguageVersion = LanguageVersion::new(2, 4);

    #[test]
    fn an_edge_is_checked_once_for_a_member_at_one_api_level() {
        let edges = MemberCallEdges::default();
        let mut checks = 0;
        let mut check = |edges: &MemberCallEdges, api, name: &str| {
            edges.get_or_check(api, &member(name), || {
                checks += 1;
                Ok::<_, ()>(CheckedMemberCallEdge::default())
            })
        };
        assert_eq!(
            check(&edges, API, "f"),
            Ok(CheckedMemberCallEdge::default())
        );
        assert_eq!(
            check(&edges, API, "f"),
            Ok(CheckedMemberCallEdge::default())
        );
        assert_eq!(
            check(&edges, API, "g"),
            Ok(CheckedMemberCallEdge::default())
        );
        let older = LanguageVersion::new(2, 3);
        assert_eq!(
            check(&edges, older, "f"),
            Ok(CheckedMemberCallEdge::default())
        );
        assert_eq!(checks, 3);
    }

    #[test]
    fn a_failed_check_is_reported_again() {
        let edges = MemberCallEdges::default();
        assert_eq!(edges.get_or_check(API, &member("f"), || Err(1)), Err(1));
        assert_eq!(
            edges.get_or_check(API, &member("f"), || Ok::<_, i32>(
                CheckedMemberCallEdge::default()
            )),
            Ok(CheckedMemberCallEdge::default())
        );
    }
}
