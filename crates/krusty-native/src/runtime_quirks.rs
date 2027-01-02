//! Encode the reference profile for the Native runtime ABI.

use krusty::kotlin_version::{KotlinVersion, Quirk, ReferenceProfile};

/// The bits passed to `kt_runtime_library_quirks`, as numbered in `krusty_rt.h`.
pub fn library_quirks(profile: ReferenceProfile) -> i64 {
    let optional = [
        (Quirk::StringCompareToAnswersOnlyTheSign, 1),
        (Quirk::StringBuilderReversedRangeIsIllegalArgument, 2),
        (Quirk::FunctionReferenceEqualityAsksItsReceiver, 4),
        (
            Quirk::NativeEncodesALoneSurrogateAsTheReplacementCharacter,
            16,
        ),
        (Quirk::ArrayListAddAllAsksItsArgumentsSize, 32),
        (Quirk::NativeListKeepsBoxedInts, 64),
    ];
    let ranges = i64::from(profile.at_least(KotlinVersion::V2_5_0)) * 8;
    optional
        .into_iter()
        .filter(|(quirk, _)| profile.has(*quirk))
        .fold(ranges, |bits, (_, bit)| bits | bit)
}
