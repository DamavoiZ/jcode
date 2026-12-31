use crate::tui::reload_notice::reload_build_transition;
#[path = "ui_messages_overnight_progress.rs"]
mod overnight_progress;
use overnight_progress::{
    format_overnight_task_counts, push_wrapped_kv_line, render_overnight_progress_line,
};

#[path = "ui_messages_todo_summary.rs"]
mod todo_summary;
use todo_summary::{render_finished_todo_summary, todo_card_goal_for_group, todo_card_line};

#[path = "ui_messages/gmail_drafts.rs"]
mod gmail_drafts;
use gmail_drafts::*;
#[path = "ui_messages_tool_rendering.rs"]
mod tool_rendering;
#[cfg(test)]
pub(crate) use tool_rendering::render_tool_message;
pub(super) use tool_rendering::render_tool_message_with_status;

#[path = "ui_messages/mcp_announcement.rs"]
mod mcp_announcement;
#[path = "ui_messages/pinned_card.rs"]
mod pinned_card;
#[path = "ui_messages/todo_completion.rs"]
pub(crate) mod todo_completion;
pub(super) use pinned_card::project_pinned_todo_card;
#[cfg(test)]
#[path = "ui_messages/todo_payload_cache_tests.rs"]
mod todo_payload_cache_tests;
#[path = "ui_todo_stages.rs"]
mod todo_stages;
pub(crate) use todo_stages::TodoCardAgent;
pub(crate) use todo_stages::animate_lane_spinners;
use todo_stages::{agent_roster_spans, render_todo_item_line};

#[path = "ui_messages/scheduled.rs"]
mod scheduled;
use scheduled::{compact_run_id, render_scheduled_session_message, render_scheduled_tool_message};

#[path = "ui_messages/connection.rs"]
mod connection;
use connection::render_connection_system_message;

#[path = "ui_messages/background_tasks.rs"]
mod background_tasks;
pub(crate) use background_tasks::render_background_task_message;

#[path = "ui_messages/swarm_notifications.rs"]
mod swarm_notifications;
pub(crate) use swarm_notifications::{
    SWARM_AGENT_SNAPSHOT_TITLE, SWARM_COLLAPSE_BADGE, SWARM_DIFF_COLLAPSE_BADGE,
    SWARM_DIFF_EXPAND_BADGE, SWARM_EXPAND_BADGE, compact_swarm_await_summary,
    encode_swarm_agent_snapshot, is_collapsed_agent_dm, render_agent_dm_run, render_swarm_message,
};
#[cfg(test)]
use swarm_notifications::{
    compact_swarm_notification, render_completion_lane_body, swarm_agent_color,
    swarm_notification_token_count,
};

use super::*;
#[path = "ui_messages_cache.rs"]
mod cache_support;
use crate::message::{
    ParsedBackgroundTaskNotification, ParsedBackgroundTaskProgressNotification,
    hosted_swarm_wait_outcome, parse_background_task_notification_markdown,
    parse_background_task_progress_notification_markdown, strip_ansi_escape_sequences,
};
pub(super) use cache_support::get_cached_message_lines;
use cache_support::{centered_wrap_width, left_pad_lines_for_centered_mode};
use jcode_tui_style::theme::{error_color, warning_color};
use std::borrow::Cow;
use unicode_width::UnicodeWidthStr;

const MAX_INLINE_DIFF_LINES: usize = 12;

fn prefer_width_stable_system_glyphs() -> bool {
    jcode_env::var("TERM_PROGRAM").is_ok_and(|value| value.eq_ignore_ascii_case("kitty"))
        || jcode_env::var("TERM").is_ok_and(|value| value.to_ascii_lowercase().contains("kitty"))
}

fn width_stable_system_title<'a>(normal: &'a str, stable: &'a str) -> &'a str {
    if prefer_width_stable_system_glyphs() {
        stable
    } else {
        normal
    }
}

fn normalize_system_content_for_display(content: &str) -> Cow<'_, str> {
    // Emoji variation selectors (U+FE0F, as in "⚠️" or "ℹ️") make terminals
    // render the base glyph two cells wide while ratatui may count it as one.
    // That shifts the rest of the row and leaves stale cells behind (ghost
    // characters at the right edge) on later diff repaints. Render the plain
    // text-presentation glyph instead so widths always agree.
    let mut sanitized = strip_ansi_escape_sequences(content);
    if sanitized.contains('\u{FE0F}') {
        sanitized.retain(|ch| ch != '\u{FE0F}');
    }
    if !prefer_width_stable_system_glyphs() {
        return Cow::Owned(sanitized);
    }

    let normalized = sanitized
        .replace("⚡ ", "! ")
        .replace("⏳ ", "... ")
        .replace("⏰ ", "* ");
    Cow::Owned(normalized)
}

fn render_single_line_system_notice(
    msg: &DisplayMessage,
    width: u16,
) -> Option<Vec<Line<'static>>> {
    // Ordinary notices are always compact, not just plain one-line strings.
    // Keep deliberately requested reports, command output and login prompts
    // readable. Markdown or a newline alone is not a reason to expand a notice.
    if matches!(
        msg.title.as_deref(),
        Some(
            "Skills"
                | "Context"
                | "Support"
                | "Cloud transfer"
                | "Todo completion"
                | "Rewind"
                | "Hosted turn"
        )
    ) || msg.content.starts_with("Shell command · ")
        || msg.content.starts_with("Authentication Status:")
        || (msg.content.contains('\n') && msg.content.contains("/cancel"))
    {
        return None;
    }
    if width == 0 {
        return Some(Vec::new());
    }

    let centered = markdown::center_code_blocks();
    let line_width = centered_wrap_width(width.saturating_sub(4), centered, 96);
    // Summarize internal recovery directives only for display. The stored
    // message and the model's instructions must retain their full semantics.
    let reload_summary: String;
    let content = if msg
        .content
        .starts_with("[auto] Your session was interrupted by a server reload")
    {
        "Server reloaded; resuming interrupted work."
    } else if ["Reload succeeded (", "Reload complete."]
        .iter()
        .any(|prefix| {
            msg.content
                .strip_prefix("[auto] ")
                .unwrap_or(&msg.content)
                .starts_with(prefix)
        })
    {
        reload_summary = reload_build_transition(&msg.content)
            .map(|(before, after)| {
                format!("Reload complete. Resuming your task. Build {before} → {after}")
            })
            .unwrap_or_else(|| "Reload complete. Resuming your task.".to_string());
        reload_summary.as_str()
    } else if msg.content.starts_with("Reload complete - continuing") {
        "Reload complete - continuing."
    } else if msg.content.starts_with("📡 Network appears offline") {
        "📡 Network appears offline - waiting to retry automatically."
    } else if msg.content.starts_with("✓ Retrying continuation...") {
        "✓ Retrying continuation..."
    } else {
        &msg.content
    };
    let display_content = normalize_system_content_for_display(content);
    let plain = if content_has_markdown_formatting(&display_content) {
        markdown::render_markdown_with_width(&display_content, None)
            .iter()
            .map(|line| {
                line.spans
                    .iter()
                    .map(|span| span.content.as_ref())
                    .collect::<String>()
            })
            .collect::<Vec<_>>()
            .join(" ")
    } else {
        display_content.into_owned()
    };
    let compact = plain.split_whitespace().collect::<Vec<_>>().join(" ");
    let color = if msg.content.starts_with("⚠ File activity:")
        || msg.content.starts_with("⚠️ File activity:")
    {
        dim_color()
    } else {
        system_message_color()
    };
    // A trailing "· ~N tok" cost (e.g. late MCP tool announcements) is
    // colored by severity so context bloat stands out.
    let token_suffix = compact
        .rfind(" · ~")
        .map(|idx| (idx, &compact[idx + " · ~".len()..]))
        .and_then(|(idx, tail)| parse_approx_token_count(tail).map(|n| (idx, n)));
    let line = match token_suffix {
        Some((idx, tokens)) => Line::from(vec![
            Span::styled(compact[..idx + " · ".len()].to_string(), color),
            Span::styled(
                compact[idx + " · ".len()..].to_string(),
                Style::default().fg(token_cost_color(tokens)),
            ),
        ]),
        None => Line::from(Span::styled(compact.clone(), color)),
    };
    let mut lines = vec![super::truncate_line_with_ellipsis_to_width(
        &line, line_width,
    )];
    if centered {
        left_pad_lines_for_centered_mode(&mut lines, width);
    }
    for span in &mut lines[0].spans {
        let is_token = token_suffix.is_some()
            && span.content.starts_with('~')
            && span.content.ends_with(" tok");
        if !is_token {
            span.style.fg = Some(color);
        }
    }
    Some(lines)
}

/// Parse a `format_approx_token_count` string ("812 tok", "3.2k tok", "14k tok").
fn parse_approx_token_count(text: &str) -> Option<usize> {
    let number = text.trim().strip_suffix(" tok")?;
    if let Some(k) = number.strip_suffix('k') {
        let value: f64 = k.parse().ok()?;
        Some((value * 1000.0) as usize)
    } else {
        number.parse().ok()
    }
}

/// Severity color for injected context cost.
fn token_cost_color(tokens: usize) -> Color {
    match tokens {
        0..=499 => todo_score_color(),
        500..=1_999 => todo_warning_color(),
        _ => todo_failure_color(),
    }
}

/// Assistant message text.
///
/// Restored history fills `tool_calls` with the turn's tool names, while live
/// turns leave it empty. Those names are deliberately not rendered: the chat
/// already shows a full row per tool, and a summary line would only appear
/// after a reload.
pub(crate) fn render_assistant_message(
    msg: &DisplayMessage,
    width: u16,
    _diff_mode: crate::config::DiffDisplayMode,
) -> Vec<Line<'static>> {
    let centered = markdown::center_code_blocks();
    let wrap_width = centered_wrap_width(width, centered, 96);
    let mut lines = if let Some(segments) = split_plan_segments(&msg.content) {
        render_assistant_segments(&segments, width, wrap_width)
    } else {
        markdown::render_markdown_with_width(&msg.content, Some(wrap_width))
    };
    if centered {
        markdown::recenter_structured_blocks_for_display(&mut lines, width as usize);
    }
    lines
}

/// One piece of an assistant message that contains ```plan fenced blocks:
/// either ordinary markdown text or the inner markdown of a plan block.
#[derive(Debug, PartialEq, Eq)]
enum AssistantSegment {
    Markdown(String),
    Plan(String),
}

/// Split assistant content into markdown/plan segments when it contains at
/// least one ```plan fenced block. Returns `None` when there is no plan block
/// so the common path stays on the plain markdown renderer.
#[path = "ui_messages/plan_card.rs"]
mod plan_card;
use plan_card::{render_assistant_segments, split_plan_segments};

/// Render a collapsed/collapsing reasoning trace ("current" mode). The content is
/// sentinel-wrapped dim+italic markup (reasoning lines and/or a `▸ thought for Xs`
/// summary), so it reuses the standard markdown path that styles those runs dim.
pub(crate) fn render_reasoning_message(
    msg: &DisplayMessage,
    width: u16,
    _diff_mode: crate::config::DiffDisplayMode,
) -> Vec<Line<'static>> {
    let centered = markdown::center_code_blocks();
    let wrap_width = centered_wrap_width(width, centered, 96);
    let mut lines = markdown::render_markdown_with_width(&msg.content, Some(wrap_width));
    if centered {
        left_pad_lines_for_centered_mode(&mut lines, width);
    }
    lines
}

