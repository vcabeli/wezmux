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
db_ok=0
if [ -f "$state_db" ] && command -v sqlite3 >/dev/null 2>&1; then
    if raw_title=$(sqlite3 -readonly -noheader -cmd ".timeout 2000" "$state_db" \
        "SELECT title FROM conversation_summaries WHERE conversation_id = '$conv_id' LIMIT 1;" \
        2>/dev/null); then
        db_ok=1
        title=$(printf '%s' "$raw_title" | normalize_title)

        if [ -z "$title" ]; then
            if raw_preview=$(sqlite3 -readonly -noheader -cmd ".timeout 2000" "$state_db" \
                "SELECT preview FROM conversation_summaries WHERE conversation_id = '$conv_id' LIMIT 1;" \
                2>/dev/null); then
                title=$(printf '%s' "$raw_preview" | normalize_title)
            else
                db_ok=0
            fi
        fi
    fi
fi

# Only fall back to lastUserInput when the DB does not exist yet or returned an
# empty row (brand-new conversation before the first summary is stored). Never
# overwrite a stored title on a transient SQLITE_BUSY error.
if [ -z "$title" ] && [ -n "$fallback_prompt" ] && { [ ! -f "$state_db" ] || [ "$db_ok" = 1 ]; }; then
    title=$(printf '%s' "$fallback_prompt" | normalize_title)
fi

if [ -n "$title" ]; then
    printf '\033]7777;title;%s\007' "$title" >> "$tty_path" 2>/dev/null || true
fi
exit 0
