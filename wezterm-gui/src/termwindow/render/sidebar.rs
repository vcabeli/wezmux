use crate::quad::TripleLayerQuadAllocator;
use crate::termwindow::box_model::*;
use crate::termwindow::sidebar::{
    AgentStatus, AgentType, WorkspaceEntry, WorkspacePullRequest, WorkspacePullRequestStatus,
};
use crate::termwindow::workspace_config::WorkspaceGroup;
use crate::termwindow::{UIItem, UIItemType};
use crate::utilsprites::RenderMetrics;
use config::{Dimension, DimensionContext};
use std::env;
use std::path::Path;
use std::rc::Rc;
use std::time::{Duration, Instant};
use wezterm_font::LoadedFont;
use window::color::LinearRgba;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SidebarLineStyle {
    Preview,
    Meta,
    Secondary,
    PullRequest(WorkspacePullRequestStatus),
    StatusIndicator(AgentStatus),
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct SidebarLine {
    text: String,
    style: SidebarLineStyle,
}

/// Resolved sidebar colors, built once per frame from config.
struct SidebarTheme {
    bg: LinearRgba,
    card_hover: LinearRgba,
    text: LinearRgba,
    muted: LinearRgba,
    active_text: LinearRgba,
    separator: LinearRgba,
    accent: LinearRgba,
    pr_open: LinearRgba,
    pr_merged: LinearRgba,
    pr_closed: LinearRgba,
}

impl SidebarTheme {
    fn from_config(colors: &config::SidebarColors) -> Self {
        Self {
            bg: colors.bg.to_linear(),
            card_hover: colors.card_hover.to_linear(),
            text: colors.text.to_linear(),
            muted: colors.muted.to_linear(),
            // The active card's title stands out in full white.
            active_text: LinearRgba::with_srgba(255, 255, 255, 255),
            separator: colors.separator.to_linear(),
            accent: colors.accent.to_linear(),
            pr_open: colors.pr_open.to_linear(),
            pr_merged: colors.pr_merged.to_linear(),
            pr_closed: colors.pr_closed.to_linear(),
        }
    }
}

fn sidebar_entry_body_lines(
    entry: &WorkspaceEntry,
    cols: usize,
    mono_cols: usize,
) -> Vec<SidebarLine> {
    let mut lines = vec![];

    // Agent status with message, falling back to notification text
    // when no structured OSC 7777 data exists (e.g. Codex only sends OSC 9).
    if let Some(ref agent) = entry.agent {
        let text = agent
            .status_message
            .as_deref()
            .or(entry.latest_notification.as_deref());
        if let Some(text) = text {
            for line in wrap_text_to_cells(text, cols, 4) {
                lines.push(SidebarLine {
                    text: line,
                    style: SidebarLineStyle::Preview,
                });
            }
        }
        let label = agent_status_label(agent.status);
        if !label.is_empty() {
            lines.push(SidebarLine {
                text: format!("{} {}", agent_status_symbol(agent.status), label),
                style: SidebarLineStyle::StatusIndicator(agent.status),
            });
        }
        if agent.subagent_count > 0 {
            let noun = if agent.subagent_count == 1 {
                "subagent"
            } else {
                "subagents"
            };
            lines.push(SidebarLine {
                text: format!("  \u{2937} {} {noun}", agent.subagent_count),
                style: SidebarLineStyle::Secondary,
            });
        }
        if agent.background_tasks_count > 0 {
            let noun = if agent.background_tasks_count == 1 {
                "background task"
            } else {
                "background tasks"
            };
            lines.push(SidebarLine {
                text: format!("  \u{2937} {} {noun}", agent.background_tasks_count),
                style: SidebarLineStyle::Secondary,
            });
        }
        if agent.session_crons_count > 0 {
            let noun = if agent.session_crons_count == 1 {
                "scheduled task"
            } else {
                "scheduled tasks"
            };
            lines.push(SidebarLine {
                text: format!("  \u{2937} {} {noun}", agent.session_crons_count),
                style: SidebarLineStyle::Secondary,
            });
        }
    }

    // Git branch line (always show separately when available)
    if let Some(branch) = entry.git_branch.as_ref() {
        let branch_text = if entry.git_dirty {
            format!("\u{e0a0} {branch}*") // nf-pl-branch (powerline)
        } else {
            format!("\u{e0a0} {branch}")
        };
        // Combine with path using separator
        if let Some(path) = sidebar_entry_path(entry) {
            let meta = format!("{branch_text} \u{2022} {path}");
            lines.push(SidebarLine {
                text: truncate_to_cells(&meta, mono_cols),
                style: SidebarLineStyle::Meta,
            });
        } else {
            lines.push(SidebarLine {
                text: truncate_to_cells(&branch_text, mono_cols),
                style: SidebarLineStyle::Meta,
            });
        }
    } else if let Some(path) = sidebar_entry_path(entry) {
        // No git branch — just show path
        lines.push(SidebarLine {
            text: truncate_to_cells(&path, mono_cols),
            style: SidebarLineStyle::Meta,
        });
    }

    // PR info
    if let Some(mut pull_request) = sidebar_entry_pull_request(entry) {
        pull_request.text = truncate_to_cells(&pull_request.text, mono_cols);
        lines.push(pull_request);
    }

    // Listening ports
    if let Some(secondary) = sidebar_entry_secondary(entry) {
        lines.push(SidebarLine {
            text: secondary,
            style: SidebarLineStyle::Secondary,
        });
    }

    lines.truncate(10);
    lines
}

fn agent_status_symbol(status: AgentStatus) -> &'static str {
    match status {
        AgentStatus::NeedsInput => "\u{25B2}",
        AgentStatus::Idle => "\u{25CF}",
        AgentStatus::Working => "\u{25B6}",
        AgentStatus::Unknown => "\u{25CB}",
    }
}

fn agent_type_icon(agent_type: AgentType) -> &'static str {
    match agent_type {
        AgentType::ClaudeCode => "\u{2733}", // ✳ eight spoked asterisk (matches Claude Code's own tab icon)
        AgentType::Codex => "\u{2731}",      // ✱ heavy asterisk
        AgentType::Antigravity => "\u{2726}", // ✦ four pointed star
        AgentType::Omp => "\u{03C0}",        // π for Oh My Pi
        AgentType::Cursor => "\u{2731}",     // ✱ heavy asterisk
        AgentType::Aider => "\u{2731}",      // ✱ heavy asterisk
        AgentType::OpenCode => "\u{2731}",   // ✱ heavy asterisk
    }
}

/// Title text for a card whose active pane runs an agent.
///
/// Codex and Antigravity supply their generated conversation title through
/// OSC 7777; their tab title is unrelated and must not leak into the card
/// heading. Other agents use a short generated terminal title when available.
/// Falls back to the agent display name when the relevant title is missing or
/// generic.
fn agent_card_title<'a>(
    entry: &'a WorkspaceEntry,
    agent: &'a crate::termwindow::sidebar::AgentInfo,
) -> &'a str {
    if matches!(agent.agent_type, AgentType::Codex | AgentType::Antigravity) {
        return agent
            .conversation_title
            .as_deref()
            .map(str::trim)
            .filter(|title| !title.is_empty())
            .unwrap_or(&agent.display_name);
    }

    let title = entry.title.trim();

    // Normalize agent-owned status prefixes to decide whether a title is
    // generic. Preserve useful titles, including OMP's own live status glyph.
    let summary = title
        .trim_start_matches([
            '\u{2733}', '\u{2731}', '\u{273B}', '\u{2736}', '\u{00B7}', '*',
        ])
        .trim_start();
    let summary = if matches!(agent.agent_type, AgentType::Omp) {
        summary
            .strip_prefix('\u{03C0}')
            .map(|rest| {
                rest.trim_start()
                    .trim_start_matches(|ch| {
                        matches!(ch, '>' | '!' | ':') || ('\u{2800}'..='\u{28FF}').contains(&ch)
                    })
                    .trim_start()
            })
            .unwrap_or(summary)
    } else {
        summary
    };

    let generic = summary.is_empty()
        || summary == entry.name
        || summary.eq_ignore_ascii_case("wezterm")
        || summary.eq_ignore_ascii_case(&agent.display_name)
        || entry
            .foreground_process_name
            .as_deref()
            .is_some_and(|name| summary.eq_ignore_ascii_case(name))
        // Single-word titles are the process-name fallback from
        // sidebar_title_from_pane ("claude", "node"), not generated
        // summaries, which are always short phrases.
        || !summary.contains(' ');
    if generic {
        &agent.display_name
    } else {
        title
    }
}

