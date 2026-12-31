use super::*;

#[test]
fn clearing_a_draft_with_esc_leaves_undo_slots_but_allows_manual_review() {
    isolated(async {
        let mut app = fixture();
        app.input = "newer [image 1]".into();
        app.pending_images = image("newer");
        app.hold_hosted_input("old [image 1]".into(), image("old"));
        crate::tui::app::input::clear_input_for_escape(&mut app);
        app.toggle_input_stash();
        assert_eq!(app.input, "old [image 2]");
        assert_eq!(app.pending_images[1].1, "old");
        assert_eq!(app.detached_images[&0].1, "newer");
        no_resend(&app);
    });
}

#[test]
fn disconnect_and_idle_history_do_not_replay_any_dispatched_shape() {
    isolated(async {
        for (system, retry, hidden_only) in [
            (false, false, false),
            (false, true, false),
            (true, false, false),
            (true, true, true),
        ] {
            let mut app = fixture();
            app.toggle_input_stash();
            let mut first = RemoteConnection::dummy();
            first.mark_history_loaded();
            first.set_session_id(SID.into());
            let mut sent = BufReader::new(first.take_dummy_peer().unwrap()).lines();
            let text = if hidden_only { "" } else { "earlier [image 1]" };
            let images = if hidden_only {
                vec![]
            } else {
                image("earlier")
            };
            let id = remote::begin_remote_send(
                &mut app,
                &mut first,
                text.into(),
                images,
                system,
                Some("hidden delivery token".into()),
                retry,
                0,
            )
            .await
            .unwrap();
            let line = tokio::time::timeout(Duration::from_secs(2), sent.next_line())
                .await
                .unwrap()
                .unwrap()
                .unwrap();
            assert!(
                matches!(serde_json::from_str::<Request>(&line).unwrap(), Request::Message { id: sent, content, .. } if sent == id && content == text)
            );
            app.input = "newer [image 1]".into();
            app.pending_images = image("newer");
            app.cursor_pos = 2;
            // A stale deadline must not override ownership of a live request.
            if retry {
                app.rate_limit_reset = Some(Instant::now());
            }
            remote::handle_disconnect(&mut app, &mut RemoteRunState::default(), None);
            no_resend(&app);
            let mut fresh = RemoteConnection::dummy();
            fresh.set_session_id(SID.into());
            let mut lines = BufReader::new(fresh.take_dummy_peer().unwrap()).lines();
            handle_server_event(&mut app, history(), &mut fresh);
            assert!(fresh.has_loaded_history());
            remote::process_remote_followups(&mut app, &mut fresh).await;
            assert!(!remote::dispatch_due_remote_retry(&mut app, &mut fresh).await);
            assert_eq!(app.input, "newer [image 1]");
            assert_eq!(app.cursor_pos, 2);
            assert_eq!(app.pending_images, image("newer"));
            assert_eq!(app.has_hosted_draft(), !hidden_only);
            assert!(!app.recall_hosted_draft());
            app.input.clear();
            app.pending_images.clear();
            app.remote_session_id = Some(OTHER.into());
            assert!(!app.recall_hosted_draft());
            app.remote_session_id = Some(SID.into());
            if !hidden_only {
                let recall = KeyEvent::new(KeyCode::Char('s'), KeyModifiers::CONTROL);
                handle_remote_key_event(&mut app, recall, &mut fresh)
                    .await
                    .unwrap();
                assert_eq!(app.input, text);
                assert_eq!(app.pending_images, image("earlier"));
                assert!(!app.has_hosted_draft());
                app.input.clear();
                app.pending_images.clear();
            }
            app.toggle_input_stash();
            assert_eq!(
                app.input, "unsubmitted draft",
                "the original Ctrl+S stash is separate"
            );
            no_resend(&app);
            assert!(
                tokio::time::timeout(Duration::from_millis(25), lines.next_line())
                    .await
                    .is_err()
            );
        }
    });
}

