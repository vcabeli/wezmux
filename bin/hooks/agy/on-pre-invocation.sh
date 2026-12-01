#!/bin/bash
# wezmux hook: Antigravity (agy) PreInvocation event
# Marks the agent as working and updates the sidebar conversation title.

input=$(cat 2>/dev/null)

. "$(dirname "$0")/../lib/agent-tty.sh"
if agent_tty=$(wezmux_agent_tty); then
    conv_id=""
    last_input=""
    invocation_num="0"
    if command -v jq >/dev/null 2>&1; then
        conv_id=$(printf '%s' "$input" | jq -r '.conversationId // empty' 2>/dev/null)
        last_input=$(printf '%s' "$input" | jq -r '.lastUserInput // empty' 2>/dev/null)
        invocation_num=$(printf '%s' "$input" | jq -r '.invocationNum // 0' 2>/dev/null)
    fi

    if [ -n "$conv_id" ]; then
        script_dir="$(cd "$(dirname "$0")" && pwd)"
        "$script_dir/update-title.sh" "$conv_id" "$agent_tty" "$last_input" >/dev/null 2>&1 || true
    fi

    printf '\033]7777;status;working\007' >> "$agent_tty" 2>/dev/null || true
    if [ "$invocation_num" = "0" ]; then
        printf '\033]9;Antigravity is working...\007' >> "$agent_tty" 2>/dev/null || true
    fi
fi

printf '{}'
exit 0
