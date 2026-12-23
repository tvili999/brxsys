# Secrets

The vault keeps the credentials for logging into things: logins, passwords, tokens, API keys and
SSH keys. Anything in a sandbox VM can read its shared entries with `BRX_URL` and `BRX_API_KEY`,
which every shell in the VM has. VMs can't read a user's personal entries, and can't change any; all
they can add is a temporary one (below).

## Rules

- Never ask the user to type or paste a secret into the chat, and never print one: not in
  command output, files you show, commit messages or your replies. Whatever is in the chat is
  stored and sent to the model's provider.
- Read a secret straight into the command or file that needs it, and use it from there.
- When a credential is missing, tell the user which entry to add in the vault's page (Settings →
  Packages → {{package}} → Secrets), shared with everyone: a name, a description saying what it's
  for, and its fields, e.g. `gitlab-bot` with `username` (text) and `token` (secret). Then wait
  for them.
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
isn't there (check the list); a 401 is a missing key.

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
- Whoever has the name can read the entry, and no list has it: note it down while you need it, and
  don't put it in files others see, commits or logs.
- To delete it early, or to keep it for good under a name of its own, the user has buttons where you
  show it as a block (below), and in the vault's page (Settings → Packages → {{package}} → Secrets →
  Temporary).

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