fn agent_card_heading(
    entry: &WorkspaceEntry,
    agent: &crate::termwindow::sidebar::AgentInfo,
    milliseconds: u128,
) -> String {
    let title = agent_card_title(entry, agent);
    if uses_sidebar_spinner(agent) {
        const FRAMES: [&str; 10] = ["⠋", "⠙", "⠹", "⠸", "⠼", "⠴", "⠦", "⠧", "⠇", "⠏"];
        let frame = FRAMES[((milliseconds / SPINNER_FRAME_MS) % FRAMES.len() as u128) as usize];
        // Replace Claude's title glyph so there is only one working icon.
        // Codex conversation titles are plain text supplied by OSC 7777.
        let title = if agent.agent_type == AgentType::ClaudeCode {
            title
                .trim_start_matches(|ch| {
                    matches!(ch, '✳' | '✱' | '✻' | '✶' | '·' | '*')
                        || ('\u{2800}'..='\u{28FF}').contains(&ch)
                })
                .trim_start()
        } else {
            title
        };
        format!("{frame} {title}")
    } else if title == agent.display_name {
        format!("{} {}", agent_type_icon(agent.agent_type), title)
    } else {
        title.to_string()
    }
}

fn uses_sidebar_spinner(agent: &crate::termwindow::sidebar::AgentInfo) -> bool {
    agent.status == AgentStatus::Working
        && matches!(
            agent.agent_type,
            AgentType::ClaudeCode | AgentType::Codex | AgentType::Antigravity
        )
}

/// Returns a nerd font icon for common foreground processes.
fn process_icon(process_name: &str) -> Option<&'static str> {
    let lower = process_name.to_lowercase();
    match lower.as_str() {
        "nvim" | "neovim" => Some("\u{e62b}"),    // nf-custom-vim
        "vim" | "vi" => Some("\u{e62b}"),         // nf-custom-vim
        "node" | "nodejs" => Some("\u{e718}"),    // nf-dev-nodejs_small
        "python" | "python3" => Some("\u{e73c}"), // nf-dev-python
        "ruby" | "irb" => Some("\u{e739}"),       // nf-dev-ruby
        "go" => Some("\u{e627}"),                 // nf-dev-go
        "cargo" | "rustc" => Some("\u{e7a8}"),    // nf-dev-rust
        "docker" => Some("\u{e7b0}"),             // nf-dev-docker
        "lua" | "luajit" => Some("\u{e620}"),     // nf-custom-lua
        "java" | "javac" => Some("\u{e738}"),     // nf-dev-java
        "swift" => Some("\u{e755}"),              // nf-dev-swift
        "make" | "cmake" | "ninja" => Some("\u{f0ad}"), // nf-fa-wrench
        "htop" | "btop" | "top" => Some("\u{f080}"), // nf-fa-bar_chart
        "ssh" => Some("\u{f489}"),                // nf-oct-terminal
        "tmux" | "zellij" => Some("\u{ebc8}"),    // nf-cod-split_horizontal
        "git" => Some("\u{e702}"),                // nf-dev-git
        "npm" | "yarn" | "pnpm" | "bun" => Some("\u{e71e}"), // nf-dev-npm
        "psql" | "mysql" | "sqlite3" => Some("\u{f1c0}"), // nf-fa-database
        _ => None,
    }
}

fn agent_status_label(status: AgentStatus) -> &'static str {
    match status {
        AgentStatus::NeedsInput => "Needs input",
        AgentStatus::Idle => "Idle",
        AgentStatus::Working => "Working",
        AgentStatus::Unknown => "",
    }
}

fn sidebar_status_color(status: AgentStatus, theme: &SidebarTheme) -> LinearRgba {
    match status {
        AgentStatus::NeedsInput => theme.accent,
        AgentStatus::Idle => LinearRgba::with_srgba(76, 197, 124, 255),
        AgentStatus::Working => LinearRgba::with_srgba(253, 151, 31, 255),
        AgentStatus::Unknown => theme.muted,
    }
}

fn sidebar_entry_path(entry: &WorkspaceEntry) -> Option<String> {
    compact_path(entry.cwd_path.as_deref()).or_else(|| entry.cwd.clone())
}

fn sidebar_entry_secondary(entry: &WorkspaceEntry) -> Option<String> {
    format_listening_ports(&entry.listening_ports)
}

fn sidebar_entry_pull_request(entry: &WorkspaceEntry) -> Option<SidebarLine> {
    entry.pull_request.as_ref().map(|pull_request| SidebarLine {
        text: sidebar_pull_request_text(pull_request),
        style: SidebarLineStyle::PullRequest(pull_request.status),
    })
}

fn sidebar_pull_request_text(pull_request: &WorkspacePullRequest) -> String {
    format!(
        "{} PR #{} {}",
        sidebar_pull_request_symbol(pull_request.status),
        pull_request.number,
        sidebar_pull_request_label(pull_request.status)
    )
}

fn sidebar_pull_request_symbol(status: WorkspacePullRequestStatus) -> &'static str {
    match status {
        WorkspacePullRequestStatus::Open => "\u{f407}", // oct-git_pull_request
        WorkspacePullRequestStatus::Merged => "\u{f419}", // oct-git_merge
        WorkspacePullRequestStatus::Closed => "\u{f4dc}", // oct-git_pull_request_closed
    }
}

fn sidebar_pull_request_label(status: WorkspacePullRequestStatus) -> &'static str {
    match status {
        WorkspacePullRequestStatus::Open => "open",
        WorkspacePullRequestStatus::Merged => "merged",
        WorkspacePullRequestStatus::Closed => "closed",
    }
}

fn compact_path(path: Option<&Path>) -> Option<String> {
    let path = path?;
    let home = env::var_os("HOME").map(std::path::PathBuf::from);

    let display = if let Some(home) = home.as_ref() {
        if let Ok(stripped) = path.strip_prefix(home) {
            format!("~/{}", stripped.display())
        } else {
            path.display().to_string()
        }
    } else {
        path.display().to_string()
    };

    Some(display)
}

fn format_listening_ports(ports: &[u16]) -> Option<String> {
    if ports.is_empty() {
        return None;
    }

    let visible = ports
        .iter()
        .take(3)
        .map(|p| format!(":{p}"))
        .collect::<Vec<_>>()
        .join(", ");
    let port_icon = "\u{f0ac}"; // nf-fa-globe
    if ports.len() > 3 {
        Some(format!("{port_icon} {visible} +{}", ports.len() - 3))
    } else {
        Some(format!("{port_icon} {visible}"))
    }
}

/// Helper to create a text Element with specific foreground and background colors.
/// Helper to create a text Element with specific foreground and inherited background.
fn text_element_fg(font: &Rc<LoadedFont>, text: &str, fg: LinearRgba) -> Element {
    Element::new(font, ElementContent::Text(text.to_string())).colors(ElementColors {
        border: BorderColor::default(),
        bg: InheritableColor::Inherited,
        text: fg.into(),
    })
}

/// Parse a hex color string like "#ff6b6b" into LinearRgba.
fn hex_to_linear(hex: &str) -> LinearRgba {
    let hex = hex.trim_start_matches('#');
    if hex.len() < 6 {
        return LinearRgba::with_srgba(128, 128, 128, 255);
    }
    let r = u8::from_str_radix(&hex[0..2], 16).unwrap_or(128);
    let g = u8::from_str_radix(&hex[2..4], 16).unwrap_or(128);
    let b = u8::from_str_radix(&hex[4..6], 16).unwrap_or(128);
    LinearRgba::with_srgba(r, g, b, 255)
}

