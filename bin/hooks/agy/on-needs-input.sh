#!/bin/bash
# wezmux hook: Antigravity (agy) PreToolUse for ask_question
# Marks the pane as needing user input and sends a notification.

cat >/dev/null 2>&1 || true

. "$(dirname "$0")/../lib/agent-tty.sh"
if agent_tty=$(wezmux_agent_tty); then
    printf '\033]7777;status;needs_input\007' >> "$agent_tty" 2>/dev/null || true
    printf '\033]7777;message;Waiting for your answer\007' >> "$agent_tty" 2>/dev/null || true
    printf '\033]9;Antigravity needs your input\007' >> "$agent_tty" 2>/dev/null || true
fi

printf '{"decision":"allow"}'
exit 0
