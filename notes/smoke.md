# Headless smoke run (`rhsmoke`)

`cargo run --release --bin rhsmoke -- [--mission M]... [--seeds 1,2] [--ticks N] [-v]`

For each mission, the tool loads the scene, script, AI and actions as `main.rs` does. It then plays 3000 ticks
with scripted player orders: move, act, pick up and crouch. It saves and reloads mid-run, and reports panics,
script errors, stuck heroes and save/load mismatches.

## Can every mission be won? (`--win`)

`rhsmoke --win [--mission M]... [--ticks N] [-v]` plays with player orders until the script ends the mission
(at most 60000 ticks), and fails if one isn't won. The heroes cannot be hurt, so it shows that a mission can be
completed, not that it is balanced. They fight whom they can reach, pick up what lies about, read scrolls, pay beggars,
work levers and walk into every script zone; missions that need more have a plan in `engine/src/bin/support/win.rs`.
A mission lost is played again, up to five times, with other dice and arrows spent another way (`Style`). `--difficulty 0|1|2` (also for the
plain, `--campaign` and `rhcombat --stats` runs) sets Easy, Medium or Hard; Medium is the default. `-v` logs each order and popup.
All 38 are won at each difficulty (2026-12; the camp has no victory); a change that loses one is worth a look.

## Interpreting outcomes

- Sweeps suspend movement (`FUN_0046ad00` code 2). Wait for get-up or hit reaction 40 before diagnosing a stall. The detector skips `Scene::hero_walk_pending`.
- KO uses current health and period 64 (PC profile `+0x8e`). See [actions](actions.md).
- Without a script outcome, all heroes dead, tied or held means defeat (`0x4c72bd`, `outcome=PartyDown@t`). Check `hero_held` if defeats greatly outnumber deaths.
- See [long sessions](../engine/README.md#headless-long-session-check) for soak mode.
