#!/bin/bash
# wezmux hook: Antigravity (agy) SessionStart event
# Restores the sidebar conversation title and tells Antigravity it can draw
# inline diagrams and math (bin/hooks/lib/inline-prompt.sh) when running inside
# Wezmux.

input=$(cat 2>/dev/null)

. "$(dirname "$0")/../lib/agent-tty.sh"
if agent_tty=$(wezmux_agent_tty); then
    if command -v jq >/dev/null 2>&1; then
        conv_id=$(printf '%s' "$input" | jq -r '.conversationId // empty' 2>/dev/null)
        last_input=$(printf '%s' "$input" | jq -r '.lastUserInput // empty' 2>/dev/null)
        if [ -n "$conv_id" ]; then
            script_dir="$(cd "$(dirname "$0")" && pwd)"
            "$script_dir/update-title.sh" "$conv_id" "$agent_tty" "$last_input" >/dev/null 2>&1 || true
        fi
    fi
fi

if [ "${WEZMUX:-}" = 1 ] && command -v jq >/dev/null 2>&1; then
    . "$(dirname "$0")/../lib/inline-prompt.sh"
    if [ -n "$WEZMUX_INLINE_PROMPT" ]; then
        jq -nc --arg prompt "$WEZMUX_INLINE_PROMPT" \
            '{injectSteps: [{systemMessage: {systemMessage: $prompt}}]}'
        exit 0
    fi
fi

printf '{}'
exit 0
