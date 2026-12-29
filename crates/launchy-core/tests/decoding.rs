use launchy_core::*;

#[test]
fn duplicate_suppressions_are_not_silently_collapsed() {
    let mut p = Profile::new("Studio").unwrap();
    let source = p
        .add(
            Direction::Launch,
            Action::StartApp {
                path: r"C:\Studio\Live.exe".into(),
                wait: Wait::None,
                if_running: IfRunning::Skip,
            },
        )
        .unwrap();
    p.remove(Direction::Shutdown, p.shutdown[0].id).unwrap();
    let mut json = serde_json::to_value(p).unwrap();
    json["suppressed"] = serde_json::json!([source, source]);
    assert!(serde_json::from_value::<Profile>(json).is_err());
}
