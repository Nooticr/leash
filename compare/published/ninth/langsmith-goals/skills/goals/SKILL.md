---
name: goals
description: "Track multi-turn outcomes as goals and advance them during hourly heartbeats."
---

# Goals

A goal has a concrete finish line, such as getting a meeting booked, getting a review approved, or
waiting for a release. For recurring work without an end state (such as a weekly summary), make no
goal: tell the person that a schedule does that.

## Records

When a person asks for an outcome that needs follow-through, keep it with `keep_goal`: a slug, the
desired outcome, the context, the current state you have just verified, the next step, and, when there
is something to wait for, `next_check` (ISO 8601 with a UTC offset). Pause, resume, complete or abandon
a goal with `set_goal_status`: never stop the heartbeat.

## Each heartbeat

1. Verify the current state with your tools. Do not assume progress.
2. Advance work only within existing authorization. Ask before sending messages, booking, or taking
   irreversible actions, even if the goal mentions them.
3. Hand in the new current state and next step. Mark a verified outcome `completed`, and move
   `next_check` when waiting.
4. `message`: a short text for meaningful progress, completion, or a blocker, and nothing otherwise.
   Do not repeat a question that already waits on the person.