/// Wrap plaintext content into lines without any markdown interpretation.
///
/// System messages are status/notice text and must render verbatim (no bold,
/// headings, list bullets, code fences, etc.). This word-wraps on whitespace
/// and hard-splits tokens that are wider than `wrap_width`, preserving the
/// author's own line breaks and leading indentation. Wrapped continuation
/// lines are hang-indented to match the original line's indentation so that
/// authored plaintext layout (indented commands, aligned blocks) survives.
fn render_plaintext_lines(content: &str, wrap_width: usize) -> Vec<Line<'static>> {
    let wrap_width = wrap_width.max(1);
    let mut lines: Vec<Line<'static>> = Vec::new();

    for raw_line in content.split('\n') {
        let raw_line = raw_line.trim_end_matches('\r');
        if raw_line.trim().is_empty() {
            lines.push(Line::from(String::new()));
            continue;
        }

        // Preserve the line's leading indentation (tabs normalized to spaces).
        // Wrapped continuation lines reuse this indent so authored plaintext
        // layout (indented commands, aligned blocks) survives. If the indent
        // leaves no room for content, fall back to no continuation indent.
        let indent: String = raw_line
            .chars()
            .take_while(|c| *c == ' ' || *c == '\t')
            .map(|c| if c == '\t' { ' ' } else { c })
            .collect();
        let indent_width = indent.width();
        let cont_indent = if indent_width < wrap_width {
            indent.as_str()
        } else {
            ""
        };
        let body = raw_line.trim_start_matches([' ', '\t']);

        // Width available to content on each wrapped line.
        let avail = wrap_width.saturating_sub(cont_indent.width()).max(1);

        // `current` always begins with the active indent; `content_width`
        // tracks how much real content sits after that indent on this visual
        // line (so we know whether to insert a separating space and when to
        // wrap).
        let mut current = indent.clone();
        let mut content_width = 0usize;

        for word in body.split_whitespace() {
            let word_width = word.width();

            // Hard-split a token wider than the available content width.
            if word_width > avail {
                if content_width > 0 {
                    lines.push(Line::from(std::mem::take(&mut current)));
                }
                for chunk in split_by_display_width(word, avail) {
                    lines.push(Line::from(format!("{}{}", cont_indent, chunk)));
                }
                current = cont_indent.to_string();
                content_width = 0;
                continue;
            }

            let sep = if content_width > 0 { 1 } else { 0 };
            if content_width > 0 && content_width + sep + word_width > avail {
                lines.push(Line::from(std::mem::take(&mut current)));
                current = cont_indent.to_string();
                content_width = 0;
            }
            if content_width > 0 {
                current.push(' ');
                content_width += 1;
            }
            current.push_str(word);
            content_width += word_width;
        }

        lines.push(Line::from(current));
    }

    if lines.is_empty() {
        lines.push(Line::from(String::new()));
    }
    lines
}

/// Render the full agentgrep tool output inline beneath the tool summary line.
/// Each output line is prefixed with a dim left border and indented so it reads
/// as a nested block. Long lines are hard-split to the available width and the
/// block is capped so a giant search result cannot flood the transcript.
fn render_agentgrep_output_body(content: &str, row_width: usize) -> Vec<Line<'static>> {
    const MAX_BODY_LINES: usize = 400;
    let border = "    │ ";
    let border_width = UnicodeWidthStr::width(border);
    let avail = row_width.saturating_sub(border_width).max(1);

    let mut out: Vec<Line<'static>> = Vec::new();
    let source_lines: Vec<&str> = content.split('\n').collect();
    let total = source_lines.len();
    let mut truncated_extra = 0usize;

    for raw_line in source_lines {
        if out.len() >= MAX_BODY_LINES {
            truncated_extra = total.saturating_sub(out.len());
            break;
        }
        let raw_line = raw_line.trim_end_matches('\r');
        if raw_line.is_empty() {
            out.push(Line::from(Span::styled(
                border.to_string(),
                Style::default().fg(dim_color()),
            )));
            continue;
        }
        if UnicodeWidthStr::width(raw_line) <= avail {
            out.push(Line::from(vec![
                Span::styled(border.to_string(), Style::default().fg(dim_color())),
                Span::styled(raw_line.to_string(), Style::default().fg(dim_color())),
            ]));
        } else {
            for chunk in split_by_display_width(raw_line, avail) {
                if out.len() >= MAX_BODY_LINES {
                    break;
                }
                out.push(Line::from(vec![
                    Span::styled(border.to_string(), Style::default().fg(dim_color())),
                    Span::styled(chunk, Style::default().fg(dim_color())),
                ]));
            }
        }
    }

    if truncated_extra > 0 {
        out.push(Line::from(Span::styled(
            format!("    │ … {} more lines …", truncated_extra),
            Style::default().fg(dim_color()),
        )));
    }

    out
}

#[path = "ui_messages/kv_cache_footer.rs"]
mod kv_cache_footer;
#[cfg(test)]
use kv_cache_footer::kv_cache_footer_summary;
use kv_cache_footer::{kv_cache_footer_body, render_kv_cache_footer};

/// Cache diagnostics belong to the preceding message, not a new transcript block.
pub(super) fn is_kv_cache_footer(msg: &DisplayMessage) -> bool {
    kv_cache_footer_body(msg).is_some()
}

/// Keep the same separator policy in full/incremental layout and overflow estimates.
pub(super) fn needs_message_separator(msg: &DisplayMessage) -> bool {
    let compact_reasoning = crate::config::config().display.compact_thinking
        && (msg.effective_role() == "reasoning"
            || (msg.effective_role() == "assistant" && starts_with_reasoning(&msg.content)));
    !matches!(msg.effective_role(), "tool" | "meta" | "swarm")
        && !compact_reasoning
        && !is_kv_cache_footer(msg)
}

pub(crate) fn is_routine_swarm_await_result(msg: &DisplayMessage) -> bool {
    let role = msg.effective_role();
    if !matches!(role, "system" | "background_task" | "swarm") {
        return false;
    }
    // Hosted workers report their own outcomes separately. A satisfied wait
    // only acknowledges the watch, not the success of the underlying work.
    if role == "background_task"
        && let Some(outcome) = hosted_swarm_wait_outcome(&msg.content)
    {
        return outcome == "satisfied";
    }
    let summary = if msg
        .content
        .trim_start()
        .starts_with("🐝 **Swarm await finished**")
    {
        compact_swarm_await_summary(&msg.content)
    } else if msg.title.as_deref() == Some("🐝 Swarm await") {
        msg.content.to_string()
    } else {
        return false;
    };
    let Some((_, statuses)) = summary.split_once(" matched · ") else {
        return false;
    };
    !summary.starts_with("recovered")
        && !summary.starts_with("timed out")
        && statuses.split(", ").all(|status| {
            status.split_once(' ').is_some_and(|(count, state)| {
                count.parse::<usize>().is_ok() && matches!(state, "ready" | "completed" | "running")
            })
        })
}

pub(crate) fn is_swarm_await_started(msg: &DisplayMessage) -> bool {
    matches!(msg.effective_role(), "system" | "background_task" | "swarm")
        && msg
            .content
            .trim_start()
            .starts_with("🐝 **Swarm await started**")
}

/// In `all` mode and restored history, thinking lives in assistant Markdown,
/// not a dedicated `reasoning` message. Use the explicit renderer sentinel,
/// never ordinary italic/bold prose, to identify that activity-stream prefix.
pub(super) fn starts_with_reasoning(content: &str) -> bool {
    content.trim_start().starts_with("*\u{2063}")
}

pub(crate) const OAUTH_LOGIN_DETAILS_MARKER: &str = "\n\n<!-- oauth-details -->\n\n";

/// Parse a compact OAuth/device sign-in markdown link line such as
/// `[Open Claude sign-in](https://...)` into `(label, url)`.
pub(crate) fn parse_oauth_sign_in_link(line: &str) -> Option<(&str, &str)> {
    let rest = line.strip_prefix('[')?;
    let (label, url_part) = rest.split_once("](")?;
    let url = url_part.strip_suffix(')')?;
    if label.starts_with("Open ") && label.ends_with(" sign-in") && !url.is_empty() {
        Some((label, url))
    } else {
        None
    }
}

/// Whether `msg` is a collapsible OAuth or device-code login progress card.
pub(crate) fn is_oauth_login_progress_card(msg: &DisplayMessage) -> bool {
    msg.role == "system"
        && msg.title.is_some()
        && jcode_tui_messages::parse_collapsible_swarm_content(&msg.content)
            .is_some_and(|parsed| parsed.body.contains(OAUTH_LOGIN_DETAILS_MARKER))
}

pub(crate) fn render_system_message(
    msg: &DisplayMessage,
    width: u16,
    _diff_mode: crate::config::DiffDisplayMode,
) -> Vec<Line<'static>> {
    if is_swarm_await_started(msg) {
        return Vec::new();
    }
    if let Some(lines) = todo_completion::render(msg, width, _diff_mode) {
        return lines;
    }
    if let Some(lines) = mcp_announcement::render(msg, width) {
        return lines;
    }
    if let Some(title) = msg.title.as_deref()
        && let Some(parsed) = jcode_tui_messages::parse_collapsible_swarm_content(&msg.content)
        && let Some((summary, details)) = parsed.body.split_once(OAUTH_LOGIN_DETAILS_MARKER)
    {
        let mut lines = vec![Line::from(Span::styled(
            title.to_string(),
            Style::default().fg(system_message_color()).bold(),
        ))];
        // Generic markdown links append the full destination visibly. Keep this
        // label short, and resolve its click from the owning message instead.
        for line in summary.lines() {
            if let Some((label, _url)) = parse_oauth_sign_in_link(line) {
                lines.push(Line::from(Span::styled(
                    label.to_string(),
                    Style::default().fg(super::accent_color()).underlined(),
                )));
            } else if let Some(rest) = line.strip_prefix("Code: ") {
                let mut parts = rest.splitn(2, "  ");
                let code = parts.next().unwrap_or(rest);
                let suffix = parts.next();
                let mut spans = vec![
                    Span::styled("Code: ", Style::default().fg(system_message_color())),
                    Span::styled(
                        code.to_string(),
                        Style::default().fg(super::accent_color()).bold(),
                    ),
                ];
                if let Some(extra) = suffix {
                    spans.push(Span::styled(
                        format!("  {extra}"),
                        Style::default().fg(system_message_color()),
                    ));
                }
                lines.push(Line::from(spans));
            } else {
                lines.push(Line::from(Span::styled(
                    line.to_string(),
                    Style::default().fg(system_message_color()),
                )));
            }
        }
        lines.push(Line::from(vec![
            Span::styled(
                "Full URL / details  ",
                Style::default().fg(system_message_color()),
            ),
            Span::styled(
                if parsed.expanded {
                    SWARM_COLLAPSE_BADGE
                } else {
                    SWARM_EXPAND_BADGE
                },
                Style::default().fg(system_message_color()).bold(),
            ),
        ]));
        if parsed.expanded {
            lines.extend(markdown::render_markdown_with_width(
                details,
                Some(width.max(1) as usize),
            ));
        }
        return markdown::wrap_lines(lines, width.max(1) as usize);
    }
    if let Some(lines) = render_scheduled_session_message(msg, width) {
        return lines;
    }
    if let Some(lines) = render_kv_cache_footer(msg, width) {
        return lines;
    }
    // Routine notices occupy one row regardless of compact_notifications.
    // Explicit reports and interactive prompts keep their full layout.
    if let Some(lines) = render_single_line_system_notice(msg, width) {
        return lines;
    }
    if let Some(title) = msg.title.as_deref()
        && title == "Connection"
    {
        return render_connection_system_message(msg, width);
    }

    if msg
        .content
        .starts_with("⚡ Server reload in progress - waiting for handoff")
        || msg.content.starts_with("⚡ Connection lost - retrying")
    {
        return render_connection_system_message(msg, width);
    }

    let centered = markdown::center_code_blocks();
    let wrap_width = centered_wrap_width(width.saturating_sub(4), centered, 96);
    let display_content = normalize_system_content_for_display(&msg.content);
    // Authored summaries that use markdown (bold/lists/headings/links) render as
    // markdown so they read cleanly. Plain status/help text keeps the original
    // line-oriented plaintext path, which preserves authored indentation and
    // wraps long lines to width: markdown parsing would otherwise strip leading
    // indentation and leave long paragraphs unwrapped (stretching edge to edge).
    // Either way, color is forced to the system color so output stays distinct.
    let mut lines = if content_has_markdown_formatting(&display_content) {
        // Keep single newlines as hard breaks rather than letting markdown
        // collapse them into one paragraph, then wrap to width so long lines
        // still respect the layout/gutters.
        let hard_broken = preserve_hard_line_breaks_for_markdown(&display_content);
        let rendered = markdown::render_markdown_with_width(&hard_broken, Some(wrap_width));
        markdown::wrap_lines(rendered, wrap_width)
    } else {
        render_plaintext_lines(&display_content, wrap_width)
    };
    if centered {
        left_pad_lines_for_centered_mode(&mut lines, width);
    }
    for line in &mut lines {
        for span in &mut line.spans {
            span.style.fg = Some(system_message_color());
        }
    }
    lines
}