fn tint_linear(bg: LinearRgba, accent: LinearRgba, t: f32) -> LinearRgba {
    LinearRgba(
        bg.0 + t * (accent.0 - bg.0),
        bg.1 + t * (accent.1 - bg.1),
        bg.2 + t * (accent.2 - bg.2),
        bg.3 + t * (accent.3 - bg.3),
    )
}

/// Build an Element tree for one workspace card.
/// Card geometry, in physical pixels (like the rest of the sidebar, sized
/// for a Retina display).  Lines are a single physical pixel: cards have no
/// fill at rest and a 1px outline in the accent when active.
const CARD_MARGIN_X: f32 = 10.0;
const CARD_MARGIN_Y: f32 = 3.0;
const CARD_PAD_X: f32 = 14.0;
const CARD_PAD_Y: f32 = 11.0;
const CARD_BORDER: f32 = 1.0;
/// From the sidebar's left edge to a group's rail.
const RAIL_X: f32 = 24.0;
/// Length of the tick joining the rail to a member card.
const TICK_WIDTH: f32 = 12.0;
/// Size of a group's swatch.
const SWATCH: f32 = 13.0;

fn px(v: f32) -> Dimension {
    Dimension::Pixels(v)
}

fn sides(left: f32, right: f32, top: f32, bottom: f32) -> BoxDimension {
    BoxDimension {
        left: px(left),
        right: px(right),
        top: px(top),
        bottom: px(bottom),
    }
}

fn all_borders(color: LinearRgba) -> BorderColor {
    BorderColor {
        left: color,
        top: color,
        right: color,
        bottom: color,
    }
}

/// A box with no content, used for the rail's ticks and group swatches.
fn spacer(font: &Rc<LoadedFont>, width: f32, height: f32, bg: LinearRgba) -> Element {
    Element::new(font, ElementContent::Children(vec![]))
        .display(DisplayType::Inline)
        .min_width(Some(px(width)))
        .min_height(Some(px(height)))
        .colors(ElementColors {
            border: BorderColor::default(),
            bg: bg.into(),
            text: InheritableColor::Inherited,
        })
}

/// One workspace card, `content_width` pixels wide inside its padding.
/// The caller places it (display and margins).  `surface` is the color the
/// card sits on: the sidebar's, or its group's band.
fn build_card_element(
    font: &Rc<LoadedFont>,
    body_font: &Rc<LoadedFont>,
    mono_font: &Rc<LoadedFont>,
    entry: &WorkspaceEntry,
    text_cols: usize,
    mono_cols: usize,
    content_width: f32,
    surface: LinearRgba,
    theme: &SidebarTheme,
    milliseconds: u128,
) -> Element {
    let is_active = entry.is_active;
    let custom_accent = entry.accent_color.as_deref().map(hex_to_linear);
    let accent = custom_accent.unwrap_or(theme.accent);
    let card_bg = if is_active {
        tint_linear(surface, accent, 0.12)
    } else if let Some(accent) = custom_accent {
        tint_linear(surface, accent, 0.08)
    } else {
        surface
    };
    let title_color = if is_active {
        theme.active_text
    } else {
        theme.text
    };

    let mut card_children: Vec<Element> = vec![];

    // Nickname header: centered above the title row. Stays visible even when
    // an agent (Claude Code, Codex…) overrides the title line below.
    if let Some(ref nickname) = entry.display_name {
        // Title font is proportional (Roboto), so we can't perfectly center
        // with leading spaces. We pad based on text_cols and approximate the
        // ratio between a space and an average glyph.
        let visible_len = nickname.chars().count();
        let target_pad_chars = text_cols.saturating_sub(visible_len) as f32 * 0.5;
        let pad = (target_pad_chars * 1.4).round() as usize;
        let nickname_text = format!("{}{}", " ".repeat(pad), nickname);
        card_children.push(
            text_element_fg(font, &nickname_text, title_color)
                .display(DisplayType::Block)
                .margin(sides(0., 0., 0., 4.)),
        );
    }

    // Title line (with optional unread badge prefix and nerd font icon)
    let base_title = if let Some(agent) = &entry.agent {
        agent_card_heading(entry, agent, milliseconds)
    } else if let Some(icon) = entry
        .foreground_process_name
        .as_deref()
        .and_then(process_icon)
    {
        format!("{} {}", icon, entry.title)
    } else {
        entry.title.clone()
    };
    // Agent-generated tab titles can be long; truncate before appending
    // the emoji suffix so the emoji (and unread badge) stay visible.
    let reserved_cols =
        if entry.emoji.is_some() { 3 } else { 0 } + if entry.unread_count > 0 { 4 } else { 0 };
    let base_title = truncate_to_cells(&base_title, text_cols.saturating_sub(reserved_cols));
    let title_text = match entry.emoji.as_deref() {
        Some(emoji) => format!("{} {}", base_title, emoji),
        None => base_title,
    };

    let mut title_parts: Vec<Element> = vec![];
    if entry.unread_count > 0 {
        let count_text = if entry.unread_count > 9 {
            "9+".to_string()
        } else {
            entry.unread_count.to_string()
        };
        // Filled, unlike the rest of the sidebar's 1px lines: unread
        // notifications are what the sidebar most needs to make obvious.
        title_parts.push(
            Element::new(font, ElementContent::Text(count_text))
                .colors(ElementColors {
                    border: BorderColor::default(),
                    bg: theme.accent.into(),
                    text: LinearRgba::with_srgba(255, 255, 255, 255).into(),
                })
                .padding(sides(7., 7., 0., 0.))
                .vertical_align(VerticalAlign::Middle)
                .margin(sides(0., 6., 0., 0.)),
        );
    }
    title_parts.push(text_element_fg(font, &title_text, title_color));

    card_children.push(
        Element::new(font, ElementContent::Children(title_parts))
            .display(DisplayType::Block)
            .colors(ElementColors {
                border: BorderColor::default(),
                bg: InheritableColor::Inherited,
                text: InheritableColor::Inherited,
            }),
    );

    // Body lines — use body_font for preview/status, mono_font for meta/path
    let body_lines = sidebar_entry_body_lines(entry, text_cols, mono_cols);
    for line in &body_lines {
        let (line_font, fg) = match line.style {
            SidebarLineStyle::Preview => (body_font, theme.muted),
            SidebarLineStyle::Meta | SidebarLineStyle::Secondary => (mono_font, theme.muted),
            SidebarLineStyle::PullRequest(status) => {
                (mono_font, sidebar_pull_request_color(status, theme))
            }
            SidebarLineStyle::StatusIndicator(status) => {
                (body_font, sidebar_status_color(status, theme))
            }
        };
        card_children.push(
            text_element_fg(line_font, &line.text, fg)
                .display(DisplayType::Block)
                .margin(sides(0., 0., 2., 0.)),
        );
    }

    let border_color = if is_active {
        all_borders(accent)
    } else {
        all_borders(LinearRgba::TRANSPARENT)
    };
    let hover_colors = (!is_active).then(|| ElementColors {
        border: all_borders(LinearRgba::TRANSPARENT),
        bg: match custom_accent {
            Some(accent) => tint_linear(theme.card_hover, accent, 0.18),
            None => theme.card_hover,
        }
        .into(),
        text: InheritableColor::Inherited,
    });

    Element::new(font, ElementContent::Children(card_children))
        .display(DisplayType::Block)
        .item_type(UIItemType::SidebarWorkspace(entry.name.clone()))
        .min_width(Some(px(content_width.max(1.0))))
        .max_width(Some(px(
            content_width.max(1.0) + 2.0 * (CARD_PAD_X + CARD_BORDER)
        )))
        .padding(sides(CARD_PAD_X, CARD_PAD_X, CARD_PAD_Y, CARD_PAD_Y + 1.0))
        .border(BoxDimension::new(px(CARD_BORDER)))
        .colors(ElementColors {
            border: border_color,
            bg: card_bg.into(),
            text: InheritableColor::Inherited,
        })
        .hover_colors(hover_colors)
}

