use super::*;

#[test]
fn ids_are_unique_and_ordered_as_shown() {
    let mut ids: Vec<_> = SectionId::ALL.iter().map(|id| id.id()).collect();
    ids.sort_unstable();
    ids.dedup();
    assert_eq!(ids.len(), SectionId::ALL.len());
    assert!(SectionId::ALL.is_sorted());
}

#[test]
fn debug_text_holds_no_renamable_name() {
    let audio = AudioDevice {
        name: "Nam's headset".into(),
        direction: AudioDirection::Output,
        is_default: true,
        adapter_driver: Ok("driver".into()),
    };
    let paired = PairedDevice {
        name: "Nam's phone".into(),
    };
    let text = format!("{audio:?} {paired:?}");
    assert!(!text.contains("Nam"), "{text}");
}
