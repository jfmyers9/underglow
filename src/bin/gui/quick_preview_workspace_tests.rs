//! Actual branded workspace, with no native windows or producer workers.
use super::*;
use crate::tests::controller_fixture;
use crate::workspace_test_ui::{DEFAULT_SIZE, Frame, Harness, MINIMUM_SIZE, WIDE_SIZE};

fn app() -> (
    crate::Controller,
    std::sync::mpsc::Receiver<crate::Action>,
    SetupDocument,
) {
    let (mut app, incoming) = controller_fixture();
    app.status = Some(
        serde_json::from_value(serde_json::json!({
            "schema_version":1,"state":"paused","enabled":false,"mode":"matrix",
            "brightness":255,"palette":"terminal","fps":30,"retry_attempt":0
        }))
        .unwrap(),
    );
    let doc = crate::activity_setup::setup("quick-ui".into(), "Quick UI".into()).unwrap();
    app.setup_editor
        .set_capabilities(crate::session_capabilities::capabilities());
    app.setup_editor.load(Some(doc.clone()));
    (app, incoming, doc)
}

fn canvas(frame: &Frame) -> egui::Rect {
    frame
        .texts()
        .into_iter()
        .find(|text| text.text == "Keyboard interaction")
        .unwrap()
        .clip
}

fn visible(frame: &Frame, label: &str) -> egui::Rect {
    let region = canvas(frame);
    let matches: Vec<_> = frame
        .texts()
        .into_iter()
        .filter(|text| {
            text.text == label && region.contains_rect(text.rect) && text.fully_visible()
        })
        .collect();
    assert_eq!(
        matches.len(),
        1,
        "one visible {label} in the real clipped canvas"
    );
    assert!(
        !frame.output.shapes.iter().any(|shape| {
            if let egui::Shape::Text(text) = &shape.shape {
                text.galley.text() == label && region.contains(text.pos) && text.galley.elided
            } else {
                false
            }
        }),
        "ordinary preview controls must not truncate: {label}"
    );
    matches[0].rect
}

fn choose_test(harness: &mut Harness, app: &mut crate::Controller, label: &str) -> Frame {
    let frame = harness.settle(|ctx| app.show_lighting(ctx));
    let picker = frame
        .texts()
        .into_iter()
        .find(|text| {
            text.fully_visible()
                && canvas(&frame).contains_rect(text.rect)
                && (text.text == "Simulate activity…" || text.text.starts_with("Simulating:"))
        })
        .expect("one pinned test picker");
    harness.click_at(picker.rect.center(), |ctx| app.show_lighting(ctx));
    harness.click(label, None, |ctx| app.show_lighting(ctx))
}