/// A group's header row: swatch, name, member count; on the right the
/// "+" button, the chevron and, when collapsed, what needs attention.
fn build_group_header(
    font: &Rc<LoadedFont>,
    body_font: &Rc<LoadedFont>,
    mono_font: &Rc<LoadedFont>,
    group: &WorkspaceGroup,
    members: &[WorkspaceEntry],
    text_cols: usize,
    content_width: f32,
    theme: &SidebarTheme,
) -> Element {
    let color = group_color(group, theme);
    let swatch_fill = if group.collapsed {
        group_band(theme)
    } else {
        color
    };
    let swatch = spacer(font, SWATCH, SWATCH, swatch_fill)
        .border(BoxDimension::new(px(1.)))
        .colors(ElementColors {
            border: all_borders(color),
            bg: swatch_fill.into(),
            text: InheritableColor::Inherited,
        })
        .vertical_align(VerticalAlign::Middle)
        .margin(sides(0., 12., 0., 0.));

    let count = members.len().to_string();
    let name = truncate_to_cells(&group.name, text_cols.saturating_sub(count.len() + 8));
    let mut kids = vec![
        swatch,
        text_element_fg(font, &name, theme.text).vertical_align(VerticalAlign::Middle),
        text_element_fg(mono_font, &count, theme.muted)
            .vertical_align(VerticalAlign::Middle)
            .margin(sides(10., 0., 0., 0.)),
    ];

    // Floats are placed right to left in this order.
    kids.push(
        text_element_fg(body_font, "+", theme.muted)
            .float(Float::Right)
            .vertical_align(VerticalAlign::Middle)
            .item_type(UIItemType::SidebarGroupAdd(group.id.clone()))
            .padding(sides(10., 10., 2., 2.))
            .hover_colors(Some(ElementColors {
                border: BorderColor::default(),
                bg: LinearRgba::with_srgba(255, 255, 255, 25).into(),
                text: theme.text.into(),
            })),
    );
    let chevron = if group.collapsed {
        "\u{25B8}"
    } else {
        "\u{25BE}"
    }; // ▸ ▾
    kids.push(
        text_element_fg(body_font, chevron, theme.muted)
            .float(Float::Right)
            .vertical_align(VerticalAlign::Middle)
            .padding(sides(8., 4., 0., 0.)),
    );
    if group.collapsed {
        let count_of = |status: AgentStatus| {
            members
                .iter()
                .filter(|e| e.agent.as_ref().is_some_and(|a| a.status == status))
                .count()
        };
        let summary = [AgentStatus::NeedsInput, AgentStatus::Working]
            .iter()
            .map(|&status| (status, count_of(status)))
            .filter(|(_, n)| *n > 0)
            .map(|(status, n)| (status, format!("{} {n}", agent_status_symbol(status))))
            .collect::<Vec<_>>();
        for (status, text) in summary.into_iter().rev() {
            kids.push(
                text_element_fg(body_font, &text, sidebar_status_color(status, theme))
                    .float(Float::Right)
                    .vertical_align(VerticalAlign::Middle)
                    .padding(sides(10., 0., 0., 0.)),
            );
        }
    }

    let pad_left = RAIL_X - (SWATCH / 2.0).floor();
    // Full width, so the floats sit at the right edge.
    let inner = (content_width - pad_left - CARD_MARGIN_X).max(1.0);
    Element::new(font, ElementContent::Children(kids))
        .display(DisplayType::Block)
        .item_type(UIItemType::SidebarGroup(group.id.clone()))
        .min_width(Some(px(inner)))
        .padding(sides(pad_left, CARD_MARGIN_X, 16., 7.))
        .colors(ElementColors {
            border: BorderColor::default(),
            bg: InheritableColor::Inherited,
            text: InheritableColor::Inherited,
        })
        .hover_colors(Some(ElementColors {
            border: BorderColor::default(),
            bg: LinearRgba::with_srgba(255, 255, 255, 10).into(),
            text: InheritableColor::Inherited,
        }))
}

/// A group's background: halfway between the sidebar's and a hovered card's.
fn group_band(theme: &SidebarTheme) -> LinearRgba {
    tint_linear(theme.bg, theme.card_hover, 0.5)
}

fn group_color(group: &WorkspaceGroup, theme: &SidebarTheme) -> LinearRgba {
    group
        .color
        .as_deref()
        .map(hex_to_linear)
        .unwrap_or(theme.accent)
}

/// Period of one sidebar spinner frame.
const SPINNER_FRAME_MS: u128 = 120;

/// Layout inputs for the sidebar.  When none of these change between frames,
/// the previous layout is rendered again as is.
#[derive(Debug, Clone, PartialEq)]
struct SidebarRenderKey {
    entries: Vec<WorkspaceEntry>,
    groups: Vec<WorkspaceGroup>,
    origin_x: f32,
    origin_y: f32,
    content_width: f32,
    scrollable_height: f32,
    new_ws_button_height: f32,
    dpi: usize,
    /// Which spinner frame is showing, while any card animates.
    spinner_frame: Option<u128>,
    config_generation: usize,
    /// Bumped when fallback fonts arrive; glyphs may then resolve differently.
    shape_generation: usize,
}

/// The sidebar's laid-out element trees, kept between frames.
///
/// Laying the sidebar out shapes every card's text.  Rendering it is a walk
/// that emits quads, and is all that has to happen per frame.
#[derive(Debug, Clone)]
pub struct SidebarRenderCache {
    key: SidebarRenderKey,
    /// Toolbar and cards, currently shifted up by `content_scroll`.
    content: ComputedElement,
    content_height: f32,
    content_scroll: f32,
    /// The fixed "New workspace" button, at its final position.
    button: ComputedElement,
}