/// Heuristic: does authored system content use markdown formatting that is
/// worth rendering (bold/italic, inline code, headings, lists, links,
/// blockquotes, fenced code, tables)?
///
/// Plain status/help text (no markdown) keeps the original plaintext path so
/// authored indentation is preserved and long lines wrap to width. We only opt
/// into markdown when a marker is actually present, which avoids regressing
/// indented/aligned output that markdown parsing would otherwise flatten.
fn content_has_markdown_formatting(content: &str) -> bool {
    // Inline markers that can appear anywhere on a line.
    if content.contains("**")
        || content.contains("__")
        || content.contains('`')
        || content.contains("](")
    {
        return true;
    }
    // Block markers only count at the start of a (trimmed) line.
    content.lines().any(|line| {
        let trimmed = line.trim_start();
        trimmed.starts_with("# ")
            || trimmed.starts_with("## ")
            || trimmed.starts_with("### ")
            || trimmed.starts_with("- ")
            || trimmed.starts_with("* ")
            || trimmed.starts_with("+ ")
            || trimmed.starts_with("> ")
            || trimmed.starts_with("```")
            || trimmed.starts_with("~~~")
            || trimmed.starts_with('|')
            || trimmed.split_once('.').is_some_and(|(num, rest)| {
                !num.is_empty() && num.chars().all(|c| c.is_ascii_digit()) && rest.starts_with(' ')
            })
    })
}

/// Convert single newlines in authored system content into markdown hard line
/// breaks (a trailing `  ` before the newline) so the renderer keeps each
/// source line on its own row instead of reflowing them into one paragraph.
///
/// Blank-line paragraph boundaries are left untouched, and lines that already
/// belong to block constructs (list items, headings, fenced code, blockquotes,
/// tables) are not given a hard break since markdown already breaks on them.
fn preserve_hard_line_breaks_for_markdown(content: &str) -> Cow<'_, str> {
    if !content.contains('\n') {
        return Cow::Borrowed(content);
    }

    let lines: Vec<&str> = content.split('\n').collect();
    let mut out = String::with_capacity(content.len() + lines.len() * 2);
    let mut in_fence = false;
    for (idx, line) in lines.iter().enumerate() {
        let trimmed = line.trim_start();
        if trimmed.starts_with("```") || trimmed.starts_with("~~~") {
            in_fence = !in_fence;
        }
        out.push_str(line);

        let is_last = idx + 1 == lines.len();
        if is_last {
            continue;
        }
        let next = lines[idx + 1];
        let next_trimmed = next.trim_start();
        // Don't touch paragraph breaks (blank line follows), fenced code, or the
        // current/next line being a markdown block construct that already forces
        // its own line.
        let current_blank = line.trim().is_empty();
        let next_blank = next.trim().is_empty();
        let next_is_block = next_trimmed.starts_with('#')
            || next_trimmed.starts_with("- ")
            || next_trimmed.starts_with("* ")
            || next_trimmed.starts_with("+ ")
            || next_trimmed.starts_with("> ")
            || next_trimmed.starts_with('|')
            || next_trimmed
                .split_once('.')
                .is_some_and(|(num, _)| !num.is_empty() && num.chars().all(|c| c.is_ascii_digit()));
        if in_fence || current_blank || next_blank || next_is_block {
            out.push('\n');
        } else {
            // Hard break: two trailing spaces before the newline.
            out.push_str("  \n");
        }
    }
    Cow::Owned(out)
}

#[path = "ui_messages/usage.rs"]
mod usage;
pub(crate) use usage::render_usage_message;

pub(crate) fn render_overnight_message(
    msg: &DisplayMessage,
    width: u16,
    diff_mode: crate::config::DiffDisplayMode,
) -> Vec<Line<'static>> {
    let Ok(card) = serde_json::from_str::<crate::overnight::OvernightProgressCard>(&msg.content)
    else {
        return render_system_message(msg, width, diff_mode);
    };

    let centered = markdown::center_code_blocks();
    let (icon, border_color, status_color, text_color) = match card.status.as_str() {
        "completed" => (
            "✓",
            rgb(90, 190, 120),
            rgb(130, 225, 155),
            rgb(220, 246, 226),
        ),
        "failed" => (
            "✗",
            rgb(220, 100, 100),
            rgb(255, 150, 150),
            rgb(255, 225, 225),
        ),
        "cancel requested" | "cancelling" => (
            "◌",
            rgb(255, 193, 94),
            rgb(255, 214, 120),
            rgb(255, 241, 214),
        ),
        _ => (
            "◌",
            rgb(158, 135, 255),
            rgb(198, 184, 255),
            rgb(232, 228, 255),
        ),
    };
    let border_style = Style::default().fg(border_color);
    let status_style = Style::default().fg(status_color).bold();
    let text_style = Style::default().fg(text_color);
    let label_style = Style::default().fg(dim_color());
    let dim_style = Style::default().fg(dim_color()).dim();
    let filled_style = Style::default().fg(status_color);
    let empty_style = Style::default().fg(rgb(70, 68, 95));

    let max_box_width = if centered {
        (width.saturating_sub(4) as usize).min(120)
    } else {
        (width.saturating_sub(2) as usize).min(100)
    }
    .max(28);
    let inner_width = max_box_width.saturating_sub(4).max(1);
    let short_run_id = compact_run_id(&card.run_id);
    let title = format!("{} overnight · {} · {}", icon, card.phase, short_run_id);

    let mut box_content = vec![render_overnight_progress_line(
        &card,
        inner_width,
        filled_style,
        empty_style,
        label_style,
        status_style,
    )];

    push_wrapped_kv_line(
        &mut box_content,
        "Target",
        &format!("{} · {}", card.time_relation, card.target_wake_at),
        inner_width,
        label_style,
        text_style,
    );
    push_wrapped_kv_line(
        &mut box_content,
        "Coordinator",
        &format!(
            "{} ({})",
            card.coordinator_session_id, card.coordinator_session_name
        ),
        inner_width,
        label_style,
        text_style,
    );
    push_wrapped_kv_line(
        &mut box_content,
        "Last activity",
        &format!(
            "{} · next: {}",
            card.last_activity_label, card.next_prompt_label
        ),
        inner_width,
        label_style,
        text_style,
    );
    push_wrapped_kv_line(
        &mut box_content,
        "Tasks",
        &format_overnight_task_counts(&card),
        inner_width,
        label_style,
        text_style,
    );
    if let Some(active) = card
        .active_task_title
        .as_deref()
        .filter(|value| !value.trim().is_empty())
    {
        push_wrapped_kv_line(
            &mut box_content,
            "Current",
            active,
            inner_width,
            label_style,
            text_style,
        );
    }
    push_wrapped_kv_line(
        &mut box_content,
        "Usage",
        &format!(
            "{} risk, {} confidence · {}",
            card.usage_risk, card.usage_confidence, card.usage_projection
        ),
        inner_width,
        label_style,
        text_style,
    );
    push_wrapped_kv_line(
        &mut box_content,
        "Resources",
        &card.resources_summary,
        inner_width,
        label_style,
        text_style,
    );
    if let Some(summary) = card
        .latest_event_summary
        .as_deref()
        .filter(|value| !value.trim().is_empty())
    {
        let latest = card
            .latest_event_kind
            .as_deref()
            .map(|kind| format!("{}: {}", kind, summary))
            .unwrap_or_else(|| summary.to_string());
        push_wrapped_kv_line(
            &mut box_content,
            "Latest",
            &latest,
            inner_width,
            label_style,
            text_style,
        );
    }
    push_wrapped_kv_line(
        &mut box_content,
        "Review",
        &format!("{} · log: {}", card.review_path, card.log_path),
        inner_width,
        label_style,
        dim_style,
    );

    let mut lines = render_rounded_box(&title, box_content, max_box_width, border_style);
    if centered {
        left_pad_lines_for_centered_mode(&mut lines, width);
    }
    lines
}

/// Only currently running, session-validated dependencies enter this snapshot.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub(crate) struct TodoCardBackgroundTask {
    pub task_id: String,
    pub label: String,
    pub percent: Option<f32>,
}

#[derive(Default, serde::Deserialize)]
#[serde(default)]
struct TodoCardPayload {
    todos: Vec<crate::todo::TodoItem>,
    plan: crate::todo::TodoPlan,
    goals: Vec<crate::todo::TodoGoal>,
    /// Swarm workers referenced by `TodoItem::assigned_to`.
    agents: Vec<TodoCardAgent>,
    background_tasks: Vec<TodoCardBackgroundTask>,
}

impl TodoCardPayload {
    fn parse(content: &str) -> Option<Self> {
        // Dispatch by JSON shape rather than buffering every field in serde's
        // untagged-enum intermediate representation. Old cards are arrays.
        if content.trim_start().starts_with('[') {
            return Some(Self {
                todos: serde_json::from_str(content).ok()?,
                ..Self::default()
            });
        }
        serde_json::from_str(content).ok()
    }
}

// Todo cards sit directly on the terminal background, so the global
// `dim_color()` (RGB 80) is too faint for meaningful metadata. Keep a compact
// semantic palette here: cool colors describe structure/state, while amber is
// reserved for priority and blocked work.
fn todo_group_color() -> Color {
    rgb(190, 165, 235)
}

