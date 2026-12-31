//! Background task progress and completion message rendering.

use super::swarm_notifications::render_compact_swarm_await;
use super::*;

pub(crate) fn render_background_task_message(
    msg: &DisplayMessage,
    width: u16,
    diff_mode: crate::config::DiffDisplayMode,
) -> Vec<Line<'static>> {
    if is_swarm_await_started(msg) {
        return Vec::new();
    }
    if let Some(outcome) = hosted_swarm_wait_outcome(&msg.content) {
        return render_compact_swarm_await(outcome, width);
    }
    if msg
        .content
        .trim_start()
        .starts_with("🐝 **Swarm await finished**")
    {
        return render_compact_swarm_await(&compact_swarm_await_summary(&msg.content), width);
    }
    if let Some(progress) = parse_background_task_progress_notification_markdown(&msg.content) {
        if progress.tool_name == "selfdev-build" {
            return render_selfdev_status("◌", &progress.summary, width);
        }
        if progress.tool_name == "swarm" {
            return render_compact_swarm_background_progress(&progress, width);
        }
        return render_background_task_progress_message(&progress, width);
    }

    let Some(mut parsed) = parse_background_task_notification_markdown(&msg.content) else {
        return render_system_message(msg, width, diff_mode);
    };
    // A promoted foreground Bash call may return Ok(ToolOutput) even though
    // the command exited nonzero. As in `bg wait`, only trust its final
    // footer, never an arbitrary diagnostic printed by a successful command.
    if parsed.status.starts_with('✓')
        && tools_ui::canonical_tool_name(&parsed.tool_name) == "bash"
        && let Some(code) = parsed
            .preview
            .as_deref()
            .and_then(jcode_tui_tool_display::final_exit)
        && code != 0
    {
        parsed.status = "✗ failed".into();
        parsed.exit_label = format!("exit {code}");
    }

    let centered = markdown::center_code_blocks();
    let task_label = crate::message::background_task_display_label(
        &parsed.tool_name,
        parsed.display_name.as_deref(),
    );
    if parsed.tool_name == "selfdev-build" {
        let state = match parsed.status.as_str() {
            "running" => Some(("◌", "running")),
            "↻ superseded" => Some(("↻", "superseded")),
            _ => None,
        };
        if let Some((icon, state)) = state {
            return render_selfdev_status(icon, &format!("{state} · {}", parsed.duration), width);
        }
    }
    let is_swarm = parsed.tool_name == "swarm";
    if is_swarm && !parsed.status.starts_with('✗') {
        return render_compact_swarm_background_completion(&parsed, width);
    }
    if parsed.status.starts_with('✓') {
        let muted = Style::default().fg(dim_color());
        let block_width = if centered {
            super::centered_content_block_width(width, 96)
        } else {
            width as usize
        };
        let mut header = Line::from(vec![
            Span::styled("  ✓ ", Style::default().fg(rgb(120, 210, 140))),
            Span::styled(
                tools_ui::resolve_display_tool_name(&parsed.tool_name).to_string(),
                Style::default().fg(tool_color()),
            ),
        ]);
        if task_label != parsed.tool_name {
            header.spans.push(Span::styled(" · ", muted));
            header.spans.push(Span::styled(
                task_label.clone(),
                Style::default().fg(tool_color()),
            ));
        }
        let timing = Line::from(Span::styled(format!(" · took {}", parsed.duration), muted));
        let mut lines = vec![tools_ui::tool_header(
            &header,
            &timing,
            block_width.saturating_sub(1),
        )];
        if centered {
            super::left_pad_lines_to_block_width(&mut lines, width, block_width);
        }
        return lines;
    }
    if parsed.status.starts_with('✗') {
        let muted = Style::default().fg(dim_color());
        let failure = Style::default().fg(rgb(220, 100, 100));
        let block_width = if centered {
            super::centered_content_block_width(width, 96)
        } else {
            width as usize
        };
        let row_width = block_width.saturating_sub(1);
        let timing = msg
            .content
            .lines()
            .find_map(|line| {
                let timestamp = line.strip_prefix("_Called at:_ `")?.strip_suffix('`')?;
                let called = chrono::DateTime::parse_from_rfc3339(timestamp).ok()?;
                let seconds = (chrono::Utc::now() - called.with_timezone(&chrono::Utc))
                    .num_seconds()
                    .max(0);
                Some(if seconds < 60 {
                    format!("{seconds}s ago")
                } else if seconds < 3600 {
                    format!("{}m ago", seconds / 60)
                } else {
                    format!("{}h ago", seconds / 3600)
                })
            })
            .unwrap_or_else(|| format!("took {}", parsed.duration));
        let preview = parsed.preview.as_deref().unwrap_or("");
        // Keep unprefixed explicit failures, but let a stronger preview diagnostic win.
        let output = match parsed.failure_summary.as_deref() {
            Some(summary) => Cow::Owned(format!("Error: {summary}\n{preview}")),
            None => Cow::Borrowed(preview),
        };
        let detail = jcode_tui_tool_display::parse_known_tool_failure(&output)
            .map(|failure| {
                let reason = &failure.reason;
                let reported = failure.exit_code.map(|code| format!("exit {code}"));
                let exit_label = match (parsed.exit_label.as_str(), reported.as_deref()) {
                    ("exit n/a", Some(code)) => code,
                    (label, _) => label,
                };
                if reason
                    .strip_prefix(exit_label)
                    .is_some_and(|rest| rest.starts_with(" · "))
                {
                    reason.to_string()
                } else if reason == exit_label || failure.is_exit_only() {
                    exit_label.to_string()
                } else {
                    format!("{exit_label} · {reason}")
                }
            })
            .unwrap_or_else(|| {
                if preview.trim().is_empty() {
                    format!("{} · no diagnostic captured", parsed.exit_label)
                } else {
                    format!(
                        "{} · no diagnostic in preview · see full output",
                        parsed.exit_label
                    )
                }
            });
        let mut header = Line::from(vec![
            Span::styled("  ✗ ", failure),
            Span::styled(
                tools_ui::resolve_display_tool_name(&parsed.tool_name).to_string(),
                Style::default().fg(tool_color()),
            ),
        ]);
        if task_label != parsed.tool_name {
            header.spans.push(Span::styled(" · ", muted));
            header.spans.push(Span::styled(
                task_label.clone(),
                Style::default().fg(tool_color()),
            ));
        }
        let timing = Line::from(Span::styled(format!(" · {timing}"), muted));
        header = tools_ui::tool_header(&header, &timing, row_width);
        let mut lines = vec![header, compact_failure_line(&detail, row_width, 2)];
        if centered {
            super::left_pad_lines_to_block_width(&mut lines, width, block_width);
        }
        return lines;
    }
    let (title, border_color, status_color, preview_color) = if parsed.status.starts_with('✓') {
        (
            if is_swarm {
                format!("🐝 {} completed · {}", task_label, parsed.task_id)
            } else {
                format!("✓ bg {} completed · {}", task_label, parsed.task_id)
            },
            rgb(100, 180, 100),
            rgb(120, 210, 140),
            rgb(214, 240, 220),
        )
    } else if parsed.status.starts_with('✗') {
        (
            if is_swarm {
                format!("🐝 {} failed · {}", task_label, parsed.task_id)
            } else {
                format!("✗ bg {} failed · {}", task_label, parsed.task_id)
            },
            rgb(220, 100, 100),
            rgb(255, 150, 150),
            rgb(255, 225, 225),
        )
    } else {
        (
            if is_swarm {
                format!("🐝 {} running · {}", task_label, parsed.task_id)
            } else {
                format!("◌ bg {} running · {}", task_label, parsed.task_id)
            },
            rgb(255, 193, 94),
            rgb(255, 214, 120),
            rgb(255, 241, 214),
        )
    };

    let border_style = Style::default().fg(border_color);
    let label_style = Style::default().fg(dim_color());
    let status_style = Style::default().fg(status_color).bold();
    let preview_style = Style::default().fg(preview_color);

    let max_box_width = if centered {
        (width.saturating_sub(4) as usize).min(120)
    } else {
        (width.saturating_sub(2) as usize).min(96)
    }
    .max(16);
    let inner_width = max_box_width.saturating_sub(4).max(1);

    let mut box_content: Vec<Line<'static>> = vec![Line::from(vec![
        Span::styled(parsed.exit_label.clone(), status_style),
        Span::styled(" · ", label_style),
        Span::styled(parsed.duration.clone(), label_style),
    ])];

    if let Some(failure_summary) = parsed
        .failure_summary
        .as_deref()
        .filter(|summary| !summary.is_empty())
    {
        let failure_summary = strip_ansi_escape_sequences(failure_summary);
        box_content.push(Line::from(""));
        box_content.push(Line::from(Span::styled("Failure", label_style)));
        for chunk in split_by_display_width(&failure_summary, inner_width) {
            box_content.push(Line::from(Span::styled(chunk, status_style)));
        }
    }

    box_content.push(Line::from(""));

    match parsed.preview.as_deref() {
        Some(preview) => {
            let preview = strip_ansi_escape_sequences(preview);
            let preview_lines: Vec<&str> = preview.lines().collect();
            let shown_lines = preview_lines.len().min(4);
            for line in preview_lines.iter().take(shown_lines) {
                if line.is_empty() {
                    box_content.push(Line::from(""));
                    continue;
                }
                for chunk in split_by_display_width(line, inner_width) {
                    box_content.push(Line::from(Span::styled(chunk, preview_style)));
                }
            }
            if preview_lines.len() > shown_lines {
                let remaining = preview_lines.len() - shown_lines;
                box_content.push(Line::from(Span::styled(
                    format!(
                        "… +{} more line{}",
                        remaining,
                        if remaining == 1 { "" } else { "s" }
                    ),
                    label_style,
                )));
            }
        }
        None => {
            box_content.push(Line::from(Span::styled("No output captured.", label_style)));
        }
    }

    let mut lines = render_rounded_box(&title, box_content, max_box_width, border_style);
    if centered {
        left_pad_lines_for_centered_mode(&mut lines, width);
    }
    lines
}