impl crate::TermWindow {
    pub fn paint_sidebar(&mut self, layers: &mut TripleLayerQuadAllocator) -> anyhow::Result<()> {
        let sidebar_width = self.sidebar_pixel_width();
        if sidebar_width <= 0.0 {
            return Ok(());
        }

        let border = self.get_os_border();
        let sidebar_x = border.left.get() as f32;
        let sidebar_y = border.top.get() as f32;
        let sidebar_height =
            self.dimensions.pixel_height as f32 - sidebar_y - border.bottom.get() as f32;

        if sidebar_height <= 0.0 {
            return Ok(());
        }

        let handle_width = 6.0_f32;
        let theme = SidebarTheme::from_config(&self.config.sidebar.colors);

        // Background fill (layer 0)
        self.filled_rectangle(
            layers,
            0,
            euclid::rect(sidebar_x, sidebar_y, sidebar_width, sidebar_height),
            theme.bg,
        )?;

        // Right edge separator (layer 2)
        self.filled_rectangle(
            layers,
            2,
            euclid::rect(
                sidebar_x + sidebar_width - 1.0,
                sidebar_y,
                1.0,
                sidebar_height,
            ),
            theme.separator,
        )?;

        // Resize handle hit region
        self.ui_items.push(UIItem {
            x: (sidebar_x + sidebar_width - handle_width) as usize,
            y: sidebar_y as usize,
            width: handle_width as usize,
            height: sidebar_height as usize,
            item_type: UIItemType::SidebarResizeHandle,
        });

        let entries = self.sidebar_entries();
        let animating = entries
            .iter()
            .any(|entry| entry.agent.as_ref().is_some_and(uses_sidebar_spinner));
        if animating {
            self.update_next_frame_time(Some(
                Instant::now() + Duration::from_millis(SPINNER_FRAME_MS as u64),
            ));
        }

        // Reserve space at the bottom for the fixed "New workspace" button
        let new_ws_button_height = 40.0_f32;
        let scrollable_height = (sidebar_height - new_ws_button_height).max(0.0);
        let content_width = sidebar_width - handle_width;

        let key = SidebarRenderKey {
            entries,
            groups: self.sidebar.workspace_configs.groups.clone(),
            origin_x: sidebar_x,
            origin_y: sidebar_y,
            content_width,
            scrollable_height,
            new_ws_button_height,
            dpi: self.dimensions.dpi,
            spinner_frame: animating.then(|| self.created.elapsed().as_millis() / SPINNER_FRAME_MS),
            config_generation: self.config.generation(),
            shape_generation: self.shape_generation,
        };
        let stale = self
            .sidebar
            .render_cache
            .as_ref()
            .map_or(true, |cache| cache.key != key);
        if stale {
            let cache = self.layout_sidebar(key, &theme)?;
            self.sidebar.render_cache = Some(cache);
        }

        // Clamp scroll offset: content height minus visible height, minimum 0
        let content_height = self
            .sidebar
            .render_cache
            .as_ref()
            .map_or(0.0, |cache| cache.content_height);
        let max_scroll = (content_height - scrollable_height).max(0.0);
        self.sidebar.scroll_offset = self.sidebar.scroll_offset.clamp(0.0, max_scroll);
        let scroll_offset = self.sidebar.scroll_offset;

        let cache = self
            .sidebar
            .render_cache
            .as_mut()
            .expect("sidebar layout is ensured above");
        // Scrolling moves the cached tree rather than laying it out again.
        if cache.content_scroll != scroll_offset {
            cache
                .content
                .translate(euclid::vec2(0.0, cache.content_scroll - scroll_offset));
            cache.content_scroll = scroll_offset;
        }

        let gl_state = self.render_state.as_ref().unwrap();
        let cache = self
            .sidebar
            .render_cache
            .as_ref()
            .expect("sidebar layout is ensured above");
        self.render_element(&cache.content, gl_state, None)?;

        // Background hit region FIRST (lowest priority — pushed before card items)
        // Hit-testing iterates in reverse, so items pushed later win.
        self.ui_items.push(UIItem {
            x: sidebar_x as usize,
            y: sidebar_y as usize,
            width: content_width as usize,
            height: sidebar_height as usize,
            item_type: UIItemType::SidebarBackground,
        });
        // Card + button UI items on top (higher priority for clicks)
        self.ui_items.extend(cache.content.ui_items());

        self.render_element(&cache.button, gl_state, None)?;
        self.ui_items.extend(cache.button.ui_items());

        Ok(())
    }

