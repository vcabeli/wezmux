## Project

**Wezmux** — a WezTerm fork that adds cmux-inspired workspace management for AI agent workflows.

Persistent sidebar showing per-workspace metadata (git branch, PR status, ports, agent status, notifications) and an OSC-based notification system with visual indicators (blue rings on panes, sidebar badges). Built for managing multiple AI coding agents in a single terminal window.

**Core value:** See at a glance which workspace needs attention — the sidebar and notification rings make it obvious where work is happening and where input is needed.

**Platform:** macOS only (Cocoa + CGL/Metal backend).

## Build & Run

```bash
make install          # Release build → /Applications/Wezmux.app
make bundle           # Release build → target/Wezmux.app (dev, no overwrite)
make build            # Debug build (fast iteration)
make test             # Uses cargo nextest if available, falls back to cargo test
cargo build -p wezterm-gui   # Build just the GUI binary (fastest rebuild)
cargo test -p mux            # Test a specific crate
```

**IMPORTANT:** Always build and run `wezterm-gui`, never `wezterm`. The `wezterm` binary has a stale launch path that doesn't pick up changes.

`make install` produces a full `.app` bundle with codesigned binary, hooks, and the `bin/claude` wrapper.

## Architecture Overview

### Wezmux additions to WezTerm

| Component | Files | Purpose |
|-----------|-------|---------|
| **Sidebar** | `wezterm-gui/src/termwindow/sidebar.rs`, `render/sidebar.rs` | State management, metadata gathering, rendering |
| **Agent status** | `mux/src/agent_status.rs` | State machine: Working/Idle/NeedsInput per pane |
| **Notifications** | `mux/src/notification.rs` | Dedup store with unread tracking, capped at 1000 |
| **OSC 7777** | `wezterm-escape-parser/src/osc.rs`, `term/src/terminal.rs` | Custom escape sequence for structured agent status |
| **Workspace config** | `wezterm-gui/src/termwindow/workspace_config.rs` | Per-workspace display name, accent color, ordering, sidebar groups |
| **Session persistence** | `mux/src/session.rs` | Save/restore workspaces, scrollback, sidebar cache |
| **Claude wrapper** | `bin/claude` | Auto-injects hooks into Claude Code via `--settings` |
| **Hook scripts** | `bin/hooks/on-*.sh` | Emit OSC 7777 + OSC 9 on agent lifecycle events |
| **PATH injection** | `mux/src/wezmux_zdotdir.rs` | Keeps `bin/` on PATH despite macOS `path_helper` |
| **Inline diagrams** | `wezterm-gui/src/termwindow/diagram.rs` | Draws Mermaid between `<wezmux_diagram>` tags in place of its source (`docs/inline-diagrams.md`) |
| **Inline math** | `wezterm-gui/src/termwindow/math.rs` | Draws LaTeX between `$…$` / `$$…$$` in place of its source, via RaTeX; shares diagram.rs's scan, cache and painting (`docs/inline-math.md`) |
| **Resume agents** | `wezterm-gui/src/termwindow/agent_resume.rs` | `ResumeAgents` action (palette, sidebar ↻): re-runs the Claude/Codex/Antigravity resume command a restored pane ends with, plus flags prompted per agent (last ones kept in `~/.config/wezmux/resume-flags.json`); only types into panes whose foreground process is a shell |

### Data flow: Agent status

```
Hook script (bash)
  → printf '\033]7777;status;working\007' > /dev/tty
  → termwiz OSC parser (wezterm-escape-parser/src/osc.rs)
  → Alert::WezmuxStatus { event, data } (term/src/terminal.rs)
  → MuxNotification::Alert dispatch (mux/src/lib.rs:775-820)
  → AgentStatusStore.update_*() (mux/src/agent_status.rs)
  → generation counter increments
  → sidebar cache invalidated on next frame
  → render/sidebar.rs rebuilds card with new status
```

### Data flow: Notifications

```
Hook script → printf '\033]9;message\007' > /dev/tty
  → Alert::ToastNotification
  → notification_store.add_notification()
  → sidebar reads unread_count, shows badge
```

### Sidebar rendering pipeline

Uses WezTerm's `box_model.rs` (same as `fancy_tab_bar.rs`):

1. Build `Vec<Element>` tree (workspace cards, toolbar, new-workspace button)
2. `compute_element()` → pixel-accurate layout
3. `render_element()` → GPU quads
4. Extract `UIItem`s → hit-testing for clicks/drag

