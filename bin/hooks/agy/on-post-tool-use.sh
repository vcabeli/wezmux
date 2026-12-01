#!/bin/bash
# wezmux hook: Antigravity (agy) PostToolUse event
# Reports tool activity, clears needs_input after interactive tools, and
# refreshes the sidebar conversation title.

input=$(cat 2>/dev/null)

. "$(dirname "$0")/../lib/agent-tty.sh"
if agent_tty=$(wezmux_agent_tty); then
    tool_name=""
    conv_id=""
    last_input=""
    if command -v jq >/dev/null 2>&1; then
        tool_name=$(printf '%s' "$input" | jq -r '.toolCall.name // empty' 2>/dev/null)
        conv_id=$(printf '%s' "$input" | jq -r '.conversationId // empty' 2>/dev/null)
        last_input=$(printf '%s' "$input" | jq -r '.lastUserInput // empty' 2>/dev/null)
    fi

    if [ -n "$conv_id" ]; then
        script_dir="$(cd "$(dirname "$0")" && pwd)"
        "$script_dir/update-title.sh" "$conv_id" "$agent_tty" "$last_input" >/dev/null 2>&1 || true
    fi

    printf '\033]7777;status;working\007' >> "$agent_tty" 2>/dev/null || true
    if [ -n "$tool_name" ]; then
        tool_name=$(printf '%s' "$tool_name" | tr -d '\007\033;')
        printf '\033]7777;tool;%s\007' "$tool_name" >> "$agent_tty" 2>/dev/null || true
    fi
fi

printf '{}'
exit 0