    /// Lay the sidebar out: toolbar, workspace cards and the fixed button.
    ///
    /// This shapes every card's text, so it runs only when `key` changed.
    fn layout_sidebar(
        &self,
        key: SidebarRenderKey,
        theme: &SidebarTheme,
    ) -> anyhow::Result<SidebarRenderCache> {
        let content_width = key.content_width;
        let scrollable_height = key.scrollable_height;

        // Title: bold Roboto 12pt. Body: regular Roboto 11pt. Meta: terminal mono font 10pt.
        let font = self.fonts.title_font()?;
        let body_font = self.fonts.sidebar_body_font()?;
        let mono_font = self.fonts.sidebar_meta_font()?;
        let metrics = RenderMetrics::with_font_metrics(&font.metrics());
        // Text width inside cards: top-level cards sit between margins;
        // group members also give up the rail's indent and tick.
        let card_inside = 2.0 * (CARD_PAD_X + CARD_BORDER);
        let top_content = (content_width - 2.0 * CARD_MARGIN_X - card_inside).max(1.0);
        let member_content =
            (content_width - RAIL_X - 1.0 - TICK_WIDTH - CARD_MARGIN_X - card_inside).max(1.0);
        let text_width = top_content;
        // The body font is proportional (Roboto) so cell_size.width is the
        // widest glyph. Average character width is ~55% of that for Latin text.
        let body_metrics = RenderMetrics::with_font_metrics(&body_font.metrics());
        let avg_char_width = body_metrics.cell_size.width as f32 * 0.55;
        let cols_for = |w: f32| (w / avg_char_width).floor().max(1.0) as usize;
        let text_cols = cols_for(text_width);
        let member_text_cols = cols_for(member_content);
        // Mono font has fixed-width characters — use cell_size directly
        let mono_metrics = RenderMetrics::with_font_metrics(&mono_font.metrics());
        let mono_cols_for =
            |w: f32| (w / mono_metrics.cell_size.width as f32).floor().max(1.0) as usize;
        let mono_cols = mono_cols_for(text_width);
        let member_mono_cols = mono_cols_for(member_content);

        // Build Element tree
        let mut root_children: Vec<Element> = vec![];

        // Toolbar row: [+] [bell] [split-h] [split-v]
        let toolbar_button =
            |font: &Rc<LoadedFont>, label: &str, item_type: UIItemType| -> Element {
                Element::new(font, ElementContent::Text(label.to_string()))
                    .item_type(item_type)
                    .colors(ElementColors {
                        border: BorderColor::default(),
                        bg: InheritableColor::Inherited,
                        text: theme.muted.into(),
                    })
                    .hover_colors(Some(ElementColors {
                        border: BorderColor::default(),
                        bg: LinearRgba::with_srgba(255, 255, 255, 25).into(),
                        text: theme.text.into(),
                    }))
                    .padding(BoxDimension {
                        left: Dimension::Pixels(6.),
                        right: Dimension::Pixels(6.),
                        top: Dimension::Pixels(4.),
                        bottom: Dimension::Pixels(4.),
                    })
            };

        let toolbar_items: Vec<Element> = vec![
            toolbar_button(&font, "\u{25EB}", UIItemType::SidebarSplitHorizontal), // ◫ split left|right
            toolbar_button(&font, "\u{229F}", UIItemType::SidebarSplitVertical), // ⊟ split top/bottom
            toolbar_button(&font, "\u{21BB}", UIItemType::SidebarResumeAgents),  // ↻ resume agents
        ];

        root_children.push(
            Element::new(&font, ElementContent::Children(toolbar_items))
                .display(DisplayType::Block)
                .padding(BoxDimension {
                    left: Dimension::Pixels(8.),
                    right: Dimension::Pixels(8.),
                    top: Dimension::Pixels(6.),
                    bottom: Dimension::Pixels(4.),
                })
                .border(BoxDimension {
                    left: Dimension::Pixels(0.),
                    right: Dimension::Pixels(0.),
                    top: Dimension::Pixels(0.),
                    bottom: Dimension::Pixels(1.),
                })
                .colors(ElementColors {
                    border: BorderColor {
                        top: LinearRgba::TRANSPARENT,
                        bottom: theme.separator,
                        left: LinearRgba::TRANSPARENT,
                        right: LinearRgba::TRANSPARENT,
                    },
                    bg: InheritableColor::Inherited,
                    text: InheritableColor::Inherited,
                }),
        );

        // Workspace cards, with each group's header and rail
        let tick_top =
            (CARD_MARGIN_Y + CARD_BORDER + CARD_PAD_Y + metrics.cell_size.height as f32 / 2.0)
                .round();
        let milliseconds = key.spinner_frame.unwrap_or(0) * SPINNER_FRAME_MS;
        let entries = &key.entries;
        let mut i = 0;
        while i < entries.len() {
            let entry = &entries[i];
            let group = entry
                .group
                .as_deref()
                .and_then(|id| key.groups.iter().find(|g| g.id == id));
            let Some(group) = group else {
                root_children.push(
                    build_card_element(
                        &font,
                        &body_font,
                        &mono_font,
                        entry,
                        text_cols,
                        mono_cols,
                        top_content,
                        theme.bg,
                        theme,
                        milliseconds,
                    )
                    .margin(sides(
                        CARD_MARGIN_X,
                        CARD_MARGIN_X,
                        CARD_MARGIN_Y,
                        CARD_MARGIN_Y,
                    )),
                );
                i += 1;
                continue;
            };

            let len = entries[i..]
                .iter()
                .take_while(|e| e.group.as_deref() == Some(group.id.as_str()))
                .count();
            let members = &entries[i..i + len];
            i += len;

            let band = group_band(theme);
            let mut group_children = vec![build_group_header(
                &font,
                &body_font,
                &mono_font,
                group,
                members,
                text_cols,
                content_width,
                theme,
            )];

            // A collapsed group still shows the workspace you're in.
            let rail = tint_linear(theme.bg, group_color(group, theme), 0.45);
            let rows: Vec<Element> = members
                .iter()
                .filter(|e| !group.collapsed || e.is_active)
                .map(|entry| {
                    let tick_color = if entry.is_active {
                        entry
                            .accent_color
                            .as_deref()
                            .map(hex_to_linear)
                            .unwrap_or(theme.accent)
                    } else {
                        rail
                    };
                    // Level with the middle of the card's title line.
                    let tick = spacer(&font, TICK_WIDTH, 1.0, tick_color)
                        .margin(sides(0., 0., tick_top, 0.));
                    let card = build_card_element(
                        &font,
                        &body_font,
                        &mono_font,
                        entry,
                        member_text_cols,
                        member_mono_cols,
                        member_content,
                        band,
                        theme,
                        milliseconds,
                    )
                    .display(DisplayType::Inline)
                    .margin(sides(
                        0.,
                        CARD_MARGIN_X,
                        CARD_MARGIN_Y,
                        CARD_MARGIN_Y,
                    ));
                    Element::new(&font, ElementContent::Children(vec![tick, card]))
                        .display(DisplayType::Block)
                })
                .collect();
            if !rows.is_empty() {
                group_children.push(
                    Element::new(&font, ElementContent::Children(rows))
                        .display(DisplayType::Block)
                        .margin(sides(RAIL_X, 0., 0., 6.))
                        .border(sides(1., 0., 0., 0.))
                        .colors(ElementColors {
                            border: BorderColor {
                                left: rail,
                                top: LinearRgba::TRANSPARENT,
                                right: LinearRgba::TRANSPARENT,
                                bottom: LinearRgba::TRANSPARENT,
                            },
                            bg: InheritableColor::Inherited,
                            text: InheritableColor::Inherited,
                        }),
                );
            }
            // The group's band, full width; groups next to each other keep a
            // strip of the sidebar between them.
            root_children.push(
                Element::new(&font, ElementContent::Children(group_children))
                    .display(DisplayType::Block)
                    .min_width(Some(px(content_width.max(1.0))))
                    .margin(sides(0., 0., CARD_MARGIN_Y, CARD_MARGIN_Y))
                    .colors(ElementColors {
                        border: BorderColor::default(),
                        bg: band.into(),
                        text: InheritableColor::Inherited,
                    }),
            );
        }

        let root = Element::new(&font, ElementContent::Children(root_children))
            .display(DisplayType::Block)
            .min_width(Some(Dimension::Pixels(content_width.max(1.0))))
            .min_height(Some(Dimension::Pixels(scrollable_height)))
            .colors(ElementColors {
                border: BorderColor::default(),
                bg: theme.bg.into(),
                text: theme.text.into(),
            });

        let gl_state = self.render_state.as_ref().unwrap();
        let mut content = self.compute_element(
            &LayoutContext {
                height: DimensionContext {
                    dpi: key.dpi as f32,
                    pixel_max: scrollable_height,
                    pixel_cell: metrics.cell_size.height as f32,
                },
                width: DimensionContext {
                    dpi: key.dpi as f32,
                    pixel_max: content_width,
                    pixel_cell: metrics.cell_size.width as f32,
                },
                bounds: euclid::rect(0., 0., content_width.max(1.0), scrollable_height),
                metrics: &metrics,
                gl_state,
                zindex: 10,
            },
            &root,
        )?;
        let content_height = content.bounds.height();
        content.translate(euclid::vec2(key.origin_x, key.origin_y));

        // "New workspace" button — fixed at the bottom of the sidebar (not scrollable)
        let new_ws_label =
            Element::new(&font, ElementContent::Text("+  New workspace".to_string()))
                .colors(ElementColors {
                    border: BorderColor::default(),
                    bg: InheritableColor::Inherited,
                    text: theme.muted.into(),
                })
                .hover_colors(Some(ElementColors {
                    border: BorderColor::default(),
                    bg: InheritableColor::Inherited,
                    text: theme.text.into(),
                }))
                .item_type(UIItemType::SidebarNewWorkspace);

        let new_ws_hint = text_element_fg(&mono_font, "\u{2318}\u{21E7}N", theme.muted)
            .float(Float::Right)
            .vertical_align(VerticalAlign::Middle);
        let new_ws_button = Element::new(
            &font,
            ElementContent::Children(vec![new_ws_label, new_ws_hint]),
        )
        .display(DisplayType::Block)
        .min_width(Some(Dimension::Pixels(content_width.max(1.0))))
        .padding(BoxDimension {
            left: Dimension::Pixels(14.),
            right: Dimension::Pixels(14.),
            top: Dimension::Pixels(10.),
            bottom: Dimension::Pixels(10.),
        })
        .border(BoxDimension {
            left: Dimension::Pixels(0.),
            right: Dimension::Pixels(0.),
            top: Dimension::Pixels(1.),
            bottom: Dimension::Pixels(0.),
        })
        .colors(ElementColors {
            border: BorderColor {
                top: theme.separator,
                bottom: LinearRgba::TRANSPARENT,
                left: LinearRgba::TRANSPARENT,
                right: LinearRgba::TRANSPARENT,
            },
            bg: theme.bg.into(),
            text: InheritableColor::Inherited,
        })
        .hover_colors(Some(ElementColors {
            border: BorderColor {
                top: theme.separator,
                bottom: LinearRgba::TRANSPARENT,
                left: LinearRgba::TRANSPARENT,
                right: LinearRgba::TRANSPARENT,
            },
            bg: LinearRgba::with_srgba(255, 255, 255, 15).into(),
            text: InheritableColor::Inherited,
        }))
        .item_type(UIItemType::SidebarNewWorkspace);

        let button_y = key.origin_y + scrollable_height;

        let mut button = self.compute_element(
            &LayoutContext {
                height: DimensionContext {
                    dpi: key.dpi as f32,
                    pixel_max: key.new_ws_button_height,
                    pixel_cell: metrics.cell_size.height as f32,
                },
                width: DimensionContext {
                    dpi: key.dpi as f32,
                    pixel_max: content_width,
                    pixel_cell: metrics.cell_size.width as f32,
                },
                bounds: euclid::rect(0., 0., content_width.max(1.0), key.new_ws_button_height),
                metrics: &metrics,
                gl_state,
                zindex: 11,
            },
            &new_ws_button,
        )?;
        button.translate(euclid::vec2(key.origin_x, button_y));

        Ok(SidebarRenderCache {
            key,
            content,
            content_height,
            content_scroll: 0.0,
            button,
        })
    }
}

fn truncate_to_cells(text: &str, cols: usize) -> String {
    if text.chars().count() <= cols {
        return text.to_string();
    }
    if cols <= 3 {
        return text.chars().take(cols).collect();
    }

    let mut truncated = text
        .chars()
        .take(cols.saturating_sub(3))
        .collect::<String>();
    truncated.push_str("...");
    truncated
}

fn wrap_text_to_cells(text: &str, cols: usize, max_lines: usize) -> Vec<String> {
    if text.is_empty() || cols == 0 || max_lines == 0 {
        return vec![];
    }

    let words: Vec<&str> = text.split_whitespace().collect();
    if words.is_empty() {
        return vec![];
    }

    let mut lines = vec![];
    let mut current = String::new();

    for word in words {
        let candidate = if current.is_empty() {
            word.to_string()
        } else {
            format!("{current} {word}")
        };

        if candidate.chars().count() <= cols {
            current = candidate;
            continue;
        }

        if current.is_empty() {
            lines.push(truncate_to_cells(word, cols));
            continue;
        }

        lines.push(current);
        current = word.to_string();
    }

    if !current.is_empty() {
        lines.push(current);
    }

    if lines.len() <= max_lines {
        return lines;
    }

    let mut visible = lines[..max_lines.saturating_sub(1)].to_vec();
    let remaining = lines[max_lines - 1..].join(" ");
    visible.push(truncate_to_cells(&remaining, cols));
    visible
}

