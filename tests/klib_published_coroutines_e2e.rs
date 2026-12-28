//! PLATFORM-SPECIFIC: the published kotlinx-coroutines 1.11.0 Native KLIB, whose bodies the Native
//! consumer lowers itself. A program of its public API reaches bodies no small producer reaches:
//! each body, with every declaration it dispatches through, has to lower.

use crate::klib_legacy_atomicfu_types_e2e::Compilation;

/// `close()` leaves its `cause` default out: the unit reaches `SendChannel.close` through the
/// default forwarder of a bodyless interface member, and `Channel(...)`'s own class dispatches through
/// the same member.
const CHANNEL: &str = r#"import kotlinx.coroutines.channels.*

fun box(): String {
    val channel = Channel<Int>(Channel.UNLIMITED)
    channel.trySend(1)
    channel.trySend(2)
    if (!channel.close()) return "fail: not closed"
    return if (channel.tryReceive().getOrNull() == 1) "OK" else "fail: lost"
}

fun main() {
    print(box())
}
"#;

#[test]
fn a_channel_closed_without_its_cause_lowers_every_body_it_reaches() {
    let Some(compilation) = Compilation::against_coroutines(CHANNEL) else {
        return;
    };
    let compilation = compilation.with_platform_libraries();
    let backend = krusty_native::CraneliftBackend::new(compilation.target).verified();
    assert!(compilation
        .emit(&backend)
        .iter()
        .any(|(name, _)| name.ends_with(".o")));
}
