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

where `{login}` is the GitHub App's slug and `{id}` the bot account's numeric id
(the public `https://api.github.com/users/{login}[bot]` page shows both; it is not
the GitHub App's own App ID). The owner keeps their exact trailer in the on-disk
copy of this skill at `{config_home}/skills/git-coauthor/SKILL.md` — user edits win
over the shipped payload and are never overwritten by sync. Until the owner fills
those values in, this skill does nothing.

Rules:

- The email MUST use GitHub's noreply shape `<numeric-id>+<login>[bot]@users.noreply.github.com`
  or GitHub cannot attribute the trailer to the bot account.
- Human stays author and committer. This is co-authorship attribution, not
  authorship: do not set `GIT_AUTHOR_*` to the bot.
- Appending the trailer after a blank line at the end of the message is enough;
  do not add it twice if the message already carries it.
- If the user runs with the setting off, do nothing — this skill must never
  override an explicit user choice to keep commits unattributed.
