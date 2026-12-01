#!/bin/bash
# Install wezmux Antigravity (agy) hooks
# Merges a "wezmux" entry into ~/.gemini/config/hooks.json (preserving all
# existing named hooks).
set -e

SCRIPT_DIR="$(cd "$(dirname "$0")" && pwd)"
HOOK_DIR="$SCRIPT_DIR/hooks/agy"
AGY_CONFIG_DIR="${AGY_CONFIG_DIR:-$HOME/.gemini/config}"

mkdir -p "$AGY_CONFIG_DIR"

HOOKS_JSON="$AGY_CONFIG_DIR/hooks.json"

if ! command -v jq >/dev/null 2>&1; then
    echo "ERROR: jq is required to safely merge Antigravity hooks."
    echo "Install with: brew install jq"
    exit 1
fi

WEZMUX_ENTRY=$(jq -n --arg dir "$HOOK_DIR" '{
    SessionStart: [
        {type: "command", command: ($dir + "/on-session-start.sh"), timeout: 5}
    ],
    PreInvocation: [
        {type: "command", command: ($dir + "/on-pre-invocation.sh"), timeout: 5}
    ],
    PreToolUse: [
        {
            matcher: "ask_question",
            hooks: [
                {type: "command", command: ($dir + "/on-needs-input.sh"), timeout: 5}
            ]
        }
    ],
    PostToolUse: [
        {
            matcher: "*",
            hooks: [
                {type: "command", command: ($dir + "/on-post-tool-use.sh"), timeout: 5}
            ]
        }
    ],
    Stop: [
        {type: "command", command: ($dir + "/on-stop.sh"), timeout: 5}
    ]
}')

if [ -f "$HOOKS_JSON" ] && [ -s "$HOOKS_JSON" ]; then
    TMP_FILE=$(mktemp "${HOOKS_JSON}.XXXXXX")
    jq --argjson wezmux "$WEZMUX_ENTRY" '.wezmux = $wezmux' "$HOOKS_JSON" > "$TMP_FILE"
    mv "$TMP_FILE" "$HOOKS_JSON"
    echo "Merged wezmux hooks into $HOOKS_JSON (existing hooks preserved)"
else
    jq -n --argjson wezmux "$WEZMUX_ENTRY" '{wezmux: $wezmux}' > "$HOOKS_JSON"
    echo "Created $HOOKS_JSON"
fi

chmod +x "$HOOK_DIR"/*.sh
echo ""
echo "Wezmux Antigravity hooks installed successfully."
echo "Restart agy for hooks to take effect."