fn todo_label_color() -> Color {
    rgb(145, 155, 175)
}

fn todo_meta_color() -> Color {
    rgb(155, 165, 180)
}

fn todo_score_color() -> Color {
    rgb(105, 205, 165)
}

fn todo_warning_color() -> Color {
    rgb(225, 180, 80)
}

fn todo_failure_color() -> Color {
    rgb(225, 105, 105)
}

fn todo_confidence_color() -> Color {
    rgb(135, 155, 180)
}

// One bounded snapshot. Blocker policy and spinner animation remain live.
// Long-lived plans can exceed 4 MiB. The entry is released on hibernation.
const MAX_CACHED_TODO_PAYLOAD_BYTES: usize = 8 * 1024 * 1024;

#[derive(Default)]
struct TodoPayloadCache {
    entry: Option<(String, Option<std::sync::Arc<TodoCardPayload>>)>,
    pinned: Option<pinned_card::PinnedCard>,
}

impl TodoPayloadCache {
    fn get(&mut self, content: &str) -> Option<std::sync::Arc<TodoCardPayload>> {
        if let Some((source, parsed)) = &self.entry
            && source == content
        {
            return parsed.clone();
        }
        self.pinned = None;
        let parsed = TodoCardPayload::parse(content).map(std::sync::Arc::new);
        self.entry = (content.len() <= MAX_CACHED_TODO_PAYLOAD_BYTES)
            .then(|| (content.to_owned(), parsed.clone()));
        parsed
    }
}

thread_local! {
    static TODO_PAYLOAD_CACHE: std::cell::RefCell<TodoPayloadCache> =
        std::cell::RefCell::new(TodoPayloadCache::default());
}

fn cached_todo_payload(content: &str) -> Option<std::sync::Arc<TodoCardPayload>> {
    TODO_PAYLOAD_CACHE.with_borrow_mut(|cache| cache.get(content))
}

pub(super) fn clear_todo_payload_cache() {
    TODO_PAYLOAD_CACHE.with_borrow_mut(|cache| *cache = TodoPayloadCache::default());
}

struct ParsedTodoToolOutput {
    todos: Vec<crate::todo::TodoItem>,
    plan: crate::todo::TodoPlan,
    goals: Vec<crate::todo::TodoGoal>,
    plan_update: Option<crate::todo::TodoPlanChange>,
    goal_updates: Vec<crate::todo::TodoGoalChange>,
}

fn parse_todo_tool_output(content: &str) -> Option<ParsedTodoToolOutput> {
    // Remote display and timestamp injection can decorate tool results before
    // they reach this renderer. Keep that transport metadata outside the
    // structured payload parser so a valid todo result still renders as a card.
    let content = strip_todo_tool_output_headers(content);
    let mut todo_stream =
        serde_json::Deserializer::from_str(content).into_iter::<Vec<crate::todo::TodoItem>>();
    let todos = todo_stream.next()?.ok()?;
    let mut remainder = content.get(todo_stream.byte_offset()..)?.trim_start();
    let plan = if let Some(plan_json) = remainder.strip_prefix("Plan:") {
        let mut plan_stream = serde_json::Deserializer::from_str(plan_json.trim_start())
            .into_iter::<crate::todo::TodoPlan>();
        let plan = plan_stream.next().and_then(Result::ok).unwrap_or_default();
        remainder = plan_json
            .trim_start()
            .get(plan_stream.byte_offset()..)
            .unwrap_or_default()
            .trim_start();
        plan
    } else {
        crate::todo::TodoPlan::default()
    };
    let goals = if let Some(goal_json) = remainder.strip_prefix("Goals:") {
        let mut goal_stream = serde_json::Deserializer::from_str(goal_json.trim_start())
            .into_iter::<Vec<crate::todo::TodoGoal>>();
        let goals = goal_stream.next().and_then(Result::ok).unwrap_or_default();
        remainder = goal_json
            .trim_start()
            .get(goal_stream.byte_offset()..)
            .unwrap_or_default()
            .trim_start();
        goals
    } else {
        Vec::new()
    };
    let plan_update = if let Some(update_json) = remainder.strip_prefix("Plan updates:") {
        let mut update_stream = serde_json::Deserializer::from_str(update_json.trim_start())
            .into_iter::<crate::todo::TodoPlanChange>();
        let update = update_stream.next().and_then(Result::ok);
        remainder = update_json
            .trim_start()
            .get(update_stream.byte_offset()..)
            .unwrap_or_default()
            .trim_start();
        update
    } else {
        None
    };
    let goal_updates = if let Some(update_json) = remainder.strip_prefix("Goal updates:") {
        let mut update_stream = serde_json::Deserializer::from_str(update_json.trim_start())
            .into_iter::<Vec<crate::todo::TodoGoalChange>>();
        update_stream
            .next()
            .and_then(Result::ok)
            .unwrap_or_default()
    } else {
        Vec::new()
    };
    Some(ParsedTodoToolOutput {
        todos,
        plan,
        goals,
        plan_update,
        goal_updates,
    })
}

pub(crate) fn strip_todo_tool_output_headers(content: &str) -> &str {
    let mut content = content.trim_start();
    // Remote clients prefix outputs with the tool name, while restored history
    // may independently prefix timing metadata. Accept either order without
    // weakening the JSON shape that follows.
    for _ in 0..3 {
        if let Some(rest) = strip_todo_tool_name_header(content) {
            content = rest;
            continue;
        }
        let rest = strip_tool_result_timestamp_header(content);
        if rest.len() < content.len() {
            content = rest;
            continue;
        }
        break;
    }
    content
}

fn strip_todo_tool_name_header(content: &str) -> Option<&str> {
    let after_open = content.strip_prefix('[')?;
    let header_end = after_open.find(']')?;
    let name = after_open[..header_end].trim();
    (tools_ui::canonical_tool_name(name) == "todo")
        .then(|| after_open[header_end + 1..].trim_start())
}

fn strip_tool_result_timestamp_header(content: &str) -> &str {
    let trimmed = content.trim_start();
    let Some(after_open) = trimmed.strip_prefix('[') else {
        return content;
    };
    let Some(header_end) = after_open.find(']') else {
        return content;
    };
    let header = &after_open[..header_end];
    let is_timing_header = header.starts_with("tool timing:");
    let is_timestamp_header = chrono::DateTime::parse_from_rfc3339(header).is_ok();
    if !is_timing_header && !is_timestamp_header {
        return content;
    }
    after_open[header_end + 1..].trim_start()
}

/// Render the inline todo-list card (`role == "todos"`). New payloads contain
/// both todo items and goal assessments; the legacy item-array shape remains
/// supported so older transcript entries keep rendering.
pub(crate) fn render_todos_message(
    msg: &DisplayMessage,
    width: u16,
    diff_mode: crate::config::DiffDisplayMode,
) -> Vec<Line<'static>> {
    // Historical transcript cards must not evict the pinned snapshot.
    match TodoCardPayload::parse(&msg.content) {
        Some(payload) => render_todo_card(&payload, width, true, None),
        None => render_system_message(msg, width, diff_mode),
    }
}

/// Dedicated composer chrome, one non-wrapping row per todo awaiting the
/// user's authorization and per goal declared impossible.
pub(super) fn todo_blocker_footer(payload: Option<&str>, width: u16) -> Vec<Line<'static>> {
    let Some(payload) = payload.and_then(cached_todo_payload) else {
        return Vec::new();
    };
    render_todo_blocker_footer(&payload, width)
}

fn render_todo_blocker_footer(payload: &TodoCardPayload, width: u16) -> Vec<Line<'static>> {
    let row = |text: String| {
        let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
        super::truncate_line_with_ellipsis_to_width(
            &Line::styled(text, Style::default().fg(todo_warning_color())),
            usize::from(width),
        )
    };
    let todos = &payload.todos;
    let goals = &payload.goals;
    let mut lines: Vec<Line<'static>> = todos
        .iter()
        .filter(|todo| crate::todo::is_incomplete_todo(todo))
        .filter_map(|todo| {
            if crate::todo::todo_requires_user_auth(todo) {
                let reason = &todo.requires_user_auth.as_ref()?.reason;
                Some(row(format!("✋ Needs you · {}: {}", todo.content, reason)))
            } else if !todo.blocked_by.is_empty() {
                Some(row(format!(
                    "Blocked · {}: waiting on {}",
                    todo.content,
                    todo.blocked_by.join(", ")
                )))
            } else {
                None
            }
        })
        .collect();
    // A goal declared impossible stops its todos, so say so once per goal
    // while any of that goal's work is still open.
    for goal in goals {
        let Some(reason) = crate::todo::goal_cannot_complete(goal) else {
            continue;
        };
        let open = todos.iter().any(|todo| {
            crate::todo::is_incomplete_todo(todo)
                && crate::todo::todo_goal_cannot_complete(todo, std::slice::from_ref(goal))
        });
        if open {
            let label = goal
                .group
                .as_deref()
                .map(str::trim)
                .filter(|group| !group.is_empty())
                .unwrap_or("goal");
            lines.push(row(format!("Cannot complete · {label}: {reason}")));
        }
    }
    lines
}

/// Full blocker prose belongs below the response, outside the pinned chrome.
pub(super) fn todo_blocker_notes(payload: Option<&str>) -> Vec<Line<'static>> {
    let mut lines = Vec::new();
    if let Some(payload) = payload
        && let Some(payload) = cached_todo_payload(payload)
    {
        for todo in payload
            .todos
            .iter()
            .filter(|todo| crate::todo::todo_requires_user_auth(todo))
        {
            if lines.is_empty() {
                lines.push(Line::raw(""));
            }
            lines.push(Line::styled(
                format!(
                    "  ✋ {}: {}",
                    todo.content
                        .split_whitespace()
                        .collect::<Vec<_>>()
                        .join(" "),
                    todo_complete_blocker_detail(todo)
                ),
                Style::default().fg(todo_warning_color()),
            ));
        }
    }
    lines
}

/// Todo card for the pinned band at the top of the viewport. The band owns
/// its full rows (info widgets never dock beside it), so the card spans the
/// whole available width instead of the transcript's readability cap.
#[cfg(test)]
pub(crate) fn render_pinned_todos_message(
    msg: &DisplayMessage,
    width: u16,
    diff_mode: crate::config::DiffDisplayMode,
) -> Vec<Line<'static>> {
    let lines = match TodoCardPayload::parse(&msg.content) {
        Some(payload) => render_todo_card(&payload, width, false, None),
        None => render_system_message(msg, width, diff_mode),
    };
    pinned_card::fit_rows(lines, width)
}

