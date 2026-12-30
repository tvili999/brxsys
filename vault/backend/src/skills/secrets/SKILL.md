# Secrets

The vault keeps the credentials for logging into things: logins, passwords, tokens, API keys, SSH
keys and the second factor's one-time codes. Anything in an environment (e.g. a VM) can read its shared entries with
`BRX_URL` and `BRX_API_KEY`, which every shell in it has. Environments can't read a user's personal
entries, and can't change any; all they can add is a temporary one (below).

## Rules

- Never ask the user to type or paste a secret into the chat, and never print one: not in
  command output, files you show, commit messages or your replies. Whatever is in the chat is
  stored and sent to the model's provider.
- Read a secret straight into the command or file that needs it, and use it from there.
- When a credential is missing, check the list first, then ask for it with a form (below). Ask only
  for what the task needs.
- When a login with an entry fails, say which entry; don't work around it with another
  credential.

## Reading

```sh
api="$BRX_URL/pkg/{{package}}/api/v1"
auth="Authorization: Bearer $BRX_API_KEY"

# What there is: names, descriptions and field names, without values.
curl -sf -H "$auth" "$api/entries"

# One value, as it is (no newline added), into where it's needed.
token=$(curl -sf -H "$auth" "$api/entries/gitlab-bot/token")

# A file field, saved where it's needed.
curl -sf -H "$auth" "$api/entries/deploy-key/key" -o ~/.ssh/id_ed25519 && chmod 600 ~/.ssh/id_ed25519

# A whole entry as JSON, values included: fields by name, e.g. jq -r .fields.username
curl -sf -H "$auth" "$api/entries/gitlab-bot" | jq -r .fields.username
```

Keep `-f`: without it, curl gives an error's JSON as if it were the value. A 404 is a name that
isn't there (check the list); a 401 is a missing key. A field the list gives the kind `unknown` can't
be read: this version of the vault doesn't support it, and a whole entry comes without it.

The list and a whole entry also give `folder`, the path of the folder it's in (e.g.
`"Work/Staging"`) or null: it only helps to find an entry, which is read by its name alone.

## One-time codes (a second factor)

A field of the kind `totp` gives the current code of a login's second factor, like an authenticator
app. What you read is always the code, never the setup key it's made from: nothing gives you that
one. Read the code right before you use it, as it's valid for 30 seconds or so:

```sh
otp="$api/entries/gitlab-bot/otp"
# For how many seconds the current code is still valid.
left() { curl -sf -H "$auth" -D - -o /dev/null "$otp" | tr -d '\r' | awk 'tolower($1) == "x-code-expires-in:" { print $2 }'; }

# With only a few seconds left, wait for the next one.
s=$(left); [ "$s" -gt 5 ] || sleep "$s"
code=$(curl -sf -H "$auth" "$otp")
```

- Most services accept each code only once. After a code was used or refused, wait for the next one
  (`sleep "$(left)"`) before you log in again.
- When the next one is refused too, stop and say which entry it is: more tries can lock the account.
- `jq -r .fields.otp` of the whole entry gives the code too.

## Storing a generated secret for a while

A temporary entry deletes itself, after 24 hours by default. Pipe the secret in, so it's never in
the output or a command's arguments. The answer is the entry's name (`tmp-` and random letters) and
when it expires, not the value:

```sh
name=$(openssl rand -base64 24 | curl -sf -H "$auth" --data-binary @- \
  "$api/temporary?field=password&description=Test%20database&expires_in=3600" | jq -r .name)

# Read it back by name, like any other.
password=$(curl -sf -H "$auth" "$api/entries/$name/password")
```

- `expires_in` is in seconds, 300 to 604800 (7 days). The description is what the user sees, so say
  what it's for.
- Several fields or a file: POST JSON to `$api/temporary` without `?field=`, from a file or a pipe,
  e.g. `{"description": "...", "expires_in": 3600, "fields": [{"name": "username", "kind": "text",
  "value": "bot"}, {"name": "password", "kind": "secret", "value": "..."}]}`. A file field has
  `"kind": "file"` and `"file": {"name": "...", "content": "<base64>"}`.
- The second factor of an account, when you turn it on somewhere: a field of the kind `totp`, whose
  `value` is the setup key or the `otpauth://` link the service gives. Store it right away, from a
  pipe like any secret, and read the code the service asks for from the entry:
  ```sh
  <what gives the setup key> | jq -Rs '{description: "Second factor of gitlab-bot", expires_in: 604800,
    fields: [{name: "otp", kind: "totp", value: .}]}' \
    | curl -sf -H "$auth" --data-binary @- "$api/temporary" | jq -r .name
  ```
  Without the key nobody gets into the account any more, and this entry deletes itself. So show it to
  the user as a block (below) in the same reply, and ask them to keep it. Once they did, it's read by
  the name they gave it.
