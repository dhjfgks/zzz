---
name: git-coauthor
description: Adds a bot Co-authored-by trailer to commits you create, only when the `co_author` setting is on and a bot email is configured.
---

# git-coauthor

When this skill is loaded and the `co_author` setting is enabled, append the bot
trailer as the last line of every commit message you create:

```text
Co-authored-by: {login}[bot] <{id}+{login}[bot]@users.noreply.github.com>
```

where `{login}` is the GitHub App's slug and `{id}` the account's numeric id
(the public `https://api.github.com/users/{login}[bot]` page shows both). The
owner keeps their exact trailer in the on-disk copy of this skill at
`{config_home}/skills/git-coauthor/SKILL.md` — user edits win over the shipped
payload and are never overwritten by sync. Until the owner fills those values
in, this skill does nothing.

Rules:

- The email MUST use GitHub's noreply shape `<numeric-id>+<login>[bot]@users.noreply.github.com`
  — any other shape is an unverifiable decoration that GitHub will not attribute,
  and a wrong-id address can look like impersonation. If `co_author_email` is not
  configured (no bot account registered yet), add nothing.
- One trailer per commit, always the final line, after a blank line.
- Never add the trailer to commits that are not yours (rebases of others' work,
  cherry-picks, `git commit --amend` of an existing commit without the trailer).
- The trailer is attribution, not authorship: the committer/author stays the
  human. Do not set `GIT_AUTHOR_*` or `--author` to the bot.
- If the user runs with the setting off, do nothing — this skill must never
  override an explicit user choice to keep commits unattributed.
