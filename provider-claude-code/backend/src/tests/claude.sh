#!/bin/sh
# A stand-in for `claude -p`, with the parts of its behaviour that sessions depend on. A session is
# a file in the working directory, with a line for each message: its uuid, role and text. Each start
# is noted in the file `starts`: the new or resumed session, what it was forked from and at, and the
# effort.
#
# The prompt says what to do: USE_TOOL calls a tool, SLOWLY stops halfway through the reply. Both go
# on once the file `go-on` exists.

while [ $# -gt 0 ]; do
    case "$1" in
        --session-id) session=$2; shift ;;
        --resume) resume=$2; shift ;;
        --resume-session-at) at=$2; shift ;;
        --fork-session) fork=yes ;;
        --effort) effort=$2; shift ;;
    esac
    shift
done
prompt=$(tr '\n' ' ')
echo "session=${session:-$resume} fork=${fork:+$resume} at=$at effort=$effort" >> starts

fail() {
    echo "{\"type\":\"result\",\"subtype\":\"error_during_execution\",\"is_error\":true,\"num_turns\":0,\"errors\":[\"$1\"]}"
    echo "$1" >&2
    exit 1
}

if [ -n "$resume" ]; then
    [ -f "$resume" ] || fail "No conversation found with session ID: $resume"
    if [ -n "$fork" ]; then
        grep -q "^$at " "$resume" || fail "No message found with message.uuid of: $at"
        sed "/^$at /q" "$resume" > "$session"
    else
        session=$resume
    fi
fi

# Adds a message to the session, setting `uuid`.
add() {
    uuid=$session-$(($(wc -l < "$session") + 1))
    echo "$uuid $1" >> "$session"
}

event() {
    echo "{\"type\":\"stream_event\",\"event\":$1}"
}

say() {
    add "assistant $1"
    event "{\"type\":\"message_start\",\"message\":{\"id\":\"$uuid\",\"usage\":{}}}"
    event "{\"type\":\"content_block_delta\",\"delta\":{\"type\":\"text_delta\",\"text\":\"$1\"}}"
    echo "{\"type\":\"assistant\",\"uuid\":\"$uuid\",\"message\":{\"id\":\"$uuid\",\"content\":[{\"type\":\"text\",\"text\":\"$1\"}]}}"
}

wait_to_go_on() {
    while [ ! -e go-on ]; do sleep 0.02; done
}

touch "$session"
echo '{"type":"system","subtype":"init"}'
case "$prompt" in
    *FAIL*)
        echo '{"type":"result","is_error":true,"result":"API Error: 529 Overloaded"}'
        exit 1
        ;;
esac
add "user $prompt"
case "$prompt" in
    *USE_TOOL*)
        add "assistant calls t1"
        event '{"type":"message_start","message":{"id":"call","usage":{}}}'
        event '{"type":"content_block_start","content_block":{"type":"tool_use","id":"t1","name":"mcp__agent__shell"}}'
        echo "{\"type\":\"assistant\",\"uuid\":\"$uuid\",\"message\":{\"id\":\"call\",\"content\":[{\"type\":\"tool_use\"}]}}"
        event '{"type":"content_block_stop"}'
        event '{"type":"message_delta","delta":{"stop_reason":"tool_use"}}'
        event '{"type":"message_stop"}'
        wait_to_go_on
        add "user result of t1"
        ;;
    *SLOWLY*)
        say "Half a reply, "
        wait_to_go_on
        ;;
esac
say "reply"
event '{"type":"message_delta","delta":{"stop_reason":"end_turn"}}'
echo '{"type":"result","is_error":false}'