fn render_selfdev_status(icon: &str, detail: &str, width: u16) -> Vec<Line<'static>> {
    let centered = markdown::center_code_blocks();
    let block_width = if centered {
        super::centered_content_block_width(width, 96)
    } else {
        width as usize
    };
    let muted = Style::default().fg(dim_color());
    let row = Line::from(vec![
        Span::styled(format!("  {icon} "), muted),
        Span::styled("selfdev build", Style::default().fg(tool_color())),
        Span::styled(format!(" · {detail}"), muted),
    ]);
    let mut lines = vec![super::truncate_line_with_ellipsis_to_width(
        &row,
        block_width.saturating_sub(1),
    )];
    if centered {
        super::left_pad_lines_to_block_width(&mut lines, width, block_width);
    }
    lines
}

fn compact_swarm_operation_label(label: &str) -> String {
    label
        .split_once(" (")
        .map(|(label, _)| label)
        .unwrap_or(label)
        .replace('_', " ")
}

fn compact_swarm_progress_fraction(summary: &str) -> Option<&str> {
    summary.split_whitespace().find(|part| {
        let part = part.trim_matches(|ch: char| !ch.is_ascii_digit() && ch != '/');
        let Some((done, total)) = part.split_once('/') else {
            return false;
        };
        !done.is_empty()
            && !total.is_empty()
            && done.chars().all(|ch| ch.is_ascii_digit())
            && total.chars().all(|ch| ch.is_ascii_digit())
    })
}

