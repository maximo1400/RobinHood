# Headless smoke run (`rhsmoke`)

`cargo run --release --bin rhsmoke -- [--mission M]... [--seeds 1,2] [--ticks N] [-v]`

For each mission, the tool loads the scene, script, AI and actions as `main.rs` does. It then plays 3000 ticks
with scripted player orders: move, act, pick up and crouch. It saves and reloads mid-run, and reports panics,
script errors, stuck heroes and save/load mismatches.

## Interpreting outcomes

- Sweeps suspend movement (`FUN_0046ad00` code 2). Wait for get-up or hit reaction 40 before diagnosing a stall. The detector skips `Scene::hero_walk_pending`.
- KO uses current health and period 64 (PC profile `+0x8e`). See [actions](actions.md).
- Without a script outcome, all heroes dead, tied or held means defeat (`0x4c72bd`, `outcome=PartyDown@t`). Check `hero_held` if defeats greatly outnumber deaths.
- See [long sessions](../engine/README.md#headless-long-session-check) for soak mode.