fn sidebar_pull_request_color(
    status: WorkspacePullRequestStatus,
    theme: &SidebarTheme,
) -> LinearRgba {
    match status {
        WorkspacePullRequestStatus::Open => theme.pr_open,
        WorkspacePullRequestStatus::Merged => theme.pr_merged,
        WorkspacePullRequestStatus::Closed => theme.pr_closed,
    }
}

#[cfg(test)]
mod test {
    use super::{
        agent_card_heading, agent_card_title, agent_type_icon, format_listening_ports,
        hex_to_linear, sidebar_entry_body_lines, sidebar_pull_request_text, tint_linear,
        wrap_text_to_cells, SidebarLine, SidebarLineStyle,
    };
    use crate::termwindow::sidebar::{
        AgentInfo, AgentStatus, AgentType, WorkspaceEntry, WorkspacePullRequest,
        WorkspacePullRequestStatus,
    };
    use std::path::Path;
    use window::color::LinearRgba;

    fn approx(a: f32, b: f32) {
        assert!(
            (a - b).abs() < 1e-4,
            "expected {a} ≈ {b}, diff={}",
            (a - b).abs()
        );
    }

    fn assert_rgba_eq(actual: LinearRgba, expected: LinearRgba) {
        approx(actual.0, expected.0);
        approx(actual.1, expected.1);
        approx(actual.2, expected.2);
        approx(actual.3, expected.3);
    }

    #[test]
    fn tint_linear_t_zero_returns_bg() {
        let bg = LinearRgba(0.1, 0.2, 0.3, 1.0);
        let accent = LinearRgba(0.9, 0.8, 0.7, 1.0);
        assert_rgba_eq(tint_linear(bg, accent, 0.0), bg);
    }

    #[test]
    fn tint_linear_t_one_returns_accent() {
        let bg = LinearRgba(0.1, 0.2, 0.3, 1.0);
        let accent = LinearRgba(0.9, 0.8, 0.7, 1.0);
        assert_rgba_eq(tint_linear(bg, accent, 1.0), accent);
    }

    #[test]
    fn tint_linear_midpoint_is_average() {
        let bg = LinearRgba(0.0, 0.0, 0.0, 1.0);
        let accent = LinearRgba(1.0, 0.5, 0.25, 1.0);
        let mid = tint_linear(bg, accent, 0.5);
        assert_rgba_eq(mid, LinearRgba(0.5, 0.25, 0.125, 1.0));
    }

    #[test]
    fn tint_linear_inactive_card_t_018_pulls_toward_accent() {
        // The inactive-card mix uses t = 0.18; the result should be closer to
        // bg than to accent but visibly tinted.
        let bg = LinearRgba(0.0, 0.0, 0.0, 1.0);
        let accent = LinearRgba(1.0, 0.0, 0.0, 1.0);
        let result = tint_linear(bg, accent, 0.18);
        approx(result.0, 0.18);
        approx(result.1, 0.0);
        approx(result.2, 0.0);
        approx(result.3, 1.0);
    }

    #[test]
    fn tint_linear_hover_t_028_stronger_than_inactive() {
        // The hover mix (0.28) should be more saturated than the inactive
        // mix (0.18), so the accent channel should be larger.
        let bg = LinearRgba(0.0, 0.0, 0.0, 1.0);
        let accent = LinearRgba(1.0, 0.0, 0.0, 1.0);
        let inactive = tint_linear(bg, accent, 0.18);
        let hover = tint_linear(bg, accent, 0.28);
        assert!(
            hover.0 > inactive.0,
            "hover red channel ({}) should exceed inactive ({})",
            hover.0,
            inactive.0
        );
    }

    #[test]
    fn tint_linear_preserves_alpha_when_equal() {
        let bg = LinearRgba(0.1, 0.2, 0.3, 0.5);
        let accent = LinearRgba(0.9, 0.8, 0.7, 0.5);
        let result = tint_linear(bg, accent, 0.4);
        approx(result.3, 0.5);
    }

    #[test]
    fn tint_linear_no_op_when_bg_equals_accent() {
        let bg = LinearRgba(0.4, 0.4, 0.4, 1.0);
        for t in [0.0, 0.18, 0.28, 0.5, 1.0] {
            assert_rgba_eq(tint_linear(bg, bg, t), bg);
        }
    }

    #[test]
    fn hex_to_linear_round_trips_via_tint() {
        // hex_to_linear and tint_linear are the two helpers used by the
        // shaded-card pipeline; verify they compose without panicking and
        // produce a finite result for a representative accent.
        let bg = LinearRgba(0.18, 0.18, 0.21, 1.0);
        let accent = hex_to_linear("#ff6b6b");
        let result = tint_linear(bg, accent, 0.18);
        assert!(result.0.is_finite() && result.1.is_finite() && result.2.is_finite());
        // The result should land between bg and accent on each channel
        assert!(result.0 > bg.0);
        assert!(result.0 < accent.0);
    }

    #[test]
    fn listening_ports_are_compact() {
        assert_eq!(
            format_listening_ports(&[3000, 5173, 8080, 9000]),
            Some("\u{f0ac} :3000, :5173, :8080 +1".to_string())
        );
    }

    #[test]
    fn no_preview_when_agent_is_none() {
        let entry = WorkspaceEntry {
            name: "alpha".to_string(),
            title: "Claude Code".to_string(),
            cwd: Some("wezmux".to_string()),
            cwd_path: Some(Path::new("/tmp/wezmux").to_path_buf()),
            git_branch: Some("main".to_string()),
            git_dirty: true,
            listening_ports: vec![3000],
            pull_request: Some(WorkspacePullRequest {
                number: 704,
                status: WorkspacePullRequestStatus::Open,
            }),
            latest_notification: Some(
                "Confirms it the file in the bucket is truncated unexpectedly".to_string(),
            ),
            unread_count: 1,
            tab_count: 2,
            pane_count: 4,
            is_active: false,
            is_hovered: false,
            agent: None,
            foreground_process_name: None,
            accent_color: None,
            emoji: None,
            display_name: None,
            group: None,
        };

        // When no agent is running, stale notification previews are suppressed.
        assert_eq!(
            sidebar_entry_body_lines(&entry, 28, 28),
            vec![
                SidebarLine {
                    text: "\u{e0a0} main* \u{2022} /tmp/wezmux".to_string(),
                    style: SidebarLineStyle::Meta,
                },
                SidebarLine {
                    text: "\u{f407} PR #704 open".to_string(),
                    style: SidebarLineStyle::PullRequest(WorkspacePullRequestStatus::Open),
                },
                SidebarLine {
                    text: "\u{f0ac} :3000".to_string(),
                    style: SidebarLineStyle::Secondary,
                }
            ]
        );
    }

    #[test]
    fn wrap_text_to_cells_adds_ellipsis_when_truncated() {
        assert_eq!(
            wrap_text_to_cells("alpha beta gamma delta epsilon", 12, 2),
            vec!["alpha beta".to_string(), "gamma del...".to_string()]
        );
    }

    #[test]
    fn pull_request_text_is_compact() {
        assert_eq!(
            sidebar_pull_request_text(&WorkspacePullRequest {
                number: 680,
                status: WorkspacePullRequestStatus::Merged,
            }),
            "\u{f419} PR #680 merged".to_string()
        );
    }

    fn agent_entry(title: &str, foreground: Option<&str>) -> WorkspaceEntry {
        WorkspaceEntry {
            name: "alpha".to_string(),
            title: title.to_string(),
            cwd: None,
            cwd_path: None,
            git_branch: None,
            git_dirty: false,
            listening_ports: vec![],
            pull_request: None,
            latest_notification: None,
            unread_count: 0,
            tab_count: 1,
            pane_count: 1,
            is_active: false,
            is_hovered: false,
            agent: Some(AgentInfo {
                agent_type: AgentType::ClaudeCode,
                display_name: "Claude Code".to_string(),
                conversation_title: None,
                status: AgentStatus::Idle,
                status_message: None,
                subagent_count: 0,
                background_tasks_count: 0,
                session_crons_count: 0,
            }),
            foreground_process_name: foreground.map(|s| s.to_string()),
            accent_color: None,
            emoji: None,
            display_name: None,
            group: None,
        }
    }