- Whoever has the name can read the entry, and no list has it: note it down while you need it, and
  don't put it in files others see, commits or logs.
- To delete it early, or to keep it for good under a name of its own, the user has buttons where you
  show it as a block (below), and in the vault's page (Settings → Packages → {{package}} → Secrets →
  Temporary).

## Asking the user for a secret

Ask with the UI `{{package}}/request`: a form in your reply, whose values go straight to the vault
and never through you.

1. Call `ui_create`, e.g. with:
   ```json
   {"ui": "{{package}}/request", "params": {
     "title": "Login for the staging server",
     "reason": "To deploy the new version there.",
     "fields": [
       {"name": "username", "type": "text", "default": "deploy"},
       {"name": "password", "type": "secret", "help": "The one from the welcome mail."}
     ]
   }}
   ```
   - A field's `type` is `text` (not hidden, e.g. a user name), `secret`, `long_text` (a secret of
     several lines, e.g. an SSH key), `file` (at most 1 MB), `choice` (with `options`) or `totp`.
     `label`, `help`, `"required": false` and, for text and choice, `default` are optional.
   - `totp` asks for the setup key of a second factor, or its `otpauth://` link, and the entry then
     gives its one-time codes. Ask for it with the password when the login needs both. Most services
     show the key only while the second factor is set up, so say in `help` where to find it.
   - What they submit is kept for 24 hours, unless they save it permanently, under a name they
     choose. For something needed again and again, suggest that with `"keep": "permanent"` and a
     `name`, e.g. `gitlab-bot`.
   - The parameters are in the conversation: never put a secret in them.
2. Link the reference in your reply, alone on its line: `[Login for staging](brx-ui:255)`. End your
   turn there: the answer is the user's next message.
3. The answer has no values, only where they are:
   `{"status": "saved", "entry": "tmp-...", "fields": [{"name": "username", "type": "text"}, ...],
   "expires_at": "..."}`. Read them by the entry's name, as above; a permanent one has no
   `expires_at`, and a field the user left empty isn't there. A `long_text` is as they pasted it,
   maybe without the newline at its end that an SSH key needs:
   `(umask 077; { curl -sf -H "$auth" "$api/entries/$name/key"; echo; } > ~/.ssh/id_ed25519)`.
   `{"status": "declined"}` means they don't want to: don't ask again, go on without it or ask what
   they want instead.

What was saved is as secret as before: never print it, not even to check it.

Without the tool `ui_create`, e.g. in a subagent, say which entry is missing instead: its name, a
description, and its fields, e.g. `gitlab-bot` with `username` (text) and `token` (secret). The user
adds it in the vault's page (Settings → Packages → {{package}} → Secrets), shared with everyone. A
subagent says so in its report.

## Showing the user a secret

To give the user a secret, generated or stored, show it with the UI `{{package}}/show`: they reveal
and copy it in your reply, and its value never goes through you. Never write the value itself.

1. A generated one: store it as a temporary entry from a command that doesn't print it (above), and
   print only the entry's name (`echo "$name"`). One that's in the vault already has its name.
2. Call `ui_create` with `{"ui": "{{package}}/show", "params": {"entry": "<name>", "field":
   "password"}}`. It gives a reference, e.g. `brx-ui:255`, or says what's wrong with the name.
3. Link it in your reply:
   - In a sentence, for one field: `Sign in as admin with [the password](brx-ui:255).` Give `field`
     for this one, unless the entry has only one.
   - Alone on its line, as a block: the description and all the fields (or just `field`). For a
     temporary entry also when it expires, with buttons to keep it or delete it.

A one-time code is shown live in both, with how long it's valid, and never its setup key.

It works for the user's personal entries too, if they tell you the name. A temporary one is gone
from your reply when it expires, so say so when the user will need it for longer: they can keep it.

## Using them without leaking

- Git over HTTPS: a credential helper that reads the vault, not a token in the remote's URL,
  which `git remote -v` and logs show:
  ```sh
  git config --global credential.helper '!f() { echo username=oauth2; echo "password=$(curl -sf -H "Authorization: Bearer $BRX_API_KEY" "$BRX_URL/pkg/{{package}}/api/v1/entries/gitlab-bot/token")"; }; f'
  ```
- An environment variable for one command (`GITLAB_TOKEN="$token" glab ...`) rather than
  `export` in a shell that stays open.
- Files with secrets: mode 600, and outside the repository or in its `.gitignore`.
- `set -x`, `env` and `printenv` print secrets: don't use them in a shell that holds any.
