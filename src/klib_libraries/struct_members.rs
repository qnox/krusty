//! Native C struct members authenticated at the KLIB provider boundary.
//!
//! A cinterop archive declares a struct as a `CStructVar` class whose property accessors carry a
//! qualified `@CStruct.MemberAt(offset)` application. The provider joins that application and the
//! accessor once and publishes the offset with the selected callable identity. Neither common
//! lowering nor a backend searches annotations or accessor spellings.

use crate::libraries::CStructMember;
use crate::metadata::semantic::{AnnotationArgument, KotlinAccessorModifiers};
use crate::types::{type_name, AnnotationValue};

const MEMBER_AT: &str = "kotlinx/cinterop/internal/CStruct$MemberAt";
const ARRAY_MEMBER_AT: &str = "kotlinx/cinterop/internal/CStruct$ArrayMemberAt";

/// The member an accessor of a Native interop library's struct class reads or writes in place.
/// `None` for any accessor without that application.
pub(super) fn authenticate(
    native_interop_library: bool,
    accessor: &KotlinAccessorModifiers,
) -> Option<CStructMember> {
    if !native_interop_library {
        return None;
    }
    [(MEMBER_AT, false), (ARRAY_MEMBER_AT, true)]
        .into_iter()
        .find_map(|(name, array)| member_at(accessor, name, array))
}

fn member_at(accessor: &KotlinAccessorModifiers, name: &str, array: bool) -> Option<CStructMember> {
    let identity = type_name(name);
    let mut applications = accessor
        .annotation_applications
        .iter()
        .filter(|application| application.identity == identity);
    let application = applications
        .next()
        .filter(|_| applications.next().is_none())?;
    match application.arguments.as_slice() {
        [(parameter, AnnotationArgument::Value(AnnotationValue::Long(offset)))]
            if parameter == "offset" =>
        {
            let offset = u64::try_from(*offset).ok()?;
            Some(if array {
                CStructMember::array(offset)
            } else {
                CStructMember::new(offset)
            })
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::metadata::semantic::{AnnotationApplication, KotlinModality};
    use crate::types::Visibility;

    fn accessor(applications: Vec<AnnotationApplication>) -> KotlinAccessorModifiers {
        KotlinAccessorModifiers {
            annotations: applications
                .iter()
                .map(|application| application.identity)
                .collect(),
            annotation_applications: applications,
            ..KotlinAccessorModifiers::default_for(Visibility::Public, KotlinModality::Final)
        }
    }

    fn member_at(offset: AnnotationArgument) -> AnnotationApplication {
        AnnotationApplication {
            identity: type_name(MEMBER_AT),
            arguments: vec![("offset".to_owned(), offset)],
        }
    }

    #[test]
    fn an_interop_accessor_with_one_member_at_offset_publishes_that_member() {
        let exact = accessor(vec![member_at(AnnotationArgument::Value(
            AnnotationValue::Long(12),
        ))]);
        assert_eq!(authenticate(true, &exact), Some(CStructMember::new(12)));
    }

    #[test]
    fn an_accessor_outside_an_interop_library_or_without_the_exact_application_publishes_nothing() {
        let exact = accessor(vec![member_at(AnnotationArgument::Value(
            AnnotationValue::Long(12),
        ))]);
        assert_eq!(authenticate(false, &exact), None);
        assert_eq!(authenticate(true, &accessor(Vec::new())), None);
        // Another application of the same shape.
        let other = AnnotationApplication {
            identity: type_name("example/MemberAt"),
            arguments: vec![(
                "offset".to_owned(),
                AnnotationArgument::Value(AnnotationValue::Long(12)),
            )],
        };
        assert_eq!(authenticate(true, &accessor(vec![other])), None);
        // A malformed offset, a negative one, and a duplicated application.
        let int = member_at(AnnotationArgument::Value(AnnotationValue::Int(12)));
        assert_eq!(authenticate(true, &accessor(vec![int])), None);
        let negative = member_at(AnnotationArgument::Value(AnnotationValue::Long(-4)));
        assert_eq!(authenticate(true, &accessor(vec![negative])), None);
        let twice = member_at(AnnotationArgument::Value(AnnotationValue::Long(4)));
        assert_eq!(
            authenticate(true, &accessor(vec![twice.clone(), twice])),
            None
        );
    }

    #[test]
    fn an_interop_accessor_with_an_array_member_at_offset_publishes_an_in_place_array() {
        let array = AnnotationApplication {
            identity: type_name(ARRAY_MEMBER_AT),
            arguments: vec![(
                "offset".to_owned(),
                AnnotationArgument::Value(AnnotationValue::Long(20)),
            )],
        };
        let member = authenticate(true, &accessor(vec![array])).expect("an array member");
        assert_eq!((member.offset(), member.is_array()), (20, true));
    }
}