fn render_todo_card(
    payload: &TodoCardPayload,
    width: u16,
    cap_width: bool,
    overflow_budget: Option<usize>,
) -> Vec<Line<'static>> {
    let active_first = overflow_budget.is_some();
    let TodoCardPayload {
        todos,
        plan,
        goals,
        agents,
        background_tasks,
    } = payload;
    let mut agents = agents.clone();
    todo_stages::assign_gateway_icons(todos, &mut agents);

    // Pinned todos are viewport chrome, not a centered transcript card. Using
    // the code-block preference here makes short plans float in the middle of
    // wide terminals, detached from the conversation's left edge.
    let centered = cap_width && markdown::center_code_blocks();
    let meta_style = Style::default().fg(todo_meta_color());
    let card_width = match (centered, cap_width) {
        (true, true) => (width.saturating_sub(4) as usize).min(120),
        (true, false) => width.saturating_sub(4) as usize,
        (false, true) => (width.saturating_sub(2) as usize).min(100),
        (false, false) => width.saturating_sub(2) as usize,
    }
    .max(1);
    let base_indent = if centered { "" } else { "  " };
    let inner_width = card_width.saturating_sub(base_indent.width()).max(1);
    // Long assessment prose is useful in a wide transcript, but wrapping it
    // with a hanging label quickly overwhelms the actual task list in a narrow
    // terminal. Keep those details to one ellipsized line at small widths.
    let compact_details = inner_width < 72;

    let mut lines = Vec::new();
    // Finished transcript cards are a compact historical marker. Keep the
    // saved payload intact and leave the pinned/live view detailed, but omit
    // item titles, descriptions and assessment prose from this view. Preserve
    // lane names so each compact dot strip still has meaningful context.
    if cap_width
        && !todos.is_empty()
        && todos
            .iter()
            .all(|todo| !crate::todo::is_incomplete_todo(todo))
    {
        lines = render_finished_todo_summary(todos, base_indent, inner_width, None);
        todo_summary::push_future_directions(
            &mut lines,
            &plan.future_work,
            base_indent,
            inner_width,
        );
        if centered {
            left_pad_lines_for_centered_mode(&mut lines, width);
        }
        // At widths below the normal card gutter, even the indent must fit.
        return lines
            .iter()
            .map(|line| super::truncate_line_with_ellipsis_to_width(line, width as usize))
            .collect();
    }
    push_todo_plan_details(
        &mut lines,
        plan,
        goals,
        base_indent,
        inner_width,
        compact_details,
    );
    if todos.is_empty() {
        lines.push(todo_card_line(
            vec![Span::styled(
                "No tasks yet. The model populates them as work is planned.",
                meta_style,
            )],
            base_indent,
            inner_width,
        ));
    } else {
        // Partition into first-seen-order groups (ungrouped bucket last). When
        // no todo declares a group, keep a flat list without headers.
        let group_of = |todo: &crate::todo::TodoItem| -> Option<String> {
            todo.group
                .as_deref()
                .map(str::trim)
                .filter(|g| !g.is_empty())
                .map(str::to_string)
        };
        let has_groups = todos.iter().any(|t| group_of(t).is_some());
        let mut all_refs: Vec<&crate::todo::TodoItem> = todos.iter().collect();
        // Compute the execution layout once. The header, phase pips, and
        // lane rows all refer to the same ordered task indices.
        let stages = todo_stages::ordered_layout(&all_refs);
        lines.push(render_todo_stage_status_header(
            &all_refs,
            &agents,
            &stages,
            base_indent,
            inner_width,
        ));
        if !stages.is_empty() {
            // Stage grid: groups become lanes inside each stage, so they are
            // drawn as column headers instead of goal sections.
            let goal = todo_card_goal_for_group(goals, None);
            push_todo_goal_details(&mut lines, goal, base_indent, inner_width, compact_details);
            todo_stages::push_ordered_stage_lines(
                &mut lines,
                &all_refs,
                &agents,
                background_tasks,
                base_indent,
                inner_width,
                todo_stages::StageLayout {
                    stages: &stages,
                    overflow_budget,
                },
            );
        } else if has_groups {
            let mut groups: Vec<(Option<String>, Vec<&crate::todo::TodoItem>)> = Vec::new();
            for todo in todos {
                let key = group_of(todo);
                if let Some(entry) = groups.iter_mut().find(|(existing, _)| *existing == key) {
                    entry.1.push(todo);
                } else {
                    groups.push((key, vec![todo]));
                }
            }
            groups.sort_by_key(|(key, _)| key.is_none());
            if active_first {
                for (_, items) in &mut groups {
                    items.sort_by_key(|t| todo_stages::work_rank(&[t], &agents));
                }
                groups.sort_by_key(|(_, items)| todo_stages::work_rank(items, &agents));
            }
            for (group, items) in &groups {
                let label = group.as_deref().unwrap_or("other");
                let goal = todo_card_goal_for_group(goals, group.as_deref());
                lines.push(todo_stages::render_group_header(
                    label,
                    items,
                    &agents,
                    base_indent,
                    inner_width,
                ));
                if goals.len() > 1
                    && let Some(goal) = goal
                {
                    push_todo_outcome_states(
                        &mut lines,
                        std::slice::from_ref(goal),
                        base_indent,
                        inner_width,
                    );
                }
                push_todo_goal_details(&mut lines, goal, base_indent, inner_width, compact_details);
                push_todo_item_lines(
                    &mut lines,
                    items,
                    &agents,
                    background_tasks,
                    base_indent,
                    inner_width,
                );
            }
        } else {
            let goal = todo_card_goal_for_group(goals, None);
            if goal.is_some() {
                push_todo_goal_details(&mut lines, goal, base_indent, inner_width, compact_details);
            }
            if active_first {
                all_refs.sort_by_key(|t| todo_stages::work_rank(&[t], &agents));
            }
            push_todo_item_lines(
                &mut lines,
                &all_refs,
                &agents,
                background_tasks,
                base_indent,
                inner_width,
            );
        }
    }

    for todo in todos
        .iter()
        .filter(|todo| cap_width && crate::todo::todo_requires_user_auth(todo))
    {
        for chunk in wrap_todo_detail(
            &format!(
                "✋ {}: {}",
                todo.content,
                todo_complete_blocker_detail(todo)
            ),
            inner_width.max(1),
        ) {
            lines.push(todo_card_line(
                vec![Span::styled(
                    chunk,
                    Style::default().fg(todo_warning_color()),
                )],
                base_indent,
                inner_width,
            ));
        }
    }
    if centered {
        left_pad_lines_for_centered_mode(&mut lines, width);
    }
    lines
}

fn todo_goal_score_segments(goal: &crate::todo::TodoGoal) -> Vec<Vec<Span<'static>>> {
    let mut segments: Vec<Vec<Span<'static>>> = Vec::new();
    let mut states: Vec<(&str, String, Color)> = Vec::new();
    if !crate::todo::feedback_loop_passes(goal.closed_feedback_loop) {
        let (state, color) = goal.closed_feedback_loop.map_or_else(
            || ("missing".to_string(), todo_failure_color()),
            |state| {
                let color = if state <= crate::todo::FeedbackLoopState::Weak {
                    todo_failure_color()
                } else {
                    todo_warning_color()
                };
                (state.as_str().to_string(), color)
            },
        );
        states.push(("Closed feedback loop", state, color));
    }
    if !crate::todo::feedback_loop_relevance_passes(goal) {
        let (state, color) = goal.feedback_loop_relevance.map_or_else(
            || ("missing".to_string(), todo_failure_color()),
            |state| {
                let color = if state == crate::todo::FeedbackLoopRelevance::Indirect {
                    todo_failure_color()
                } else {
                    todo_warning_color()
                };
                (state.as_str().to_string(), color)
            },
        );
        states.push(("Relevance", state, color));
    }
    if !crate::todo::feedback_loop_coverage_passes(goal) {
        let (state, color) = goal.feedback_loop_coverage.map_or_else(
            || ("missing".to_string(), todo_failure_color()),
            |state| {
                let color = if state == crate::todo::FeedbackLoopCoverage::Narrow {
                    todo_failure_color()
                } else {
                    todo_warning_color()
                };
                (state.as_str().to_string(), color)
            },
        );
        states.push(("Coverage", state, color));
    }
    if !crate::todo::feedback_loop_traceability_passes(goal) {
        let (state, color) = goal.feedback_loop_traceability.map_or_else(
            || ("missing".to_string(), todo_failure_color()),
            |state| {
                let color = if state == crate::todo::FeedbackLoopTraceability::Unmapped {
                    todo_failure_color()
                } else {
                    todo_warning_color()
                };
                (state.as_str().to_string(), color)
            },
        );
        states.push(("Traceability", state, color));
    }

    if states.is_empty() {
        segments.push(vec![Span::styled(
            "✓ All quality gates passing",
            Style::default().fg(todo_score_color()),
        )]);
    }

    for (label, state, color) in states {
        segments.push(vec![
            Span::styled(
                format!("{} ", label),
                Style::default().fg(todo_label_color()),
            ),
            Span::styled(state, Style::default().fg(color)),
        ]);
    }

    segments
}

fn push_todo_status_pips<'a>(
    spans: &mut Vec<Span<'static>>,
    todos: impl IntoIterator<Item = &'a crate::todo::TodoItem>,
    max_pips: usize,
) {
    let todos: Vec<_> = todos.into_iter().collect();
    let self_active = todos
        .iter()
        .filter(|todo| {
            todo.status == "in_progress"
                && todo.assigned_to.as_deref() == Some("@self")
                && !crate::todo::todo_requires_user_auth(todo)
        })
        .count();
    let mut max_pips = max_pips;
    // The two-cell hand takes priority over ordinary progress at narrow widths.
    for _ in todos
        .iter()
        .filter(|todo| crate::todo::todo_requires_user_auth(todo))
    {
        if max_pips < 2 {
            break;
        }
        spans.push(Span::styled(
            "✋",
            Style::default().fg(todo_warning_color()),
        ));
        max_pips -= 2;
    }
    let (completed, in_progress, total) = todos
        .into_iter()
        .filter(|todo| !crate::todo::todo_requires_user_auth(todo))
        .fold((0usize, 0usize, 0usize), |counts, todo| {
            (
                counts.0 + usize::from(todo.status == "completed"),
                counts.1 + usize::from(todo.status == "in_progress"),
                counts.2 + 1,
            )
        });
    push_todo_count_pips(spans, completed, in_progress, self_active, total, max_pips);
}

fn push_todo_count_pips(
    spans: &mut Vec<Span<'static>>,
    completed: usize,
    in_progress: usize,
    self_active: usize,
    total: usize,
    max_pips: usize,
) {
    if total == 0 || max_pips == 0 {
        return;
    }

    let (done_pips, active_pips, open_pips) = if total <= max_pips {
        (
            completed,
            in_progress,
            total.saturating_sub(completed + in_progress),
        )
    } else {
        let scale =
            |count: usize| ((count as f64 / total as f64) * max_pips as f64).round() as usize;
        let mut done = scale(completed);
        let mut active = scale(in_progress);
        if completed > 0 && done == 0 {
            done = 1;
        }
        if in_progress > 0 && active == 0 {
            active = 1;
        }
        done = done.min(max_pips);
        active = active.min(max_pips.saturating_sub(done));
        (done, active, max_pips.saturating_sub(done + active))
    };

    for _ in 0..done_pips {
        spans.push(Span::styled("●", Style::default().fg(rgb(100, 180, 100))));
    }
    let self_pips = if self_active == 0 || in_progress == 0 {
        0
    } else {
        (self_active * active_pips)
            .div_ceil(in_progress)
            .min(active_pips)
    };
    for _ in 0..self_pips {
        spans.push(Span::styled("●", Style::default().fg(rgb(255, 200, 100))));
    }
    for _ in self_pips..active_pips {
        spans.push(Span::styled("●", Style::default().fg(asap_color())));
    }
    for _ in 0..open_pips {
        spans.push(Span::styled("○", Style::default().fg(rgb(90, 90, 105))));
    }
}