#[test]
fn mounted_pi_quick_tests_are_reachable_read_only_and_keep_a_readable_stable_canvas() {
    for size in [DEFAULT_SIZE, MINIMUM_SIZE, WIDE_SIZE] {
        let (mut app, incoming, doc) = app();
        let mut harness = Harness::new(size);
        let frame = harness.settle(|ctx| app.show_lighting(ctx));
        let region = canvas(&frame);
        let key = visible(&frame, "F1");
        for label in ["Save", "Resume lighting"] {
            assert!(
                frame
                    .texts()
                    .iter()
                    .any(|text| text.text == label && text.fully_visible()),
                "primary {label} remains reachable at {size:?}"
            );
        }
        if size == MINIMUM_SIZE {
            let title = visible(&frame, "Keyboard interaction");
            let mode = visible(&frame, "View");
            assert!(
                title.top() < mode.bottom() && mode.top() < title.bottom(),
                "compact title and modes share one row rather than shrinking the keyboard"
            );
        }
        for label in [
            "Follow real activity",
            "Simulate activity…",
            "Preview only",
            "More…",
        ] {
            visible(&frame, label);
        }
        assert!(
            !frame
                .texts()
                .iter()
                .any(|t| ["Idle", "Working", "Finished"].contains(&t.text.as_str())),
            "common choices are deliberately disclosed, not another toolbar wall"
        );
        for (label, variant, state) in [
            ("Finished", Some("finished"), None),
            ("Idle", None, Some("idle")),
            ("Working", Some("working"), Some("working")),
        ] {
            let started = choose_test(&mut harness, &mut app, label);
            visible(&started, "Pause simulation");
            visible(&started, "More…");
            let frame = harness.settle(|ctx| app.show_lighting(ctx));
            assert!(app.setup_editor.preview.quick_active());
            assert_eq!(
                visible(&frame, "F1"),
                key,
                "testing cannot move the keyboard"
            );
            visible(&frame, "→");
            visible(&frame, "Pause simulation");
            visible(&frame, "Follow real activity");
            visible(&frame, &format!("Simulating: {label}"));
            visible(&frame, "Preview only");
            let inspector = frame
                .texts()
                .into_iter()
                .find(|text| text.text == "Layer actions")
                .unwrap();
            assert!(inspector.fully_visible());
            assert!(
                inspector.clip.height() >= 120.0,
                "testing must leave a usable inspector"
            );
            let face = frame
                .output
                .shapes
                .iter()
                .find_map(|shape| match &shape.shape {
                    egui::Shape::Rect(rect)
                        if rect.fill != egui::Color32::TRANSPARENT
                            && rect.stroke.width == 0.0
                            && rect.rect.contains(key.center())
                            && (rect.rect.width() - rect.rect.height()).abs() < 0.01 =>
                    {
                        Some(rect.rect)
                    }
                    _ => None,
                })
                .expect("RGB face under the key legend");
            let minimum_face = 18.0;
            assert!(
                face.width() >= minimum_face && region.contains_rect(face),
                "readable RGB faces at {size:?}: face={face:?}, canvas={region:?}"
            );
            if size == MINIMUM_SIZE {
                assert!(
                    inspector.clip.height() >= 175.0,
                    "compact chrome savings must also leave room for the inspector: {:?}",
                    inspector.clip
                );
            }
            let appearance = app
                .setup_editor
                .preview
                .runtime()
                .unwrap()
                .selected_appearance(&doc.layers[1].id)
                .unwrap();
            assert_eq!(appearance.variant_id, variant);
            let (facts, events) = app.setup_editor.preview.evaluation_facts();
            if let Some(state) = state {
                assert_eq!(facts.states[0].state, state);
                assert!(
                    events.events.is_empty(),
                    "state choices discard outgoing quick transients"
                );
            } else {
                assert!(facts.states.is_empty());
                assert_eq!(events.events[0].event, "finished");
            }
            assert_eq!(app.setup_editor.draft.as_ref(), Some(&doc));
            assert_eq!(app.setup_editor.applied.as_ref(), Some(&doc));
            assert!(!app.setup_editor.dirty);
            assert!(!app.status.as_ref().unwrap().enabled);
            assert!(app.setup_editor.preview.sample().is_none());
            assert!(
                incoming.try_recv().is_err(),
                "quick tests have no engine/source/hardware intents"
            );
        }
        harness.click("Pause simulation", Some(region), |ctx| {
            app.show_lighting(ctx)
        });
        let frozen = app.setup_editor.preview.frame().clone();
        for _ in 0..5 {
            harness.run(vec![], |ctx| app.show_lighting(ctx));
        }
        assert_eq!(app.setup_editor.preview.frame(), &frozen);
        let frame = harness.settle(|ctx| app.show_lighting(ctx));
        visible(&frame, "Play simulation");
        visible(&frame, "Simulating: Working");
        harness.click("Follow real activity", Some(region), |ctx| {
            app.show_lighting(ctx)
        });
        assert!(!app.setup_editor.preview.quick_active());
        assert!(app.setup_editor.preview.mode == Mode::Live);
        assert!(
            app.setup_editor
                .preview
                .evaluation_facts()
                .1
                .events
                .is_empty()
        );
        assert!(incoming.try_recv().is_err());
    }
}

