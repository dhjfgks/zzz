# Bilingual documentation convention (README's Chinese twin)

The Chinese project overview is the root `README.md` and this page; this page
records the **structural convention for bilingual docs**, enforced by the CI
`docs · zh parity` job (`.github/workflows/ci.yml`).

## Structure must agree; prose may drift

Every English page and its `.zh.md` twin must agree on what a translation may
not change:

- fenced code blocks;
- inline code;
- link targets;
- heading levels.

Prose may drift on its own, but a page whose structure drifts is the same bug —
the reader of the translation cannot see the corresponding passage of the
original, and that is invisible from the translation alone. This check is
offline, fast, and the only place that enforces it; contributors can run the
same script by hand:

```bash
python3 scripts/docs/zh_parity.py <page>
```

## Scope

The convention covers pages that have a `.zh.md` twin. Platform details such
as the Portability note in `docs/smoke.md` — "use POSIX `cksum`, not GNU-only
`sha256sum`" — must keep the same command and the same judgement in both
languages.

## UI language is a different matter

This is about **documentation** bilingualism, not the TUI language, which is
driven by `ZEROTH_LANG` / locale; see `docs/ui/i18n.md`. The installer's closing
message follows the UI language (`install.sh`).

## Corresponding test

`scripts/docs/zh_parity.py`; the CI `docs` job.