/// Overall card header: progress pips (numbered per stage) plus the roster
/// of swarm agent emoji working on this list.
fn render_todo_stage_status_header(
    todos: &[&crate::todo::TodoItem],
    agents: &[TodoCardAgent],
    stages: &[crate::todo::stages::TodoStage],
    base_indent: &str,
    inner_width: usize,
) -> Line<'static> {
    let mut spans = Vec::new();
    let roster = agent_roster_spans(todos, agents);
    let blocked = todo_stages::blocked_layout_spans(todos, agents, stages);
    let side: usize = roster
        .iter()
        .chain(blocked.iter())
        .map(|span| span.content.width())
        .sum();
    todo_stages::push_layout_pips(&mut spans, todos, stages, inner_width.saturating_sub(side));
    spans.extend(blocked);
    spans.extend(roster);
    todo_card_line(spans, base_indent, inner_width)
}

fn push_todo_item_lines(
    lines: &mut Vec<Line<'static>>,
    todos: &[&crate::todo::TodoItem],
    agents: &[TodoCardAgent],
    background_tasks: &[TodoCardBackgroundTask],
    base_indent: &str,
    inner_width: usize,
) {
    for todo in todos {
        lines.push(render_todo_item_line_with_background(
            todo,
            agents,
            background_tasks,
            base_indent,
            inner_width,
        ));
    }
    todo_stages::push_lane_status_lines_below_rows(lines, todos, agents, base_indent, inner_width);
}

fn wrap_todo_detail(value: &str, width: usize) -> Vec<String> {
    let width = width.max(1);
    let mut chunks = Vec::new();
    let mut current = String::new();

    for word in value.split_whitespace() {
        let word_width = word.width();
        if !current.is_empty() && current.width() + 1 + word_width <= width {
            current.push(' ');
            current.push_str(word);
            continue;
        }
        if current.is_empty() && word_width <= width {
            current.push_str(word);
            continue;
        }
        if !current.is_empty() {
            chunks.push(std::mem::take(&mut current));
        }
        if word_width <= width {
            current.push_str(word);
            continue;
        }
        let mut word_chunks = split_by_display_width(word, width).into_iter().peekable();
        while let Some(chunk) = word_chunks.next() {
            if word_chunks.peek().is_some() {
                chunks.push(chunk);
            } else {
                current = chunk;
            }
        }
    }
    if !current.is_empty() {
        chunks.push(current);
    }
    chunks
}

fn delivery_color(state: crate::todo::DeliveryState) -> Color {
    match state {
        crate::todo::DeliveryState::Undelivered => todo_failure_color(),
        crate::todo::DeliveryState::PartiallyDelivered => todo_warning_color(),
        crate::todo::DeliveryState::Delivered => todo_score_color(),
    }
}

/// Plan-level assessment lines shown once above the todo groups.
fn push_todo_plan_details(
    lines: &mut Vec<Line<'static>>,
    plan: &crate::todo::TodoPlan,
    goals: &[crate::todo::TodoGoal],
    base_indent: &str,
    inner_width: usize,
    compact_details: bool,
) {
    let intention = plan
        .user_intention
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty());
    if let Some(state) = plan.understands_user_intent {
        let state_color = match state {
            crate::todo::IntentUnderstanding::Uncertain => todo_failure_color(),
            crate::todo::IntentUnderstanding::Partial => todo_warning_color(),
            crate::todo::IntentUnderstanding::Clear => todo_score_color(),
        };
        let mut spans = vec![
            Span::styled("Intent ", Style::default().fg(todo_label_color())),
            Span::styled(state.as_str().to_string(), Style::default().fg(state_color)),
            Span::styled(": ", Style::default().fg(todo_label_color())),
        ];
        if let Some(intention) = intention {
            spans.push(Span::styled(
                intention.to_string(),
                Style::default().fg(todo_meta_color()),
            ));
        }
        lines.push(todo_card_line(spans, base_indent, inner_width));
    } else if let Some(intention) = intention {
        push_todo_detail(
            lines,
            "Intent",
            intention,
            base_indent,
            inner_width,
            compact_details,
        );
    }
    push_todo_outcome_states(lines, goals, base_indent, inner_width);
}

fn push_todo_outcome_states(
    lines: &mut Vec<Line<'static>>,
    goals: &[crate::todo::TodoGoal],
    base_indent: &str,
    inner_width: usize,
) {
    if let Some(state) = goals.iter().filter_map(|goal| goal.delivery_state).min() {
        let state_color = delivery_color(state);
        lines.push(todo_card_line(
            vec![
                Span::styled("Delivery ", Style::default().fg(todo_label_color())),
                Span::styled(state.as_str().to_string(), Style::default().fg(state_color)),
            ],
            base_indent,
            inner_width,
        ));
    }
}

fn push_todo_detail(
    lines: &mut Vec<Line<'static>>,
    label: &str,
    value: &str,
    base_indent: &str,
    inner_width: usize,
    compact: bool,
) {
    if !compact {
        push_todo_wrapped_detail(lines, label, value, base_indent, inner_width);
        return;
    }

    let prefix = format!("  {} · ", label);
    lines.push(todo_card_line(
        vec![
            Span::styled(prefix, Style::default().fg(todo_label_color())),
            Span::styled(value.to_string(), Style::default().fg(todo_meta_color())),
        ],
        base_indent,
        inner_width,
    ));
}

/// Wrap one labeled detail line to the card width.
fn push_todo_wrapped_detail(
    lines: &mut Vec<Line<'static>>,
    label: &str,
    value: &str,
    base_indent: &str,
    inner_width: usize,
) {
    let prefix = format!("  {} · ", label);
    let prefix_width = prefix.width();
    let available = inner_width.saturating_sub(prefix_width).max(1);
    for (index, chunk) in wrap_todo_detail(value, available).into_iter().enumerate() {
        lines.push(todo_card_line(
            vec![
                Span::styled(
                    if index == 0 {
                        prefix.clone()
                    } else {
                        " ".repeat(prefix_width)
                    },
                    Style::default().fg(todo_label_color()),
                ),
                Span::styled(chunk, Style::default().fg(todo_meta_color())),
            ],
            base_indent,
            inner_width,
        ));
    }
}

fn push_todo_goal_details(
    lines: &mut Vec<Line<'static>>,
    goal: Option<&crate::todo::TodoGoal>,
    base_indent: &str,
    inner_width: usize,
    _compact_details: bool,
) {
    let Some(goal) = goal else {
        return;
    };
    // Pack gate segments onto as few rows as fit, separated by " · ", and
    // only wrap to a new row when the next segment would overflow.
    let available = inner_width.saturating_sub(2).max(1);
    let separator_width = " · ".width();
    let mut row: Vec<Span<'static>> = Vec::new();
    let mut row_width = 0usize;
    for segment in todo_goal_score_segments(goal) {
        let segment_width = Line::from(segment.clone()).width();
        if !row.is_empty() && row_width + separator_width + segment_width > available {
            let mut spans = vec![Span::raw("  ")];
            spans.append(&mut row);
            lines.push(todo_card_line(spans, base_indent, inner_width));
            row_width = 0;
        }
        if !row.is_empty() {
            row.push(Span::styled(" · ", Style::default().fg(dim_color())));
            row_width += separator_width;
        }
        row_width += segment_width;
        row.extend(segment);
    }
    if !row.is_empty() {
        let mut spans = vec![Span::raw("  ")];
        spans.extend(row);
        lines.push(todo_card_line(spans, base_indent, inner_width));
    }
}

/// Concise refinement card for assessment-only todo writes: the plan-level
/// intent change first, then any per-goal quality updates.
fn render_todo_assessment_updates(
    plan_update: Option<&crate::todo::TodoPlanChange>,
    goal_updates: &[crate::todo::TodoGoalChange],
    width: u16,
) -> Vec<Line<'static>> {
    let mut lines = render_todo_plan_update(plan_update, width);
    lines.extend(render_todo_goal_updates(goal_updates, width));
    lines
}

fn render_todo_plan_update(
    plan_update: Option<&crate::todo::TodoPlanChange>,
    width: u16,
) -> Vec<Line<'static>> {
    let Some(update) = plan_update else {
        return Vec::new();
    };
    let intent_is_unclear = !crate::todo::intent_understanding_passes(
        update
            .after
            .as_ref()
            .and_then(|plan| plan.understands_user_intent),
    );
    if !update
        .fields
        .contains(&crate::todo::TodoPlanField::UnderstandsUserIntent)
        && !(intent_is_unclear
            && update
                .fields
                .contains(&crate::todo::TodoPlanField::UserIntention))
    {
        return Vec::new();
    }
    let centered = markdown::center_code_blocks();
    let card_width = if centered {
        (width.saturating_sub(4) as usize).min(120)
    } else {
        (width.saturating_sub(2) as usize).min(100)
    }
    .max(1);
    let base_indent = if centered { "" } else { "  " };
    let inner_width = card_width.saturating_sub(base_indent.width()).max(1);
    let mut lines = vec![todo_card_line(
        vec![
            Span::styled("Plan", Style::default().fg(todo_group_color()).bold()),
            Span::styled("  updated", Style::default().fg(todo_meta_color())),
        ],
        base_indent,
        inner_width,
    )];

    for field in &update.fields {
        match field {
            crate::todo::TodoPlanField::UnderstandsUserIntent => push_todo_score_update(
                &mut lines,
                "Understands user intent",
                update
                    .before
                    .as_ref()
                    .and_then(|plan| plan.understands_user_intent)
                    .map(|state| state.as_str().to_string()),
                update
                    .after
                    .as_ref()
                    .and_then(|plan| plan.understands_user_intent)
                    .map(|state| state.as_str().to_string()),
                base_indent,
                inner_width,
            ),
            crate::todo::TodoPlanField::UserIntention if intent_is_unclear => {
                push_todo_text_update(
                    &mut lines,
                    "User intention",
                    update
                        .after
                        .as_ref()
                        .and_then(|plan| plan.user_intention.as_deref()),
                    base_indent,
                    inner_width,
                )
            }
            crate::todo::TodoPlanField::UserIntention | crate::todo::TodoPlanField::Title => {}
        }
    }

    if centered {
        left_pad_lines_for_centered_mode(&mut lines, width);
    }
    lines
}

