#!/bin/bash
# Emit an Antigravity (agy) conversation title to the Wezmux sidebar.
#
# Prefers the generated title from conversation_summaries.db, falling back to
# the stored preview or the current hook payload's lastUserInput.

command -v jq >/dev/null 2>&1 || exit 0
. "$(dirname "$0")/../lib/agent-tty.sh"

conv_id="${1:-}"
tty_path="${2:-}"
fallback_prompt="${3:-}"

[ -n "$tty_path" ] || tty_path=$(wezmux_agent_tty) || exit 0

if ! printf '%s' "$conv_id" | grep -Eq '^[A-Za-z0-9_-]{1,128}$'; then
    exit 0
fi

normalize_title() {
    # jq counts Unicode characters, so truncation cannot split a UTF-8 sequence.
    # Remove terminal controls and fold whitespace before bounding the heading.
    jq -Rrs '
        gsub("[\u0000-\u001f\u007f-\u009f]"; " ") |
        gsub("\\s+"; " ") | sub("^ +"; "") | sub(" +$"; "") |
        if length > 80 then .[:77] | sub(" +$"; "") + "..." else . end
    '
}

state_dir="${AGY_STATE_DIR:-$HOME/.gemini/antigravity-cli}"
state_db="$state_dir/conversation_summaries.db"

title=""
if [ -f "$state_db" ] && command -v sqlite3 >/dev/null 2>&1; then
    title=$(sqlite3 -readonly -noheader "$state_db" \
        "SELECT title FROM conversation_summaries WHERE conversation_id = '$conv_id' LIMIT 1;" \
        2>/dev/null) || title=""
    title=$(printf '%s' "$title" | normalize_title)

    if [ -z "$title" ]; then
        title=$(sqlite3 -readonly -noheader "$state_db" \
            "SELECT preview FROM conversation_summaries WHERE conversation_id = '$conv_id' LIMIT 1;" \
            2>/dev/null) || title=""
        title=$(printf '%s' "$title" | normalize_title)
    fi
fi

if [ -z "$title" ] && [ -n "$fallback_prompt" ]; then
    title=$(printf '%s' "$fallback_prompt" | normalize_title)
fi

if [ -n "$title" ]; then
    printf '\033]7777;title;%s\007' "$title" >> "$tty_path" 2>/dev/null || true
fi
exit 0
