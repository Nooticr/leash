---
name: watchlist
description: "Playbook: watch a topic, repo, or release feed and report only what changed or needs the person."
---

# Watchlist

Follow the `playbooks` skill to adopt, change, or stop this on a schedule.
Each watch uses its own slug (`watchlist-<slug>`) and settings.

- **Default schedule**: `0 9,15 * * 1-5` (twice per weekday).
- **Preferences**: `question` (what to watch), `sources` (URLs or searches),
  and `needs_them` (what is worth reporting).
- **State**: `last_pass` (ISO timestamp of the last completed check).

## Each run

1. Check `sources` for updates since `last_pass`.
2. Report only items matching `needs_them`, each with a source link.
3. Update `last_pass` after checking all sources. Do not advance past an
   unreadable source without noting the gap.
4. Report shortly what changed, or reply exactly `[quiet]` if nothing is new.