fn render_compact_swarm_background_progress(
    progress: &ParsedBackgroundTaskProgressNotification,
    width: u16,
) -> Vec<Line<'static>> {
    let label = compact_swarm_operation_label(&crate::message::background_task_display_label(
        &progress.tool_name,
        progress.display_name.as_deref(),
    ));
    let fraction = compact_swarm_progress_fraction(&progress.summary)
        .map(|value| value.trim_matches(|ch: char| !ch.is_ascii_digit() && ch != '/'));
    let text = fraction
        .map(|fraction| format!("● {label} · {fraction}"))
        .unwrap_or_else(|| format!("● {label}"));
    render_compact_swarm_operation_line(&text, width, rgb(255, 214, 120))
}

fn render_compact_swarm_background_completion(
    parsed: &ParsedBackgroundTaskNotification,
    width: u16,
) -> Vec<Line<'static>> {
    let label = compact_swarm_operation_label(&crate::message::background_task_display_label(
        &parsed.tool_name,
        parsed.display_name.as_deref(),
    ));
    let (text, color) = if parsed.status.starts_with('✓') {
        (
            format!("✓ {label} · {}", parsed.duration),
            rgb(120, 210, 140),
        )
    } else if parsed.status.starts_with('✗') {
        (
            format!("✗ {label} · failed after {}", parsed.duration),
            rgb(255, 150, 150),
        )
    } else {
        (
            format!("● {label} · {}", parsed.duration),
            rgb(255, 214, 120),
        )
    };
    render_compact_swarm_operation_line(&text, width, color)
}

