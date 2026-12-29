# Push notifications to the user's phone

The system sends notifications to the devices a user turned them on for (Settings →
Notifications), with `POST /api/notifications`. There's no tool for it: call it with curl from a
VM or a script. Each notification also shows up in the shell's notification center, where it's
kept for 3 days, also when the user has no device turned on; tapping it there or on the device
opens its `url`.

## When to notify

- The user asked to be told: "ping me when it's done", "let me know if it fails".
- A long job finished or failed while they're probably away: a build, a deploy, a long run of
  yours, a script.
- Something needs their input and won't go on without it (a decision, an approval, a login).

Not for routine replies, every step of a job, or anything the user is watching live in the chat:
they see that already. One notification per thing that happened, not a stream of them.

## What to send

- **`title`** (required, at most 200 characters): short, saying what happened. "Backup done",
  "Deploy of #42 failed", "Need your OK to delete 3 VMs".
- **`body`** (optional, at most 2000): a sentence or two of detail: the result, the error, what
  you need from them.
- **`url`** (optional, at most 500): where to look, a path on the system:
  - this agent session: `/pages/{{package}}/#<session id>` (your session's id is in your
    instructions); it opens that session, also when the agent's page is already open on another;
  - a kanban task: `/pages/kanban/#/board/<board id>/task/<task id>`;
  - another package's page: `/pages/<package>/`.
- **`tag`** (optional, at most 100): a notification with the same tag replaces the earlier one on
  the device, e.g. `backup` for a job's progress.
- **`user`**: the recipient's username. From a VM it's required: the VM's `BRX_API_KEY` is the
  token of its environment provider (e.g. `environment-incus`), with no user of its own. The
  user you work for is named in your instructions ("You're working for the user `<username>`").
  Notify only them, unless they ask for someone else.

## How, from a VM

```sh
curl -sS -w '\n%{http_code}\n' -H "Authorization: Bearer $BRX_API_KEY" \
  -H 'Content-Type: application/json' \
  -d '{"user":"<username>","title":"Backup done","body":"42 GB in 18 minutes.","url":"/pages/{{package}}/#<session id>"}' \
  "$BRX_URL/api/notifications"
```

Build the JSON with `jq -n --arg title "$title" ...` when the text comes from a variable, so
quotes in it don't break it. Never print `$BRX_API_KEY`.

## The answers

- **200** `{"id": ..., "delivered": n, "failed": m}`: kept in the notification center as `id`, and
  sent to `n` devices; `m` couldn't be reached (devices the push service says are gone are dropped,
  others are tried again next time).
  - **`delivered: 0` and `failed: 0`**: the user has no device registered, so it's only in the
    notification center. Tell them in your reply to turn notifications on in
    Settings → Notifications on their phone (or any browser) if they want it pushed, and don't
    keep sending.
- **400**: the body is wrong: no `title`, a field too long, the whole too large for one push, or
  no `user` from a call without one (`no user: pass "user"`). The answer says which.
- **401**: the key is missing or wrong.
- **404**: no user with that username. Check the spelling against your instructions.
- **429**: more than 30 notifications a minute to that user. Wait, and send fewer: one summary
  instead of one per item.

## In scripts

A script (see the scripts skill) gets the user it runs for in `BRX_USERNAME`: the user who
started the run or set up its schedule, also when an agent set it up for them. Pass it as `user`.
`BRX_USERNAME` is empty when a package started the run: then there's nobody to notify.

```sh
#!/bin/sh
# /shared/scripts/nightly-backup/run.sh, with `build: Dockerfile` (`FROM alpine:3` +
# `RUN apk add --no-cache curl jq`) and `command: ["sh", "run.sh"]` in script.yml.
set -u
notify() { # title, body
  [ -n "${BRX_USERNAME:-}" ] || return 0
  jq -n --arg user "$BRX_USERNAME" --arg title "$1" --arg body "$2" \
    '{user: $user, title: $title, body: $body}' |
    curl -sf -H "Authorization: Bearer $BRX_API_KEY" -H 'Content-Type: application/json' \
      -d @- "$BRX_URL/api/notifications" > /dev/null ||
    echo "couldn't send the notification" >&2
}

if tar czf /shared/backups/notes.tgz /shared/notes 2> /tmp/err; then
  notify "Backup done" "notes.tgz is in /shared/backups."
else
  notify "Backup failed" "$(head -c 500 /tmp/err)"
  exit 1
fi
```