#[test]
fn simultaneous_hosted_reload_only_consumes_one_copy_of_a_draft() {
    isolated(async {
        let mut app = fixture();
        app.hold_hosted_input("held".into(), image(&"x".repeat(256 * 1024)));
        app.save_input_for_reload(SID);
        let gate = std::sync::Barrier::new(2);
        let take = || {
            gate.wait();
            App::restore_input_for_reload(SID)
                .and_then(|input| input.hosted_drafts)
                .map_or(0, |drafts| drafts.len())
        };
        let taken = std::thread::scope(|scope| {
            let other = scope.spawn(take);
            take() + other.join().unwrap()
        });
        assert_eq!(taken, 1);
        assert!(App::restore_input_for_reload(SID).is_none());
    });
}

#[test]
fn saved_held_inputs_are_not_startup_prompts_or_part_of_the_unsent_queue() {
    isolated(async {
        for (system, retry) in [(false, false), (true, false), (true, true)] {
            let mut app = fixture();
            app.rate_limit_pending_message = Some(pending(system, retry));
            app.current_message_id = Some(7);
            app.pending_images = image("newer");
            for (id, label) in [(21, "acknowledged"), (22, "unacknowledged")] {
                app.track_pending_soft_interrupt_with_images(
                    id,
                    "same [image 1]".into(),
                    image(label),
                );
            }
            assert!(app.acknowledge_pending_soft_interrupt(21));
            app.interleave_message = Some("local [image 1]".into());
            app.interleave_images = image("local");
            app.queued_messages = vec!["waiting [image 1]".into()];
            app.queued_images = image("waiting");
            app.save_input_for_reload(SID);
            let file = crate::storage::jcode_dir()
                .unwrap()
                .join(format!("client-input-{SID}"));
            let saved = std::fs::read_to_string(&file).unwrap();
            assert!(!saved.contains("hidden delivery token"));
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                assert_eq!(
                    std::fs::metadata(&file).unwrap().permissions().mode() & 0o077,
                    0
                );
            }
            let mut restored = fixture();
            restored.apply_restored_reload_input(App::restore_input_for_reload(SID).unwrap());
            assert!(!file.exists());
            assert_eq!(restored.input, "unsubmitted draft");
            assert_eq!(restored.cursor_pos, 3);
            assert_eq!(restored.pending_images, image("newer"));
            assert_eq!(
                restored.queued_messages,
                ["local [image 1]", "waiting [image 2]"]
            );
            assert_eq!(
                restored.queued_images,
                [image("local"), image("waiting")].concat()
            );
            restored.queued_messages.clear();
            restored.queued_images.clear();
            no_resend(&restored);
            restored.input.clear();
            restored.pending_images.clear();
            // A second reload after the original request slot was cleared
            // must preserve the manual copies exactly once, not resurrect it.
            restored.save_input_for_reload(SID);
            let mut again = fixture();
            again.apply_restored_reload_input(App::restore_input_for_reload(SID).unwrap());
            for (text, label) in [
                ("earlier [image 1]", "earlier"),
                ("same [image 1]", "acknowledged"),
                ("same [image 1]", "unacknowledged"),
            ] {
                assert!(again.recall_hosted_draft());
                assert_eq!(again.input, text);
                assert_eq!(again.pending_images, image(label));
                again.input.clear();
                again.pending_images.clear();
            }
            assert!(!again.recall_hosted_draft());
            no_resend(&again);
        }
    });
}

#[test]
fn legacy_hosted_reload_is_not_a_fresh_headed_submit() {
    isolated(async {
        let mut app = fixture();
        app.remote_provider_name = None;
        app.session.provider_key = Some("serverless".into());
        let file = crate::storage::jcode_dir()
            .unwrap()
            .join(format!("client-input-{SID}"));
        std::fs::write(file, json!({
            "input":"old prompt", "submit_on_restore":true, "rate_limit_reset_in_ms":0,
            "queued_messages":["possibly already sent"], "hidden_queued_system_messages":["old reminder"],
            "pending_soft_interrupt_resend":["interleave"]
        }).to_string()).unwrap();
        app.apply_restored_reload_input(App::restore_input_for_reload(SID).unwrap());
        assert_eq!(app.input, "old prompt");
        no_resend(&app);
        app.remote_provider_name = Some("serverless".into());
        app.input.clear();
        assert!(app.recall_hosted_draft());
        assert_eq!(app.input, "interleave\n\npossibly already sent");
        App::save_startup_submission_for_session(SID, "fresh".into(), vec![]);
        app.apply_restored_reload_input(App::restore_input_for_reload(SID).unwrap());
        assert!(app.submit_input_on_startup);
        assert_eq!(app.input, "fresh");
    });
}