fn render_compact_swarm_operation_line(text: &str, width: u16, color: Color) -> Vec<Line<'static>> {
    let mut lines = vec![super::truncate_line_with_ellipsis_to_width(
        &Line::from(vec![
            Span::styled("🐝 ", Style::default().fg(rgb(255, 200, 100))),
            Span::styled(text.to_string(), Style::default().fg(color)),
        ]),
        width.max(1) as usize,
    )];
    if markdown::center_code_blocks() {
        left_pad_lines_for_centered_mode(&mut lines, width);
    }
    lines
}

fn progress_summary_without_leading_percent(summary: &str) -> &str {
    if let Some((first, rest)) = summary.split_once(" · ") {
        let first = first.trim();
        if first
            .strip_suffix('%')
            .and_then(|value| value.parse::<f32>().ok())
            .is_some()
        {
            return rest.trim();
        }
    }
    summary.trim()
}

fn render_compact_progress_line(
    progress: &ParsedBackgroundTaskProgressNotification,
    inner_width: usize,
    filled_style: Style,
    empty_style: Style,
    label_style: Style,
    text_style: Style,
) -> Line<'static> {
    let Some(percent) = progress.percent else {
        return super::truncate_line_with_ellipsis_to_width(
            &Line::from(Span::styled(progress.summary.clone(), text_style)),
            inner_width,
        );
    };

    let percent = percent.clamp(0.0, 100.0);
    let label = format!("{:>3}%", percent.round() as u32);
    let separator = " · ";
    let summary = progress_summary_without_leading_percent(&progress.summary);
    let fixed_width = 1 + label.width() + separator.width();
    let bar_width = if inner_width >= 56 {
        18
    } else if inner_width >= 40 {
        14
    } else if inner_width >= 28 {
        10
    } else {
        6
    }
    .min(inner_width.saturating_sub(fixed_width).max(1));
    let filled = ((percent / 100.0) * bar_width as f32).round() as usize;
    let filled = filled.min(bar_width);
    let empty = bar_width.saturating_sub(filled);

    let line = Line::from(vec![
        Span::styled("█".repeat(filled), filled_style),
        Span::styled("░".repeat(empty), empty_style),
        Span::styled(" ", label_style),
        Span::styled(label, label_style),
        Span::styled(separator, label_style),
        Span::styled(summary.to_string(), text_style),
    ]);

    super::truncate_line_with_ellipsis_to_width(&line, inner_width)
}

fn render_background_task_progress_message(
    progress: &ParsedBackgroundTaskProgressNotification,
    width: u16,
) -> Vec<Line<'static>> {
    let centered = markdown::center_code_blocks();
    let border_color = rgb(255, 193, 94);
    let border_style = Style::default().fg(border_color);
    let label_style = Style::default().fg(dim_color());
    let text_style = Style::default().fg(rgb(255, 241, 214));
    let filled_style = Style::default().fg(rgb(255, 214, 120));
    let empty_style = Style::default().fg(rgb(94, 82, 62));

    let max_box_width = if centered {
        (width.saturating_sub(4) as usize).min(120)
    } else {
        (width.saturating_sub(2) as usize).min(96)
    }
    .max(16);
    let inner_width = max_box_width.saturating_sub(4).max(1);
    let task_label = crate::message::background_task_display_label(
        &progress.tool_name,
        progress.display_name.as_deref(),
    );
    let is_model_refresh =
        progress.task_id == "refresh-model-list" && progress.tool_name == "catalog";
    let title = if is_model_refresh {
        format!("◌ model refresh · {}", task_label)
    } else if progress.tool_name == "swarm" {
        format!("🐝 {} · {}", task_label, progress.task_id)
    } else {
        format!("◌ bg {} · {}", task_label, progress.task_id)
    };

    let mut box_content = vec![render_compact_progress_line(
        progress,
        inner_width,
        filled_style,
        empty_style,
        label_style,
        text_style,
    )];
    if !is_model_refresh {
        let hint = format!(
            "Latest status: bg action=\"status\" task_id=\"{}\"",
            progress.task_id
        );
        box_content.push(super::truncate_line_with_ellipsis_to_width(
            &Line::from(Span::styled(hint, label_style)),
            inner_width,
        ));
    }

    let mut lines = render_rounded_box(&title, box_content, max_box_width, border_style);
    if centered {
        left_pad_lines_for_centered_mode(&mut lines, width);
    }
    lines
}