#[test]
fn inspect_click_reveals_the_canonical_report_before_advanced_controls() {
    for size in [DEFAULT_SIZE, MINIMUM_SIZE] {
        let (mut app, incoming, doc) = app();
        let mut harness = Harness::new(size);
        let frame = harness.settle(|ctx| app.show_lighting(ctx));
        let region = canvas(&frame);
        choose_test(&mut harness, &mut app, "Working");
        harness.click("Inspect key", Some(region), |ctx| app.show_lighting(ctx));
        let frame = harness.settle(|ctx| app.show_lighting(ctx));
        harness.click_at(visible(&frame, "F1").center(), |ctx| app.show_lighting(ctx));
        let frame = harness.settle(|ctx| app.show_lighting(ctx));
        let texts = frame.texts();
        let explanation = texts
            .iter()
            .find(|text| text.text.starts_with("Why F1?"))
            .expect("click opens the report without finding a secondary tool");
        assert!(explanation.fully_visible());
        if let Some(advanced) = texts
            .iter()
            .find(|text| text.text == "Composition preview:")
        {
            assert!(explanation.rect.top() < advanced.rect.top());
        }
        let coord = underglow::key_targets::canonical_coord("F1").unwrap();
        let report = crate::setup_explanation::report(&app.setup_editor.preview, coord).unwrap();
        assert_eq!(
            report.color,
            app.setup_editor
                .preview
                .coverage()
                .unwrap()
                .frame
                .get_coord(coord)
        );
        assert_eq!(app.setup_editor.draft.as_ref(), Some(&doc));
        assert!(!app.setup_editor.dirty);
        assert!(incoming.try_recv().is_err());
    }
}

#[test]
fn many_custom_choices_use_a_contextual_picker_instead_of_a_toolbar_wall() {
    let (mut app, incoming, mut doc) = app();
    let mut descriptor = crate::session_capabilities::pi_descriptor();
    descriptor.source = "custom".into();
    descriptor.display_name = "Custom".into();
    descriptor.states = (0..6)
        .map(|index| underglow::source_capabilities::FactDescriptor {
            id: format!("state-{index}"),
            label: format!("State {index}"),
        })
        .collect();
    descriptor.events.clear();
    let mut registry = CapabilityRegistry::new();
    registry.insert(descriptor).unwrap();
    doc.layers[1].activation = Activation::WhileState {
        source: "custom".into(),
        instance: Some("exact".into()),
        state: None,
    };
    doc.layers[1].variants.clear();
    app.setup_editor.load(Some(doc.clone()));
    app.setup_editor.set_capabilities(registry);
    let mut harness = Harness::new(MINIMUM_SIZE);
    let frame = harness.settle(|ctx| app.show_lighting(ctx));
    let region = canvas(&frame);
    visible(&frame, "Simulate activity…");
    assert!(
        !frame
            .texts()
            .iter()
            .any(|text| text.text == "State 5" && region.contains_rect(text.rect))
    );
    choose_test(&mut harness, &mut app, "State 3");
    let facts = app.setup_editor.preview.evaluation_facts().0;
    assert_eq!(facts.states[0].identity.source, "custom");
    assert_eq!(facts.states[0].identity.instance, "exact");
    assert_eq!(facts.states[0].state, "state-3");
    assert_eq!(app.setup_editor.draft.as_ref(), Some(&doc));
    assert!(incoming.try_recv().is_err());
}

#[test]
fn three_long_quick_labels_use_measured_picker_budget_in_compact_workspace() {
    let (mut app, incoming, mut doc) = app();
    let mut descriptor = crate::session_capabilities::pi_descriptor();
    descriptor.source = "custom".into();
    descriptor.display_name = "Custom".into();
    descriptor.states = (0..3)
        .map(|index| underglow::source_capabilities::FactDescriptor {
            id: format!("state-{index}"),
            label: format!("WWWWWWWWWWWWWWW{index}"),
        })
        .collect();
    descriptor.events.clear();
    let mut registry = CapabilityRegistry::new();
    registry.insert(descriptor).unwrap();
    doc.layers[1].activation = Activation::WhileState {
        source: "custom".into(),
        instance: Some("exact".into()),
        state: None,
    };
    doc.layers[1].variants.clear();
    app.setup_editor.load(Some(doc.clone()));
    app.setup_editor.set_capabilities(registry);
    let mut harness = Harness::new(MINIMUM_SIZE);
    let frame = harness.settle(|ctx| app.show_lighting(ctx));
    let region = canvas(&frame);
    for label in [
        "Follow real activity",
        "Simulate activity…",
        "Preview only",
        "More…",
    ] {
        visible(&frame, label);
    }
    assert!(
        !frame
            .texts()
            .iter()
            .any(|text| text.text == "WWWWWWWWWWWWWWW2" && region.contains_rect(text.rect)),
        "three nominally short labels must not overflow the actual font budget"
    );
    choose_test(&mut harness, &mut app, "WWWWWWWWWWWWWWW0");
    let frame = harness.settle(|ctx| app.show_lighting(ctx));
    visible(&frame, "Pause simulation");
    let facts = app.setup_editor.preview.evaluation_facts().0;
    assert_eq!(facts.states[0].state, "state-0");
    assert_eq!(facts.states[0].identity.instance, "exact");
    assert_eq!(app.setup_editor.draft.as_ref(), Some(&doc));
    assert!(incoming.try_recv().is_err());
}

