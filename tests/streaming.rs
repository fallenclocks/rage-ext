use rage_ext_host::streaming::{ResourceStreamLedger, StreamResourceKind::*};
use rage_ext_host::AnimDictStatus::{Loaded, Loading, Unloaded};

#[test]
fn same_hash_different_domains_and_independent_release() {
    let mut host = ResourceStreamLedger::new();
    assert!(host.request(Model, 12, Some("chair"), 10));
    assert!(host.request(AnimDict, 12, Some("sit"), 11));
    assert!(!host.request(AnimDict, 12, None, 12));
    host.set_status(Model, 12, Loaded);
    assert_eq!(host.status(AnimDict, 12), Loading);
    assert!(!host.release(AnimDict, 12));
    assert_eq!(
        host.release_taking_name(Model, 12),
        Some(Some("chair".into()))
    );
    assert!(!host.release(Model, 12));
    assert_eq!(host.refs(AnimDict, 12), 1);
    assert_eq!(
        host.release_taking_name(AnimDict, 12),
        Some(Some("sit".into()))
    );
    assert!(host.is_empty());
}

#[test]
fn observing_readiness_does_not_acquire_a_reference() {
    let mut host = ResourceStreamLedger::new();
    host.set_status(PtfxAsset, 4, Loaded);
    assert_eq!(host.refs(PtfxAsset, 4), 0);
    assert!(host.request(PtfxAsset, 4, None, 1));
    assert_eq!(host.status(PtfxAsset, 4), Loaded);
    assert_eq!(host.release_taking_name(PtfxAsset, 4), Some(None));
    assert_eq!(host.status(PtfxAsset, 4), Unloaded);
}
