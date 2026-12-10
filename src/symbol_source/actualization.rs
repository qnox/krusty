use crate::types::TypeName;

/// Resolve an expect classifier or a classifier nested inside its actual typealias target.
/// The provider supplies the resolved alias identity for the view its caller is using.
pub(crate) fn realized_classifier(
    classifier: TypeName,
    actualized: &impl Fn(TypeName) -> Option<TypeName>,
) -> Option<TypeName> {
    if let Some(target) = actualized(classifier) {
        return Some(target);
    }
    let target = realized_classifier(classifier.nested_owner()?, actualized)?;
    Some(crate::types::type_name_nested_child(
        target,
        classifier.nested_segment_ref(),
    ))
}