fn render_todo_goal_updates(
    updates: &[crate::todo::TodoGoalChange],
    width: u16,
) -> Vec<Line<'static>> {
    let centered = markdown::center_code_blocks();
    let card_width = if centered {
        (width.saturating_sub(4) as usize).min(120)
    } else {
        (width.saturating_sub(2) as usize).min(100)
    }
    .max(1);
    let base_indent = if centered { "" } else { "  " };
    let inner_width = card_width.saturating_sub(base_indent.width()).max(1);
    let mut lines = Vec::new();

    for update in updates {
        // Narrative assessment fields remain available in the dedicated todos
        // view. Inline tool cards only show the compact state transitions so a
        // long feedback loop or stopping rationale cannot dominate the chat.
        let visible_fields = update.fields.iter().filter(|field| {
            !matches!(
                field,
                crate::todo::TodoGoalField::FeedbackLoop
                    | crate::todo::TodoGoalField::StoppingEvidence
            )
        });
        if visible_fields.clone().next().is_none() {
            continue;
        }
        let goal = update.after.as_ref().or(update.before.as_ref());
        let label = goal
            .and_then(|goal| goal.group.as_deref())
            .map(str::trim)
            .filter(|group| !group.is_empty())
            .unwrap_or("Goal");
        lines.push(todo_card_line(
            vec![
                Span::styled(
                    label.to_string(),
                    Style::default().fg(todo_group_color()).bold(),
                ),
                Span::styled("  updated", Style::default().fg(todo_meta_color())),
            ],
            base_indent,
            inner_width,
        ));

        for field in visible_fields {
            match field {
                crate::todo::TodoGoalField::ClosedFeedbackLoop => push_todo_score_update(
                    &mut lines,
                    "Closed feedback loop",
                    update
                        .before
                        .as_ref()
                        .and_then(|goal| goal.closed_feedback_loop)
                        .map(|state| state.as_str().to_string()),
                    update
                        .after
                        .as_ref()
                        .and_then(|goal| goal.closed_feedback_loop)
                        .map(|state| state.as_str().to_string()),
                    base_indent,
                    inner_width,
                ),
                crate::todo::TodoGoalField::FeedbackLoopRelevance => push_todo_score_update(
                    &mut lines,
                    "Feedback-loop relevance",
                    update
                        .before
                        .as_ref()
                        .and_then(|goal| goal.feedback_loop_relevance)
                        .map(|state| state.as_str().to_string()),
                    update
                        .after
                        .as_ref()
                        .and_then(|goal| goal.feedback_loop_relevance)
                        .map(|state| state.as_str().to_string()),
                    base_indent,
                    inner_width,
                ),
                crate::todo::TodoGoalField::FeedbackLoopCoverage => push_todo_score_update(
                    &mut lines,
                    "Feedback-loop coverage",
                    update
                        .before
                        .as_ref()
                        .and_then(|goal| goal.feedback_loop_coverage)
                        .map(|state| state.as_str().to_string()),
                    update
                        .after
                        .as_ref()
                        .and_then(|goal| goal.feedback_loop_coverage)
                        .map(|state| state.as_str().to_string()),
                    base_indent,
                    inner_width,
                ),
                crate::todo::TodoGoalField::FeedbackLoopTraceability => push_todo_score_update(
                    &mut lines,
                    "Feedback-loop traceability",
                    update
                        .before
                        .as_ref()
                        .and_then(|goal| goal.feedback_loop_traceability)
                        .map(|state| state.as_str().to_string()),
                    update
                        .after
                        .as_ref()
                        .and_then(|goal| goal.feedback_loop_traceability)
                        .map(|state| state.as_str().to_string()),
                    base_indent,
                    inner_width,
                ),
                crate::todo::TodoGoalField::DeliveryState => push_colored_todo_score_update(
                    &mut lines,
                    update
                        .after
                        .as_ref()
                        .and_then(|goal| goal.delivery_state)
                        .map(delivery_color)
                        .unwrap_or_else(todo_meta_color),
                    "Delivery",
                    update
                        .before
                        .as_ref()
                        .and_then(|goal| goal.delivery_state)
                        .map(|state| state.as_str().to_string()),
                    update
                        .after
                        .as_ref()
                        .and_then(|goal| goal.delivery_state)
                        .map(|state| state.as_str().to_string()),
                    base_indent,
                    inner_width,
                ),
                crate::todo::TodoGoalField::VerificationState => continue,
                crate::todo::TodoGoalField::Autonomy => push_todo_score_update(
                    &mut lines,
                    "Autonomy",
                    update
                        .before
                        .as_ref()
                        .and_then(|goal| goal.autonomy)
                        .map(|state| state.as_str().to_string()),
                    update
                        .after
                        .as_ref()
                        .and_then(|goal| goal.autonomy)
                        .map(|state| state.as_str().to_string()),
                    base_indent,
                    inner_width,
                ),
                crate::todo::TodoGoalField::IterationMaturity => push_todo_score_update(
                    &mut lines,
                    "Iteration",
                    update
                        .before
                        .as_ref()
                        .and_then(|goal| goal.iteration_maturity)
                        .map(|state| state.as_str().to_string()),
                    update
                        .after
                        .as_ref()
                        .and_then(|goal| goal.iteration_maturity)
                        .map(|state| state.as_str().to_string()),
                    base_indent,
                    inner_width,
                ),
                crate::todo::TodoGoalField::FeedbackLoop
                | crate::todo::TodoGoalField::StoppingEvidence => unreachable!(),
                crate::todo::TodoGoalField::CannotComplete => push_todo_text_update(
                    &mut lines,
                    "Cannot complete",
                    update
                        .after
                        .as_ref()
                        .and_then(|goal| goal.cannot_complete.as_deref()),
                    base_indent,
                    inner_width,
                ),
            }
        }
    }

    if centered {
        left_pad_lines_for_centered_mode(&mut lines, width);
    }
    lines
}

fn push_todo_score_update(
    lines: &mut Vec<Line<'static>>,
    label: &str,
    before: Option<String>,
    after: Option<String>,
    base_indent: &str,
    inner_width: usize,
) {
    push_colored_todo_score_update(
        lines,
        todo_score_color(),
        label,
        before,
        after,
        base_indent,
        inner_width,
    );
}

fn push_colored_todo_score_update(
    lines: &mut Vec<Line<'static>>,
    after_color: Color,
    label: &str,
    before: Option<String>,
    after: Option<String>,
    base_indent: &str,
    inner_width: usize,
) {
    let mut spans = vec![
        Span::raw("  "),
        Span::styled(
            format!("{} ", label),
            Style::default().fg(todo_label_color()),
        ),
    ];
    match (before, after) {
        (Some(before), Some(after)) => {
            spans.push(Span::styled(before, Style::default().fg(todo_meta_color())));
            spans.push(Span::styled(" → ", Style::default().fg(todo_label_color())));
            spans.push(Span::styled(after, Style::default().fg(after_color)));
        }
        (None, Some(after)) => spans.push(Span::styled(after, Style::default().fg(after_color))),
        (_, None) => spans.push(Span::styled(
            "cleared",
            Style::default().fg(todo_meta_color()),
        )),
    }
    lines.push(todo_card_line(spans, base_indent, inner_width));
}

fn push_todo_text_update(
    lines: &mut Vec<Line<'static>>,
    label: &str,
    after: Option<&str>,
    base_indent: &str,
    inner_width: usize,
) {
    let value = after.map(str::trim).filter(|value| !value.is_empty());
    let prefix = format!("  {} · ", label);
    let prefix_width = prefix.width();
    let available = inner_width.saturating_sub(prefix_width).max(1);
    let chunks = value
        .map(|value| wrap_todo_detail(value, available))
        .filter(|chunks| !chunks.is_empty())
        .unwrap_or_else(|| vec!["cleared".to_string()]);
    for (index, chunk) in chunks.into_iter().enumerate() {
        lines.push(todo_card_line(
            vec![
                Span::styled(
                    if index == 0 {
                        prefix.clone()
                    } else {
                        " ".repeat(prefix_width)
                    },
                    Style::default().fg(todo_label_color()),
                ),
                Span::styled(chunk, Style::default().fg(todo_meta_color())),
            ],
            base_indent,
            inner_width,
        ));
    }
}

fn todo_card_confidence_label(todo: &crate::todo::TodoItem) -> Option<String> {
    if todo.status == "completed"
        && let (Some(planning), Some(completed)) = (todo.confidence, todo.completion_confidence)
        && planning != completed
    {
        return Some(format!("{}→{}", planning.as_str(), completed.as_str()));
    }
    let state = if todo.status == "completed" {
        todo.completion_confidence.or(todo.confidence)
    } else {
        todo.confidence
    };
    state.map(|state| state.as_str().to_string())
}

fn render_todo_card_item_line(
    todo: &crate::todo::TodoItem,
    base_indent: &str,
    inner_width: usize,
) -> Line<'static> {
    todo_card_line(todo_card_item_spans(todo, false), base_indent, inner_width)
}

fn todo_running_dependencies<'a>(
    todo: &crate::todo::TodoItem,
    tasks: &'a [TodoCardBackgroundTask],
) -> Vec<&'a TodoCardBackgroundTask> {
    if !crate::todo::is_incomplete_todo(todo) {
        return Vec::new();
    }
    tasks
        .iter()
        .filter(|task| todo.waiting_on.contains(&task.task_id))
        .collect()
}

fn render_todo_item_line_with_background(
    todo: &crate::todo::TodoItem,
    agents: &[TodoCardAgent],
    tasks: &[TodoCardBackgroundTask],
    base_indent: &str,
    inner_width: usize,
) -> Line<'static> {
    let dependencies = todo_running_dependencies(todo, tasks);
    let wait_note = todo_stages::todo_wait_note(todo, agents);
    if dependencies.is_empty() || crate::todo::todo_requires_user_auth(todo) {
        let mut line = render_todo_item_line(todo, agents, base_indent, inner_width);
        if let Some(note) = wait_note {
            line.spans.push(Span::styled(
                format!("  ◷ {note}"),
                Style::default().fg(todo_warning_color()),
            ));
            line = super::truncate_line_with_ellipsis_to_width(
                &line,
                inner_width.saturating_add(base_indent.width()),
            );
        }
        return line;
    }
    let mut spans = todo_card_item_spans(todo, false);
    spans[1] = Span::styled("◷ ", Style::default().fg(todo_warning_color()));
    if let Some(note) = wait_note {
        spans.push(Span::styled(
            format!("  {note}"),
            Style::default().fg(todo_warning_color()),
        ));
    }
    let title_width = spans.iter().map(|span| span.content.width()).sum::<usize>();
    let progress = todo_dependency_progress(
        &dependencies,
        inner_width
            .saturating_sub(title_width + 2)
            .max(inner_width.saturating_sub(12).min(inner_width / 2)),
    );
    let progress_width = progress.width();
    if progress_width > 0 {
        let left_width = inner_width.saturating_sub(progress_width + 2);
        let mut left = super::truncate_line_with_ellipsis_to_width(&Line::from(spans), left_width);
        let pad = inner_width.saturating_sub(left.width() + progress_width);
        left.spans.push(Span::raw(" ".repeat(pad)));
        left.spans.extend(progress.spans);
        spans = left.spans;
    }
    todo_card_line(spans, base_indent, inner_width)
}

