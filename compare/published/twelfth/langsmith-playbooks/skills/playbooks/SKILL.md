---
name: playbooks
description: "How playbooks (skills whose description starts with \"Playbook:\") are adopted on a schedule, changed, stopped, and run with personal settings."
---

# Playbooks

Only adopt, change, or stop playbooks in a DM. Running a playbook once on
request needs no settings and no schedule: call `run_playbook`.

## Settings

One for each adoption, by slug, written with `save_settings` and read with
`read_settings`: `playbook` and `preferences`. Keep only personal overrides
there; never copy the skill's steps or defaults. The schedule is the single
record of timing: look at it with `list_schedules`.

## Lifecycle

- **Adopt** (after explicit confirmation): say what you are about to schedule
  and ask. Once the person has said yes, call `save_settings`, then
  `schedule_playbook` with the skill's default cron (or the person's choice),
  their IANA timezone, and the task `Run the <playbook> playbook with <slug>.`
  Then write the line `<slug>: adopted` with `note_playbook`.
- **Change**: `save_settings` with the new preferences. To change timing,
  cancel the schedule and create a new one.
- **Stop**: `cancel_schedule`, then `note_playbook` with `<slug>: stopped`.
  Keep the settings so the person can resume later.