Steps 1–2 shape text (HarfBuzz + FreeType) and are the expensive part, so they run only when the layout inputs change: `paint_sidebar` keeps the computed trees in `SidebarRenderCache`, keyed on the entries, geometry, dpi, config/shape generation and the spinner frame, and per frame only translates for scroll and re-emits quads. Box-model text shaping is also memoized per (font, string) in `TermWindow::element_shape_cache` (cleared with `shape_cache`); the shaper unloads fallback fonts that resolve nothing, so uncached shaping of icon/spinner/emoji glyphs reloads and re-measures fonts every time.

Sidebar width subtracts from terminal columns in `resize.rs`.

### Sidebar metadata gathering

Runs in a background thread, coalesced with 200ms delay:
- **Git branch**: `libgit2` (via `git2` crate) — reads `.git/HEAD` every refresh
- **Git dirty**: `repo.statuses()` without recursing untracked dirs — throttled per workspace by `GitStatusCheck` (≥5s, scaled ×20 by the last scan's duration; branch or repo change forces a rescan). Workspaces whose cwd resolves to the same repo share one open + one scan per refresh (`GitFacts`, keyed by git dir). Pane output schedules refreshes continuously, so an unthrottled scan pins a core on big repos.
- **PR status**: `gh pr view --json` subprocess — 60s refresh interval, degrades if `gh` missing
- **Listening ports**: `lsof -nP -iTCP -sTCP:LISTEN` subprocess — reused for 5s per workspace while the pid set is unchanged (`PortsCheck`)
- **Agent status**: OSC 7777 (real-time, no polling)

Results cached in `SidebarState.metadata` HashMap. Persisted to session file for fast restore.

## The `bin/claude` wrapper

When Wezmux launches a shell, it prepends `bin/` to PATH. This puts the `bin/claude` wrapper ahead of the real `claude` binary.

The wrapper:
1. Detects if running inside Wezmux (`WEZMUX=1` env var)
2. If yes, injects all hook scripts via `--settings` JSON (Stop, Notification, UserPromptSubmit, PreToolUse, SubagentStart, SubagentStop)
3. If user already passed `--settings`, passes through unchanged
4. Outside Wezmux, passes through to real `claude` binary unchanged

**When adding new Claude Code hooks:** add the script to `bin/hooks/` AND add the entry to the settings JSON in `bin/claude`. No manual `~/.claude/settings.json` setup is needed — the wrapper handles everything automatically.

## OSC 7777 Protocol

```
ESC ] 7777 ; EVENT ; DATA BEL
```

| Event | Data | Effect |
|-------|------|--------|
| `status` | `working\|idle\|needs_input` | Updates agent status indicator |
| `message` | text | Sets preview text on workspace card |
| `tool` | tool name | Reports current tool (cached) |
| `subagents` | count (integer) | Shows "N subagents" line |
| `background_tasks` | count (integer) | Shows "N background tasks" line (Bash `run_in_background` / `Monitor`) |
| `session_crons` | count (integer) | Shows "N scheduled tasks" line (`/loop`, `CronCreate`) |
| `clear` | (none) | Resets to idle, preserves last message |

Codex also reports its own state with `ESC ] 7501 ; state=working|idle|blocked[:app=codex] ST` (`state=clear` on exit). The performer maps it onto the same `status`/`clear` events (`blocked` → `needs_input`). It is the reliable status source for Codex, because a daemon-attached Codex's hooks run in its app-server daemon.

State machine guards in `AgentStatusStore`:
- `needs_input` is sticky for 3 seconds (guards Stop/Notification hook race)
- `working` always overrides `needs_input` (user answered)
- Entering `working` clears message but keeps `last_working_message` as fallback

## Key modules

### `mux/src/agent_status.rs`
`AgentStatusStore` — HashMap<PaneId, AgentPaneStatus> with generation counter. Short `parking_lot::Mutex` critical sections (accessed from both sync render code and async poll code). 20 unit tests covering all state transitions.

### `mux/src/notification.rs`
`NotificationStore` — VecDeque with dedup, per-pane and per-workspace unread counts. Capped at 1000 entries.

### `wezterm-gui/src/termwindow/sidebar.rs`
`SidebarState` — metadata cache, refresh scheduling, agent detection via process tree scanning, cached entry invalidation via generation counters.

`WorkspaceEntry` — the data model for a single sidebar card: name, title, CWD, git info, PR, ports, agent info, notifications, accent color.

`build_agent_info()` — merges process detection + OSC 7777 data + cached agent type into `AgentInfo`.

### `wezterm-gui/src/termwindow/render/sidebar.rs`
`paint_sidebar()` — full render pipeline. `sidebar_entry_body_lines()` builds the line list for each card (agent status, background tasks, git branch, PR, ports).

### `wezterm-gui/src/termwindow/workspace_config.rs`
Per-workspace customizations persisted to `~/.config/wezmux/workspaces.json`. Display name, accent color (#RRGGBB), ordering, sidebar groups. Atomic writes via temp file + rename.

Groups are manual. Membership is `WorkspaceCustomization::group` (a group id); `groups` holds name, color and collapsed state. `layout()` turns the flat `workspace_order` into top-level `SidebarSlot`s: a group appears where its first member falls and pulls its members together. Use `display_order()` (the flattened layout) for anything index-based (Opt+Shift+1–9, "next workspace"), so it matches the sidebar. Empty groups are pruned.

### `mux/src/session.rs`
Session save/restore to `~/.local/share/wezterm/session/session.json`. Includes sidebar metadata cache, scrollback (zstd-compressed), window layout.

## Configuration

Lua config: `~/.wezterm.lua` or `~/.config/wezterm/wezterm.lua` (hot-reloaded).

Wezmux-specific config fields:
```lua
config.sidebar = {
  visible = true,        -- toggle: Cmd+B
  width = "280px",       -- Dimension (px, %, cell)
  colors = {
    bg = "#3a3a41",
    card_bg = "#303036",
    card_hover = "#44444b",
    accent = "#0091ff",
    text = "rgba(255,255,255,0.9)",
    muted = "rgba(255,255,255,0.55)",
    separator = "rgba(255,255,255,0.1)",
    pr_open = "#b860ff",
    pr_merged = "#4cc57c",
    pr_closed = "#d76a6a",
  },
}
```

## Environment variables

| Variable | Purpose |
|----------|---------|
| `WEZMUX=1` | Set by Wezmux in spawned shells; triggers hook injection in `bin/claude` |
| `WEZMUX_BIN` | Path to Wezmux `bin/` directory; prepended to PATH |
| `_WEZMUX_REAL_ZDOTDIR` | Original ZDOTDIR saved when PATH wrapper applied |
| `RUST_LOG=wezterm_gui=debug` | Debug logging for render/sidebar layer |

## Mouse interaction

Right-click on workspace card opens native context menu:
- Rename, color picker (8 presets + reset), emoji
- Move to group (submenu) / remove from group
- Move up/down/top/bottom (within the group)
- Close workspace

Right-click on a group header: rename, collapse, new workspace in group, group color, move group, ungroup. Left-click on a header collapses it; its "+" spawns a workspace in the group.

Menu selections come back as a tag (`sidebar::menu_tags`) with `SidebarState::context_menu_target`. A native menu swallows the button release, so opening one must call `release_mouse_for_menu()` or the sidebar keeps the mouse captured and the next terminal click is lost.

Left-click switches workspace. Drag on right edge resizes sidebar.

Hit-testing via `UIItemType` variants: `SidebarWorkspace`, `SidebarGroup`, `SidebarGroupAdd`, `SidebarNewWorkspace`, `SidebarResizeHandle`, `SidebarSplitHorizontal`, `SidebarSplitVertical`, `SidebarBackground`.

## Constraints

- **Renderer**: All UI drawn via WezTerm's custom GPU renderer — no native widgets, no egui/iced
- **Dependencies**: `gh` CLI may not be installed — PR status degrades gracefully
- **Performance**: Git/PR/port polling must never block the render thread (background thread + cache pattern)
- **Memory**: Notification store capped at 1000 entries
- **Hooks**: Each hook invocation is a separate process — no shared state between hook calls (use temp files for coordination, e.g. subagent counting)
- **Hook output**: Hooks write OSC to the tty from `bin/hooks/lib/agent-tty.sh` (the agent's own terminal, found from process ancestry), never to `/dev/tty` (Claude runs hooks detached) or an env var naming the pane tty (inherited by tmux servers and the Codex app-server daemon, so it routes to whichever pane started them). A plain `codex` attaches to the shared app-server daemon and its hooks run there, with no tty (`--no-daemon` or any `-c` override runs in-process, where the ancestry walk works): `wezmux_codex_daemon_tty` resolves those from the payload, and reports only for a `codex-tui` thread whose cwd matches exactly one Codex TUI process.

## Conventions

- Follow existing WezTerm code style (rustfmt, clippy clean)
- New sidebar data: add field to `WorkspaceMetadata` or `AgentInfo` → `WorkspaceEntry` → `sidebar_entry_body_lines()` → render
- New OSC 7777 events: add match arm in `mux/src/lib.rs` dispatch + method in `AgentStatusStore`
- New hooks: add script to `bin/hooks/` + wire in `bin/claude` settings JSON
- Sidebar cache persistence: extend `SidebarCacheSerde` in `mux/src/session.rs`
- Tests go inline at bottom of module file