## Reminder recipe: a scheduled script that writes into a chat session

A script can start an agent session, or write to one, and then notify with the session's `url`,
so tapping the notification opens that chat. Use it for "remind me every morning to …", "every
Friday, ask me about …". The agent's API for it, called with the script's `BRX_API_KEY` and the
user in the body (`"user": $BRX_USER_ID`, a number; not the `brxsys-for-user` header, which the
agent refuses):

| Call | Body | Answer |
|---|---|---|
| `POST $BRX_URL/pkg/{{package}}/api/automations/sessions` | `{"user", "title", "text", "reply"?, "folder"?, "saved"?, "model"?}` | 201 `{"id", "url", ...}`: a new session |
| `POST $BRX_URL/pkg/{{package}}/api/automations/sessions/<id>/messages` | `{"user", "text", "reply"?}` | 202 (a reply comes) or 201 (a note) `{"id", "url"}` |

- **`reply`** (default `true`): the text is the user's message, and the agent answers it (a model
  call, with the session's model; a new session gets the user's last-used one, or `model` by id or
  name). With **`reply: false`** it's only a **note** for the user, shown in the chat as the
  `scripts` package's, and nothing runs: a plain reminder costs no model call. The agent sees the
  note, as a note, when the user answers in that session.
- **`folder`**: the folder at the top of the user's tree the new session goes in, made if it
  isn't there (`.automations` by default). **`saved: true`** keeps it; otherwise it's temporary and
  deleted after a while without activity, like any new session.
- Messages go to **any** of the user's sessions, also ones they made themselves (by its id, e.g.
  the one you're in). 404: not their session (or gone); 409: a reply is still being written there
  (try again later, or start a new session); 400: an empty text.
- The `url` is `/pages/{{package}}/#<id>`: pass it straight to the notification.

```sh
#!/bin/sh
# /shared/scripts/water-plants/run.sh, with `build: Dockerfile` (`FROM alpine:3` +
# `RUN apk add --no-cache curl jq`) and `command: ["sh", "run.sh"]` in script.yml; scheduled with
# the scripts package's `POST /api/schedules` by the user (through brx_request), so it runs as them.
# Params: {"session": <id>} to write to that session; none for a new one each time.
set -eu
[ -n "${BRX_USER_ID:-}" ] || { echo "no user to remind" >&2; exit 1; }
A="$BRX_URL/pkg/{{package}}/api/automations/sessions"
post() { # url, body (JSON on stdin)
  curl -sSf -H "Authorization: Bearer $BRX_API_KEY" -H 'Content-Type: application/json' \
    -d @- "$1"
}
text="Water the plants: the basil and the fern."
session=$(echo "$SCRIPT_PARAMS" | jq -r '.session // empty')
if [ -n "$session" ]; then
  # A note in that session, no reply. `--argjson reply true` instead makes the agent answer.
  url=$(jq -n --argjson user "$BRX_USER_ID" --arg text "$text" \
    '{user: $user, text: $text, reply: false}' | post "$A/$session/messages" | jq -r .url)
else
  # A new session, saved in a folder of its own. With `reply: true` the agent answers first, e.g.
  # for "Look at the weather and tell me whether to water the plants today."
  url=$(jq -n --argjson user "$BRX_USER_ID" --arg text "$text" \
    '{user: $user, title: "Water the plants", text: $text, reply: false,
      folder: "Reminders", saved: true}' | post "$A" | jq -r .url)
fi
jq -n --arg user "$BRX_USERNAME" --arg title "Water the plants" --arg body "$text" \
  --arg url "$url" '{user: $user, title: $title, body: $body, url: $url, tag: "plants"}' |
  curl -sSf -H "Authorization: Bearer $BRX_API_KEY" -H 'Content-Type: application/json' \
    -d @- "$BRX_URL/api/notifications" > /dev/null
echo "reminded: $url"
```

The key never goes into the output: `curl -sS` prints errors without the headers, and `set -u`
stops on a missing variable instead of sending an empty one.