    #[test]
    fn agent_card_title_preserves_generated_tab_title() {
        let entry = agent_entry("\u{2733} Figure 26b missing x axis", Some("node"));
        let agent = entry.agent.as_ref().unwrap();
        assert_eq!(
            agent_card_heading(&entry, agent, 0),
            "\u{2733} Figure 26b missing x axis"
        );
    }

    #[test]
    fn agent_card_title_falls_back_when_generic() {
        for (title, foreground) in [
            ("", None),                        // no title at all
            ("alpha", None),                   // workspace-name fallback
            ("wezterm", None),                 // default pane title
            ("Claude Code", None),             // agent name echoed back
            ("claude", Some("claude")),        // foreground process name
            ("node", Some("node")),            // process fallback title
            ("\u{2733} claude", Some("node")), // glyph + single word
        ] {
            let entry = agent_entry(title, foreground);
            let agent = entry.agent.as_ref().unwrap();
            assert_eq!(
                agent_card_title(&entry, agent),
                "Claude Code",
                "title {title:?} should fall back to the agent name"
            );
        }
    }
    #[test]
    fn agent_card_title_preserves_omp_run_state_prefix() {
        for title in [
            "\u{03C0} > Create PR follow-up",
            "\u{03C0} \u{280B} Create PR follow-up",
            "\u{03C0} ! Create PR follow-up",
            "\u{03C0}: Create PR follow-up",
        ] {
            let mut entry = agent_entry(title, Some("omp"));
            let agent = entry.agent.as_mut().unwrap();
            agent.agent_type = AgentType::Omp;
            agent.display_name = "Oh My Pi".to_string();

            assert_eq!(
                agent_card_heading(&entry, entry.agent.as_ref().unwrap(), 0),
                title
            );
        }
    }

    #[test]
    fn codex_card_title_uses_conversation_title_instead_of_tab_title() {
        let mut entry = agent_entry("codex — wezterm-gui", Some("codex"));
        let agent = entry.agent.as_mut().unwrap();
        agent.agent_type = AgentType::Codex;
        agent.display_name = "Codex".to_string();
        agent.conversation_title = Some("Use Codex conversation titles".to_string());

        assert_eq!(
            agent_card_heading(&entry, entry.agent.as_ref().unwrap(), 0),
            "Use Codex conversation titles"
        );
    }

    #[test]
    fn codex_card_title_does_not_fall_back_to_tab_title() {
        let mut entry = agent_entry("codex — wezterm-gui", Some("codex"));
        let agent = entry.agent.as_mut().unwrap();
        agent.agent_type = AgentType::Codex;
        agent.display_name = "Codex".to_string();

        assert_eq!(
            agent_card_heading(&entry, entry.agent.as_ref().unwrap(), 0),
            "\u{2731} Codex"
        );
    }

    #[test]
    fn working_codex_and_claude_headings_animate() {
        for agent_type in [
            AgentType::Codex,
            AgentType::ClaudeCode,
            AgentType::Antigravity,
        ] {
            let mut entry = agent_entry("✳ Fix session restore", Some("node"));
            let agent = entry.agent.as_mut().unwrap();
            agent.agent_type = agent_type;
            agent.conversation_title = Some("Fix session restore".to_string());
            agent.status = AgentStatus::Working;
            let agent = entry.agent.as_ref().unwrap();

            assert_eq!(
                agent_card_heading(&entry, agent, 0),
                "⠋ Fix session restore"
            );
            assert_eq!(
                agent_card_heading(&entry, agent, 120),
                "⠙ Fix session restore"
            );
        }
    }

    #[test]
    fn working_agent_without_a_title_still_animates() {
        let mut entry = agent_entry("claude", Some("claude"));
        entry.agent.as_mut().unwrap().status = AgentStatus::Working;
        assert_eq!(
            agent_card_heading(&entry, entry.agent.as_ref().unwrap(), 120),
            "⠙ Claude Code"
        );
    }

    #[test]
    fn sidebar_spinner_stops_when_agent_is_idle_or_needs_input() {
        for status in [
            AgentStatus::Idle,
            AgentStatus::NeedsInput,
            AgentStatus::Unknown,
        ] {
            let mut entry = agent_entry("✳ Fix session restore", Some("node"));
            entry.agent.as_mut().unwrap().status = status;
            let agent = entry.agent.as_ref().unwrap();
            assert!(!super::uses_sidebar_spinner(agent));
            assert_eq!(
                agent_card_heading(&entry, agent, 120),
                "✳ Fix session restore"
            );
        }
    }

    #[test]
    fn working_omp_keeps_its_own_spinner() {
        let mut entry = agent_entry("π ⠹ Fix session restore", Some("omp"));
        let agent = entry.agent.as_mut().unwrap();
        agent.agent_type = AgentType::Omp;
        agent.status = AgentStatus::Working;
        let agent = entry.agent.as_ref().unwrap();
        assert!(!super::uses_sidebar_spinner(agent));
        assert_eq!(
            agent_card_heading(&entry, agent, 120),
            "π ⠹ Fix session restore"
        );
    }

    #[test]
    fn agent_card_falls_back_to_notification_preview() {
        let entry = WorkspaceEntry {
            name: "alpha".to_string(),
            title: "Codex".to_string(),
            cwd: Some("wezmux".to_string()),
            cwd_path: Some(Path::new("/tmp/wezmux").to_path_buf()),
            git_branch: Some("main".to_string()),
            git_dirty: false,
            listening_ports: vec![],
            pull_request: None,
            latest_notification: Some("Running cargo build".to_string()),
            unread_count: 0,
            tab_count: 1,
            pane_count: 1,
            is_active: false,
            is_hovered: false,
            agent: Some(AgentInfo {
                agent_type: AgentType::Codex,
                display_name: "Codex".to_string(),
                conversation_title: None,
                status: AgentStatus::Working,
                status_message: None,
                subagent_count: 0,
                background_tasks_count: 0,
                session_crons_count: 0,
            }),
            foreground_process_name: None,
            accent_color: None,
            emoji: None,
            display_name: None,
            group: None,
        };

        assert_eq!(
            sidebar_entry_body_lines(&entry, 28, 28),
            vec![
                SidebarLine {
                    text: "Running cargo build".to_string(),
                    style: SidebarLineStyle::Preview,
                },
                SidebarLine {
                    text: "\u{25B6} Working".to_string(),
                    style: SidebarLineStyle::StatusIndicator(AgentStatus::Working),
                },
                SidebarLine {
                    text: "\u{e0a0} main \u{2022} /tmp/wezmux".to_string(),
                    style: SidebarLineStyle::Meta,
                }
            ]
        );
    }
    #[test]
    fn omp_uses_pi_agent_icon() {
        assert_eq!(agent_type_icon(AgentType::Omp), "\u{03C0}");
    }

    #[test]
    fn antigravity_card_title_uses_conversation_title_or_fallback() {
        let mut entry = agent_entry("agy — wezmux", Some("agy"));
        let agent = entry.agent.as_mut().unwrap();
        agent.agent_type = AgentType::Antigravity;
        agent.display_name = "Antigravity".to_string();

        assert_eq!(
            agent_card_heading(&entry, entry.agent.as_ref().unwrap(), 0),
            "\u{2726} Antigravity"
        );

        entry.agent.as_mut().unwrap().conversation_title =
            Some("Antigravity Workspace Previews".to_string());
        assert_eq!(
            agent_card_heading(&entry, entry.agent.as_ref().unwrap(), 0),
            "Antigravity Workspace Previews"
        );
    }
}