#[test]
fn opening_simulation_choices_does_not_change_mode_or_invent_activity() {
    for size in [DEFAULT_SIZE, MINIMUM_SIZE, WIDE_SIZE] {
        let (mut app, incoming, doc) = app();
        let mut harness = Harness::new(size);
        let frame = harness.settle(|ctx| app.show_lighting(ctx));
        harness.click("Simulate activity…", Some(canvas(&frame)), |ctx| {
            app.show_lighting(ctx)
        });
        let frame = harness.settle(|ctx| app.show_lighting(ctx));
        visible(&frame, "Follow real activity");
        visible(&frame, "More…");
        assert!(!app.setup_editor.preview.quick_active());
        assert!(app.setup_editor.preview.mode == Mode::Live);
        let (facts, events) = app.setup_editor.preview.evaluation_facts();
        assert!(facts.states.is_empty());
        assert!(events.events.is_empty());
        assert!(app.setup_editor.preview.sample().is_none());
        assert_eq!(app.setup_editor.draft.as_ref(), Some(&doc));
        assert!(!app.setup_editor.dirty);
        assert!(!app.status.as_ref().unwrap().enabled);
        assert!(incoming.try_recv().is_err());
    }
}
#[test]
fn advanced_preview_is_disclosed_without_changing_a_paused_simulation() {
    for size in [DEFAULT_SIZE, MINIMUM_SIZE, WIDE_SIZE] {
        let (mut app, incoming, doc) = app();
        let mut harness = Harness::new(size);
        let first = harness.settle(|ctx| app.show_lighting(ctx));
        let region = canvas(&first);
        assert!(!first.texts().iter().any(|text| matches!(
            text.text.as_str(),
            "Advanced preview…" | "Composition preview:"
        )));
        choose_test(&mut harness, &mut app, "Working");
        harness.click("Pause simulation", Some(region), |ctx| {
            app.show_lighting(ctx)
        });
        let paused = harness.settle(|ctx| app.show_lighting(ctx));
        let frozen = app.setup_editor.preview.frame().clone();
        let clock = app.setup_editor.preview.evaluation_now();
        let keyboard = visible(&paused, "F1");
        harness.click("More…", Some(region), |ctx| app.show_lighting(ctx));
        let menu = harness.settle(|ctx| app.show_lighting(ctx));
        assert!(
            !menu
                .texts()
                .iter()
                .any(|text| text.text == "Close advanced preview")
        );
        assert_eq!(app.setup_editor.preview.frame(), &frozen);
        harness.click("Advanced preview…", None, |ctx| app.show_lighting(ctx));
        let tools = harness.settle(|ctx| app.show_lighting(ctx));
        assert!(
            tools
                .texts()
                .iter()
                .any(|text| text.text == "Composition preview:" && text.fully_visible())
        );
        harness.click("Close advanced preview", None, |ctx| app.show_lighting(ctx));
        let closed = harness.settle(|ctx| app.show_lighting(ctx));
        assert!(
            !closed
                .texts()
                .iter()
                .any(|text| text.text == "Close advanced preview")
        );
        visible(&closed, "Simulating: Working");
        visible(&closed, "Play simulation");
        assert_eq!(visible(&closed, "F1"), keyboard);
        assert_eq!(app.setup_editor.preview.frame(), &frozen);
        assert_eq!(app.setup_editor.preview.evaluation_now(), clock);
        assert_eq!(app.setup_editor.draft.as_ref(), Some(&doc));
        assert_eq!(app.setup_editor.applied.as_ref(), Some(&doc));
        assert!(app.setup_editor.preview.sample().is_none());
        assert!(incoming.try_recv().is_err());
        harness.click("Follow real activity", Some(region), |ctx| {
            app.show_lighting(ctx)
        });
        assert!(app.setup_editor.preview.mode == Mode::Live);
        assert!(!app.setup_editor.preview.quick_active());
        assert!(incoming.try_recv().is_err());
    }
}
