//! `kotlin.Any`'s three runtime-dispatched members and the one rule that recognizes them.

use super::{wk, OverriddenDeclaration, Ty, TyKind, TypeName};

pub const ANY_SLOTS: u32 = 3;

/// Which of `kotlin.Any`'s three members a slot answers.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum AnyMember {
    Equals,
    HashCode,
    ToString,
}

impl AnyMember {
    /// The three, in slot order.
    pub const ALL: [Self; ANY_SLOTS as usize] = [Self::Equals, Self::HashCode, Self::ToString];

    /// The slot every table holds this member in.
    pub fn slot(self) -> u32 {
        match self {
            Self::Equals => 0,
            Self::HashCode => 1,
            Self::ToString => 2,
        }
    }

    /// The one recognizer of `Any`'s three runtime-dispatched members: a declaration is one when
    /// `kotlin.Any` itself declares it (`owned_by_any`), or when the member hierarchy froze an
    /// override of one of `Any`'s declarations for it. `is_any` says whether an overridden
    /// declaration's owner is `kotlin.Any`, the only part a target spells for itself.
    ///
    /// `toString` answers a non-null `kotlin.String`; `equals` takes `Any?`; none has a receiver.
    pub fn of_signature(
        owned_by_any: bool,
        name: &str,
        receiver: Option<Ty>,
        params: &[Ty],
        ret: Ty,
        overridden: &[OverriddenDeclaration],
        is_any: impl Fn(TypeName) -> bool,
    ) -> Option<Self> {
        owned_by_any
            .then(|| Self::declared_by_any(name, receiver, params, ret))
            .flatten()
            .or_else(|| {
                overridden.iter().find_map(|declaration| {
                    is_any(declaration.owner)
                        .then(|| {
                            Self::declared_by_any(
                                &declaration.name,
                                declaration.receiver,
                                &declaration.params,
                                declaration.ret,
                            )
                        })
                        .flatten()
                })
            })
    }

    /// Which of `kotlin.Any`'s own declarations has this complete declared signature.
    fn declared_by_any(name: &str, receiver: Option<Ty>, params: &[Ty], ret: Ty) -> Option<Self> {
        if receiver.is_some() {
            return None;
        }
        let nullable_any = Ty::nullable(Ty::obj_name(wk::any()));
        match (name, params) {
            ("toString", []) if Self::is_non_null_string(ret) => Some(Self::ToString),
            ("hashCode", []) if ret == Ty::Int => Some(Self::HashCode),
            ("equals", [parameter]) if ret == Ty::Boolean && *parameter == nullable_any => {
                Some(Self::Equals)
            }
            _ => None,
        }
    }

    fn is_non_null_string(ty: Ty) -> bool {
        ty == Ty::String || matches!(ty.kind(), TyKind::Obj(owner, _) if owner == wk::string())
    }
}
