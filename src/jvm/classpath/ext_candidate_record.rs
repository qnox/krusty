//! A multifile facade's static callable, as the classpath index stores it: its owner and its
//! facade as interned names, so the index holds no spelled-out strings for either.

use super::ExtCandidate;
use crate::jvm::classpath::{type_name_from, NameId, NameTree};

#[derive(Clone, Debug)]
pub(super) struct ExtCandidateRecord {
    pub(super) owner: NameId,
    pub(super) name: String,
    pub(super) descriptor: String,
    pub(super) ret_desc: String,
    pub(super) signature: Option<String>,
    pub(super) public: bool,
    pub(super) compiler_stdlib: bool,
    pub(super) facade: Option<NameId>,
}

impl ExtCandidateRecord {
    pub(super) fn from_candidate(
        owner: NameId,
        facade: Option<NameId>,
        cand: &ExtCandidate,
    ) -> Self {
        ExtCandidateRecord {
            owner,
            facade,
            name: cand.name.clone(),
            descriptor: cand.descriptor.clone(),
            ret_desc: cand.ret_desc.clone(),
            signature: cand.signature.clone(),
            public: cand.public,
            compiler_stdlib: cand.compiler_stdlib,
        }
    }

    pub(super) fn render(&self, owner_names: &NameTree) -> ExtCandidate {
        ExtCandidate {
            owner: type_name_from(owner_names, self.owner),
            name: self.name.clone(),
            descriptor: self.descriptor.clone(),
            ret_desc: self.ret_desc.clone(),
            signature: self.signature.clone(),
            public: self.public,
            compiler_stdlib: self.compiler_stdlib,
            facade: self
                .facade
                .map(|facade| type_name_from(owner_names, facade)),
        }
    }
}
