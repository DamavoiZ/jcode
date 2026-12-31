use super::*;

fn markdown_panel() -> Value {
    json!({"focused_page_id":"notes","pages":[{"id":"notes","title":"Notes",
        "file_path":"/notes.md","format":"markdown","source":"managed",
        "content":"# Notes\n```mermaid\ngraph LR; A-->B\n```","updated_at_ms":42}]})
}

#[test]
fn pdf_panels_opt_in_and_survive_native_api_attach_reconnect_and_live_updates() {
    let snapshot = json!({"focus_revision":123,"focused_page_id":"report","pages":[{
        "id":"report","title":"Report","file_path":"/report.pdf","format":"pdf",
        "source":"linked_file","content":"PDF document fallback","updated_at_ms":42,
        "pdf_data":"JVBERi0xLjQKJSVFT0Y="
    }]});
    for action in ["create_session", "attach_session"] {
        let mut state = BridgeState::default();
        let actions = state.api_request_to_legacy(&json!({
            "req":action,"id":71,"session_id":"recover","working_dir":"/workspace"
        }));
        assert!(actions.iter().any(|action| matches!(action,
            Outbound::Legacy(request) if request["type"] == "subscribe"
                && request["supports_pdf_panels"] == true
        )));
    }
    let mut state = BridgeState::default();
    for _ in 0..2 {
        let (mut history, reply) =
            attachment_recovery_tests::recovery_attach(&mut state, Some("recover"));
        history["side_panel"] = snapshot.clone();
        state.legacy_event_to_api(&reply);
        assert_panel(
            &state.legacy_event_to_api(&history),
            "recover",
            snapshot.clone(),
        );
        assert_panel(
            &state.legacy_event_to_api(&json!({
                "type":"side_panel_state","snapshot":snapshot
            })),
            "recover",
            snapshot.clone(),
        );
    }
}

fn assert_panel(frames: &[ServerFrame], session: &str, snapshot: Value) {
    let panels: Vec<_> = frames
        .iter()
        .filter(|f| matches!(f.event, ApiEvent::SidePanelState { .. }))
        .collect();
    assert_eq!(panels.len(), 1);
    assert_eq!(
        panels[0],
        &ServerFrame::event(ApiEvent::SidePanelState {
            session_id: session.into(),
            snapshot: serde_json::from_value(snapshot).unwrap(),
        })
    );
}

#[test]
fn side_panel_live_updates_preserve_content_focus_and_session_routing() {
    let mut state = state_with_session();
    for snapshot in [markdown_panel(), json!({})] {
        assert_panel(
            &state.legacy_event_to_api(&json!({"type":"side_panel_state", "snapshot":snapshot})),
            "s1",
            snapshot,
        );
    }
    assert_panel(
        &state.legacy_event_to_api(
            &json!({"type":"side_panel_state", "session_id":"other", "snapshot":markdown_panel()}),
        ),
        "other",
        markdown_panel(),
    );
    assert_eq!(state.session_id.as_deref(), Some("s1"));
    for snapshot in [Value::Null, json!({"pages":"broken"})] {
        assert!(
            state
                .legacy_event_to_api(&json!({"type":"side_panel_state","snapshot":snapshot}))
                .is_empty()
        );
    }
    assert!(
        BridgeState::default()
            .legacy_event_to_api(&json!({"type":"side_panel_state", "snapshot":markdown_panel()}))
            .is_empty()
    );
}

#[test]
fn side_panel_attach_and_reconnect_hydrate_in_either_order_and_clear_empty() {
    for history_first in [false, true] {
        for target in [None, Some("recover")] {
            let mut state = BridgeState::default();
            for snapshot in [Some(markdown_panel()), None] {
                let (mut history, state_reply) =
                    attachment_recovery_tests::recovery_attach(&mut state, target);
                if let Some(snapshot) = &snapshot {
                    history["side_panel"] = snapshot.clone();
                }
                if !history_first {
                    state.legacy_event_to_api(&state_reply);
                }
                assert_panel(
                    &state.legacy_event_to_api(&history),
                    "recover",
                    snapshot.unwrap_or(json!({})),
                );
                if history_first {
                    state.legacy_event_to_api(&state_reply);
                }
                assert!(state.legacy_event_to_api(&history).is_empty());
            }
        }
    }
}

#[test]
fn side_panel_state_hydration_requires_correlated_attachment() {
    let mut state = BridgeState::default();
    let (_, mut reply) = attachment_recovery_tests::recovery_attach(&mut state, Some("recover"));
    reply["side_panel"] = markdown_panel();
    let mut wrong = reply.clone();
    wrong["session_id"] = json!("other");
    assert!(state.legacy_event_to_api(&wrong).is_empty());
    wrong = reply.clone();
    wrong["id"] = json!(u64::MAX);
    assert!(state.legacy_event_to_api(&wrong).is_empty());
    assert_panel(
        &state.legacy_event_to_api(&reply),
        "recover",
        markdown_panel(),
    );
}

#[test]
fn side_panel_history_refresh_hydrates_but_catalog_does_not_clear_panel() {
    let mut state = state_with_session();
    let actions =
        state.api_request_to_legacy(&json!({"req":"get_history", "id":12, "session_id":"s1"}));
    let Outbound::Legacy(request) = &actions[0] else {
        panic!("history request")
    };
    assert_panel(&state.legacy_event_to_api(&json!({"type":"history", "id":request["id"], "session_id":"s1", "messages":[], "side_panel":markdown_panel()})), "s1", markdown_panel());
    let (_, _) = attachment_recovery_tests::recovery_attach(&mut state, Some("recover"));
    let id = state.pending_model_probe.unwrap();
    let frames =
        state.legacy_event_to_api(&json!({"type":"history", "id":id, "session_id":"recover"}));
    assert!(
        !frames
            .iter()
            .any(|f| matches!(f.event, ApiEvent::SidePanelState { .. }))
    );
}