/// Reuse the info widget's bar cells, colors and used/remaining convention.
/// Labels and separators are fitted separately so Unicode task names cannot
/// wrap, even though the shared renderer's fixed label is ASCII-oriented.
fn todo_dependency_progress(tasks: &[&TodoCardBackgroundTask], width: usize) -> Line<'static> {
    if width < 10 {
        return Line::default();
    }
    let mut spans = Vec::new();
    let mut shown = 0;
    for task in tasks {
        let used: usize = spans
            .iter()
            .map(|span: &Span<'_>| span.content.width())
            .sum();
        let remaining = width.saturating_sub(used + if shown > 0 { 2 } else { 0 });
        if remaining < 10 {
            break;
        }
        let budget = remaining / (tasks.len() - shown).max(1);
        if shown > 0 {
            spans.push(Span::raw("  "));
        }
        let label_budget = budget.saturating_sub(15);
        let clean_label = task.label.split_whitespace().collect::<Vec<_>>().join(" ");
        let label = super::truncate_line_with_ellipsis_to_width(
            &Line::from(Span::styled(
                clean_label,
                Style::default().fg(todo_meta_color()),
            )),
            label_budget,
        );
        let label_width = label.width();
        if label_width > 0 {
            spans.extend(label.spans);
            spans.push(Span::raw(" "));
        }
        let bar_budget = budget.saturating_sub(label_width + usize::from(label_width > 0));
        if let Some(percent) = task.percent.filter(|percent| percent.is_finite()) {
            let used = percent.clamp(0.0, 100.0).round() as u8;
            let bar = crate::tui::info_widget::render_usage_limit_bar(
                "",
                used,
                100 - used,
                None,
                (bar_budget + 7).min(u16::MAX as usize) as u16,
                crate::config::config().display.usage_display_used(),
            );
            spans.extend(bar.spans.into_iter().skip(1));
        } else {
            spans.push(Span::styled(
                "running",
                Style::default().fg(todo_meta_color()),
            ));
        }
        shown += 1;
    }
    if shown < tasks.len() {
        let suffix = format!(" +{}", tasks.len() - shown);
        let room = width.saturating_sub(suffix.width());
        spans = super::truncate_line_with_ellipsis_to_width(&Line::from(spans), room).spans;
        spans.push(Span::styled(suffix, Style::default().fg(todo_meta_color())));
    }
    super::truncate_line_with_ellipsis_to_width(&Line::from(spans), width)
}

/// Spans for one todo row: two-cell gutter, status glyph, content, and
/// (optionally) the confidence suffix. Callers own indent and truncation.
fn todo_card_item_spans(todo: &crate::todo::TodoItem, with_confidence: bool) -> Vec<Span<'static>> {
    let blocked = crate::todo::is_incomplete_todo(todo) && !todo.blocked_by.is_empty();
    let is_completely_blocked = crate::todo::todo_requires_user_auth(todo);
    let (glyph, glyph_color) = if is_completely_blocked {
        ("✋", rgb(225, 165, 90))
    } else if blocked {
        ("⊘", rgb(225, 165, 90))
    } else {
        match todo.status.as_str() {
            "completed" => ("✓", rgb(105, 190, 125)),
            "in_progress" if todo.assigned_to.as_deref() == Some("@self") => {
                ("●", rgb(255, 200, 100))
            }
            "in_progress" => ("●", asap_color()),
            "cancelled" => ("✗", rgb(190, 105, 115)),
            _ => ("○", rgb(135, 145, 160)),
        }
    };
    let text_color = match todo.status.as_str() {
        "completed" => rgb(135, 150, 145),
        "cancelled" => rgb(145, 130, 135),
        "in_progress" => rgb(170, 190, 220),
        _ => rgb(155, 170, 195),
    };
    let mut spans = vec![
        Span::raw("  "),
        Span::styled(format!("{} ", glyph), Style::default().fg(glyph_color)),
        Span::styled(todo.content.clone(), Style::default().fg(text_color)),
    ];
    if crate::todo::is_incomplete_todo(todo)
        && !todo.waiting_on.is_empty()
        && let Some(reason) = todo
            .waiting_reason
            .as_deref()
            .map(str::trim)
            .filter(|reason| !reason.is_empty())
    {
        spans.push(Span::styled(
            format!(" · waiting: {reason}"),
            Style::default().fg(todo_warning_color()),
        ));
    }
    if with_confidence && let Some(label) = todo_card_confidence_label(todo) {
        spans.push(Span::styled(
            format!(" · {}", label),
            Style::default().fg(todo_confidence_color()),
        ));
    }
    spans
}

/// Single-line chrome is normalized before width fitting. Full reasons are
/// rendered as wrapped detail text in the card, not squeezed into its gutter.
pub(super) fn todo_complete_blocker_detail(todo: &crate::todo::TodoItem) -> String {
    todo.requires_user_auth
        .as_ref()
        .map(|blocker| {
            format!("Needs your login: {}", blocker.reason)
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ")
        })
        .unwrap_or_default()
}

fn edit_tool_inline_diff_lines(tc: &ToolCall, content: &str) -> Option<Vec<ParsedDiffLine>> {
    let from_content = collect_diff_lines(content);
    let change_lines = if !from_content.is_empty() {
        from_content
    } else {
        generate_diff_lines_from_tool_input(tc)
    };
    (!change_lines.is_empty()).then_some(change_lines)
}

pub(super) fn edit_tool_has_inline_diff(tc: &ToolCall, content: &str) -> bool {
    edit_tool_inline_diff_lines(tc, content).is_some()
}

pub(super) fn edit_tool_inline_diff_is_expandable(
    tc: &ToolCall,
    content: &str,
    width: u16,
) -> bool {
    let Some(change_lines) = edit_tool_inline_diff_lines(tc, content) else {
        return false;
    };
    if change_lines.len() > MAX_INLINE_DIFF_LINES {
        return true;
    }

    change_lines.iter().any(|line| {
        let border_prefix_width = unicode_width::UnicodeWidthStr::width("│ ")
            + unicode_width::UnicodeWidthStr::width(line.prefix.as_str());
        let max_content_width = (width as usize).saturating_sub(border_prefix_width + 1);
        max_content_width > 1
            && unicode_width::UnicodeWidthStr::width(line.content.as_str()) > max_content_width
    })
}

/// Fit diff chrome to one row, preserving the filename before path prefixes.
fn inline_diff_header(
    prefix: &str,
    counts: Option<(usize, usize)>,
    file_path: Option<&str>,
    width: usize,
) -> Line<'static> {
    let dim = Style::default().fg(dim_color());
    let mut header = vec![Span::styled(format!("{prefix} diff"), dim)];
    if let Some((additions, deletions)) =
        counts.filter(|&(additions, deletions)| additions > 0 || deletions > 0)
    {
        header.extend([
            Span::styled(" · ", dim),
            Span::styled(
                format!("+{additions}"),
                Style::default().fg(diff_add_color()),
            ),
            Span::styled(" ", dim),
            Span::styled(
                format!("-{deletions}"),
                Style::default().fg(diff_del_color()),
            ),
        ]);
    }
    let mut header = Line::from(header);
    if let Some(path) = file_path {
        let path_width = width.saturating_sub(header.width().saturating_add(3));
        if path_width > 0 {
            header.spans.push(Span::styled(
                format!(" · {}", tools_ui::truncate_path_display(path, path_width)),
                dim,
            ));
        }
    }
    super::truncate_line_with_ellipsis_to_width(&header, width)
        .alignment(ratatui::layout::Alignment::Left)
}

/// Keep expanded source lines inside their frame. Wrap the styled source, not
/// the gutter, so continuation rows cannot masquerade as another changed line.
fn expanded_diff_row(
    line: &ParsedDiffLine,
    file_ext: Option<&str>,
    number_width: usize,
    width: usize,
) -> Vec<Line<'static>> {
    let dim = Style::default().fg(dim_color());
    let color = if line.kind == DiffLineKind::Add {
        diff_add_color()
    } else {
        diff_del_color()
    };
    let sign = if line.kind == DiffLineKind::Add {
        "+"
    } else {
        "-"
    };
    let number = line.prefix.trim().trim_end_matches(['+', '-']);
    let gutter = vec![
        Span::styled(format!("│ {number:>number_width$} "), dim),
        Span::styled(format!("{sign} "), Style::default().fg(color)),
    ];
    let gutter_width = number_width + 5;
    // Leave room for a wide source character even on very narrow terminals.
    if width < gutter_width + 2 {
        return vec![super::truncate_line_with_ellipsis_to_width(
            &Line::from(gutter),
            width,
        )];
    }
    let content_width = width - gutter_width;
    let mut rows = Vec::new();
    let mut spans = gutter;
    let mut used = 0;
    // Expand tabs in source-column coordinates, independent of the gutter.
    let mut column = 0usize;
    let mut source = String::new();
    for ch in line.content.chars() {
        if ch == '\t' {
            let spaces = 4 - column % 4;
            source.push_str(&" ".repeat(spaces));
            column += spaces;
        } else {
            source.push(ch);
            column += unicode_width::UnicodeWidthChar::width(ch).unwrap_or(0);
        }
    }
    for span in markdown::highlight_line(&source, file_ext) {
        let span = tint_span_with_diff_color(span, color);
        let mut text = String::new();
        for ch in span.content.chars() {
            let cells = unicode_width::UnicodeWidthChar::width(ch).unwrap_or(0);
            if used + cells > content_width {
                if !text.is_empty() {
                    spans.push(Span::styled(std::mem::take(&mut text), span.style));
                }
                rows.push(Line::from(std::mem::take(&mut spans)).alignment(Alignment::Left));
                spans.push(Span::styled(format!("│ {:>number_width$} ↪ ", ""), dim));
                used = 0;
            }
            text.push(ch);
            used += cells;
        }
        if !text.is_empty() {
            spans.push(Span::styled(text, span.style));
        }
    }
    rows.push(Line::from(spans).alignment(Alignment::Left));
    rows
}

fn compact_failure_line(summary: &str, width: usize, indent: usize) -> Line<'static> {
    // Normalize only the preview. Strip controls before matching credentials
    // and redact before clipping so neither half of a token can leak.
    let mut summary = strip_ansi_escape_sequences(summary);
    summary.retain(|ch| {
        (ch.is_whitespace() || !ch.is_control())
            && !matches!(ch, '\u{061c}' | '\u{200e}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
    });
    let summary = summary.split_whitespace().collect::<Vec<_>>().join(" ");
    let summary = crate::message::redact_preview_secrets(&summary);
    // Preserve the cause after long paths, not just the directory prefix.
    let summary =
        jcode_tui_tool_display::truncate_middle_display(&summary, width.saturating_sub(indent + 2));
    super::truncate_line_with_ellipsis_to_width(
        &Line::from(Span::styled(
            format!("{}╰─{}", " ".repeat(indent), summary),
            Style::default().fg(dim_color()),
        )),
        width,
    )
}

struct ToolOutputTokenBadge {
    label: String,
    color: Color,
}

fn tool_output_token_badge(content: &str) -> ToolOutputTokenBadge {
    let tokens = crate::util::estimate_tokens(content);
    token_badge_for_count(tokens)
}

fn token_badge_for_count(tokens: usize) -> ToolOutputTokenBadge {
    let color = match crate::util::approx_tool_output_token_severity(tokens) {
        crate::util::ApproxTokenSeverity::Normal => rgb(118, 118, 118),
        crate::util::ApproxTokenSeverity::Warning => rgb(214, 184, 92),
        crate::util::ApproxTokenSeverity::Danger => rgb(224, 118, 118),
    };
    ToolOutputTokenBadge {
        label: crate::util::format_approx_token_count(tokens),
        color,
    }
}

#[cfg(test)]
#[path = "ui_messages/agent_color_tests.rs"]
mod agent_color_tests;

#[cfg(test)]
#[path = "ui_messages/tests.rs"]
mod tests;

#[cfg(test)]
#[path = "ui_messages/kv_cache_footer_tests.rs"]
mod kv_cache_footer_tests;
