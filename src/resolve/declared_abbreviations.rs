//! The abbreviations a declared type carries into the expressions that read it, taken from the
//! spelling it was written with.

use super::finalized_projection::spelled_children;
use crate::fir::{ResolvedTypeAbbreviation, ResolvedTypeAbbreviations};
use crate::spelling::Spelled;
use crate::types::Ty;

/// What a read of a value parameter of type `ty` carries. A `vararg` parameter writes its element
/// type, so what `spelled` names is the array's argument.
pub(super) fn of_parameter(
    spelled: &Spelled,
    vararg: bool,
    ty: Ty,
) -> Option<ResolvedTypeAbbreviations> {
    let mut abbreviations = Vec::new();
    if !vararg {
        collect(spelled, ty, &mut Vec::new(), &mut abbreviations);
    } else if let Some(&element) = spelled_children(ty).first() {
        // A primitive array has no argument to abbreviate.
        collect(spelled, element, &mut vec![0], &mut abbreviations);
    }
    ResolvedTypeAbbreviations::new(abbreviations)
}

fn collect(
    spelled: &Spelled,
    ty: Ty,
    path: &mut Vec<u32>,
    found: &mut Vec<ResolvedTypeAbbreviation>,
) {
    if let Some(alias) = spelled.alias {
        found.push(ResolvedTypeAbbreviation {
            alias,
            arguments: spelled.alias_args.iter().map(|&(ty, _)| ty).collect(),
            argument_path: path.as_slice().into(),
            marked_nullable: ty.is_nullable() && !spelled.alias_absorbs_nullability,
        });
    }
    for (index, (spelled, ty)) in (0..).zip(spelled.args.iter().zip(spelled_children(ty))) {
        path.push(index);
        collect(spelled, ty, path, found);
        path.pop();
    }
}
