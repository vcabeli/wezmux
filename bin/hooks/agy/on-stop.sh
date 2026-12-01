#!/bin/bash
# wezmux hook: Antigravity (agy) Stop event
# Emits OSC 7777 structured status, response preview, conversation title, and
# OSC 9 notification to the terminal pane.

input=$(cat 2>/dev/null)

. "$(dirname "$0")/../lib/agent-tty.sh"
if agent_tty=$(wezmux_agent_tty); then
    reason="NO_TOOL_CALL"
    error_msg=""
    transcript_path=""
    conv_id=""
    last_input=""
    if command -v jq >/dev/null 2>&1; then
        reason=$(printf '%s' "$input" | jq -r '.terminationReason // "NO_TOOL_CALL"' 2>/dev/null)
        error_msg=$(printf '%s' "$input" | jq -r '.error // empty' 2>/dev/null)
        transcript_path=$(printf '%s' "$input" | jq -r '.transcriptPath // empty' 2>/dev/null)
        conv_id=$(printf '%s' "$input" | jq -r '.conversationId // empty' 2>/dev/null)
        last_input=$(printf '%s' "$input" | jq -r '.lastUserInput // empty' 2>/dev/null)
    fi

    if [ -n "$conv_id" ]; then
        script_dir="$(cd "$(dirname "$0")" && pwd)"
        "$script_dir/update-title.sh" "$conv_id" "$agent_tty" "$last_input" >/dev/null 2>&1 || true
    fi

    case "$reason" in
        NO_TOOL_CALL)   msg="Antigravity finished" ;;
        USER_CANCELED)  msg="Antigravity canceled" ;;
        ERROR)          msg="Antigravity error" ;;
        *)              msg="Antigravity finished" ;;
    esac

    last_message=""
    if [ -n "$transcript_path" ] && command -v jq >/dev/null 2>&1; then
        # Prefer the compact sibling transcript.jsonl when available to avoid
        # scanning huge tool outputs in transcript_full.jsonl.
        compact_path="${transcript_path%transcript_full.jsonl}transcript.jsonl"
        tfile="$transcript_path"
        if [ "$compact_path" != "$transcript_path" ] && [ -f "$compact_path" ]; then
            tfile="$compact_path"
        fi
        if [ -f "$tfile" ]; then
            last_message=$(tail -n 30 "$tfile" 2>/dev/null \
                | jq -rs '[.[] | select(.type == "PLANNER_RESPONSE" and (.content | type == "string") and (.content | length > 0)) | .content] | last // empty' \
                2>/dev/null) || last_message=""
        fi
    fi

    preview="$msg"
    if [ -n "$last_message" ]; then
        preview=$(printf '%s' "$last_message" | tr '\n' ' ' | sed 's/  */ /g' | cut -c1-200)
    elif [ -n "$error_msg" ]; then
        preview=$(printf '%s' "$error_msg" | tr '\n' ' ' | sed 's/  */ /g' | cut -c1-200)
    fi

    # Strip escape/BEL/semicolons to prevent OSC injection
    preview=$(printf '%s' "$preview" | tr -d '\007\033;')

    printf '\033]7777;status;idle\007' >> "$agent_tty" 2>/dev/null || true
    printf '\033]7777;message;%s\007' "$preview" >> "$agent_tty" 2>/dev/null || true
    printf '\033]9;%s\007' "$msg" >> "$agent_tty" 2>/dev/null || true
fi

printf '{}'
exit 0