#[test]
fn failed_writes_and_stall_cancel_never_requeue_a_hosted_attempt() {
    isolated(async {
        let mut failed = RemoteConnection::dummy();
        failed.mark_history_loaded();
        drop(failed.take_dummy_peer());
        for (tick, hidden_only) in [(false, false), (true, false), (true, true)] {
            let mut queued = fixture();
            if !hidden_only {
                queued.queued_messages.push("earlier [image 1]".into());
                queued.queued_images = image("earlier");
            }
            queued
                .hidden_queued_system_messages
                .push("hidden delivery token".into());
            if tick {
                remote::handle_tick(&mut queued, &mut failed).await;
            } else {
                remote::process_remote_followups(&mut queued, &mut failed).await;
            }
            no_resend(&queued);
            assert_eq!(queued.has_hosted_draft(), !hidden_only);
        }
        let mut timer = fixture();
        timer.rate_limit_pending_message = Some(pending(false, true));
        timer.rate_limit_reset = Some(Instant::now());
        assert!(remote::dispatch_due_remote_retry(&mut timer, &mut failed).await);
        no_resend(&timer);
        assert!(timer.has_hosted_draft());
        let mut stalled = fixture();
        stalled.is_processing = true;
        stalled.current_message_id = Some(15);
        stalled.last_stream_activity =
            Some(Instant::now() - remote::stall_timeout() - Duration::from_secs(2));
        stalled.rate_limit_pending_message = Some(pending(true, false));
        remote::detect_and_cancel_stall(&mut stalled, &mut RemoteConnection::dummy()).await;
        no_resend(&stalled);
        assert!(stalled.has_hosted_draft());
        assert!(!stalled.is_processing);
    });
}

#[test]
fn hosted_interleave_daemon_ack_does_not_prove_gateway_injection() {
    isolated(async {
        let mut app = fixture();
        app.track_pending_soft_interrupt_with_images(3, "review [image 1]".into(), image("3"));
        assert!(app.acknowledge_pending_soft_interrupt(3));
        app.soft_interrupt_recovery = Some((7, Instant::now()));
        assert!(app.finish_soft_interrupt_recovery(7, &[], &[soft_interrupt_client_id(3)]));
        no_resend(&app);
        app.input.clear();
        assert!(app.recall_hosted_draft());
        assert_eq!(app.input, "review [image 1]");
        assert_eq!(app.pending_images, image("3"));
        assert!(!app.has_hosted_draft());
    });
}

#[test]
fn hosted_interleave_requires_positive_cancellation_before_requeue() {
    isolated(async {
        let mut app = fixture();
        for id in [3, 4] {
            app.track_pending_soft_interrupt_with_images(
                id,
                "same [image 1]".into(),
                image(&id.to_string()),
            );
        }
        app.soft_interrupt_recovery = Some((7, Instant::now()));
        assert!(app.finish_soft_interrupt_recovery(
            7,
            &[soft_interrupt_client_id(4)],
            &[soft_interrupt_client_id(3)]
        ));
        assert_eq!(app.queued_messages, ["same [image 1]"]);
        assert_eq!(app.queued_images, image("4"));
        app.input.clear();
        assert!(app.recall_hosted_draft());
        assert_eq!(app.pending_images, image("3"));
        let mut lost = fixture();
        lost.track_pending_soft_interrupt(9, "may be running".into());
        remote::handle_disconnect(&mut lost, &mut RemoteRunState::default(), None);
        no_resend(&lost);
        assert!(lost.has_hosted_draft());
    });
}
