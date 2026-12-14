# `rhvm`: the script VM

Loads the compiled mission scripts (`.scb`, `SBSCRIPT` v1.5) and runs them. No dependencies; the engine
supplies the natives through the trait `NativeHost`. Format and opcodes: `../notes/scripts.md`.

| File | Content |
|---|---|
| `src/scb.rs` | file parser, `Instruction` |
| `src/vm.rs` | `MissionVm`: the 48 opcodes, one block of variables per class, instruction budget, call depth limit |
| `src/natives_table.rs` | name, arguments and result of the 265 natives (from `../tools/rhscript.py`) |
| `src/sequence.rs` | the 44 `Record*` natives as `RecordedAction`, collected into a `Sequence` |
| `src/host.rs` | `NativeHost`; `TraceHost`, which logs the calls and remembers what the script sets |
| `src/bin/rhvm-trace.rs` | `rhvm-trace [--budget N] [--sequences] MISSION.scb`: prints the native calls of the startup |

## What the shipped scripts showed

1. `GOTO 0xffffffff` (`EndZoneEst_80000224` and `EndZoneSud_80000225` in `H10_Yor_VL.scb`, after
   `DisplayPopupText(2)`) ends the handler, as `VMCore::Run` does at `pc == -1`.
2. `Tac17_FoC_EC.scb` (`buches_b1_800000a2`, `rocher_b1_800000ab`) calls `RecordSendMessageWithArguments` after
   `EndSequence`. Such calls go to `NativeHost::on_unsequenced_record`.
3. `CreateRepulsivePoint` (#224): `notes/natives.json` says `(location, int, int, int)`, but the scripts convert
   arguments 1 and 2 with `ITOF`. `NativeArg::raw_u32` keeps the bits.
4. No `StartUp.Initialize` reads its parameter, and no object `Initialize` reads `GetScriptGlobal`.
5. Opcodes `0x09 0x10 0x16 0x17 0x1c 0x1f 0x20 0x21 0x23 0x2a 0x2c..=0x2f` and storage `G` never occur in the 39 files.

## Open questions

- Meaning of the `int` passed to `StartUp.Initialize`, `Hourglass`, `CheckVictoryCondition`, `Finalize`, `ReachPoint`,
  `IsTaken`, and of the two of `ActionChange` and `FilterAIEvent`.
- Whether Game.exe ignores `Record*` when `*0x6c0f78 == NULL` (point 2).
- Whether `FUN_0057adf0` reads arguments 1 and 2 of #224 as `f32`.
- Whether `StartUp.Initialize` runs before the object `Initialize` handlers, and whether `RETURN` clears `VMCore+0x2c`.
- Purpose of the natives marked `?` in `notes/natives.json` (`#17, #22, #23, #29, #106, #107, #139, #157,
  #171..=#174, #190, #225, #238, #253..=#255, #261, #262`).
