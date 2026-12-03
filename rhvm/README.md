# `rhvm` — Robin Hood: The Legend of Sherwood Script VM

Standalone, SDL-free Rust crate (`edition = "2024"`) implementing the `.scb` (`SBSCRIPT` v1.5) bytecode loader, 48-opcode VM interpreter, 265-entry native dispatch table, `BeginSequence` / `Record*` / `EndSequence` sequence builder, and the `rhvm-trace` CLI.

## Design

- **`src/scb.rs` (`Script`, `ScriptClass`, `Func`, `Quad`, `Instruction`)**: Parses `SBSCRIPT` v1.5 binary files (magic `"SBSCRIPT"`, version `1.5`, classes, `H` variable descriptors, function headers, and 9-byte `VMQuad` records), verifies exact EOF consumption, extracts trailing 8-hex-digit object IDs from class names, and provides `Script::verify_semantics()` mirroring `tools/rhscript.py check()`.
- **`src/value.rs` (`Value`, `NativeArg`)**: Models the VM's untyped 4-byte slot (`Value(u32)` for `i32`, `bool`, `f32` bit patterns, and engine handles) alongside `NativeArg`, which pairs each raw parameter with its typed `ArgKind` from `notes/natives.json`.
- **`src/natives_table.rs` (`NATIVES`, `NativeSig`, `ArgKind`)**: Checked-in generated table of all 265 native functions (indices `0..265`) derived from `../notes/natives.json`, including `ArgKind`, `ReturnKind`, `ThunkReturn`, `NameSource`, and `PurposeConfidence`.
- **`src/sequence.rs` (`Sequence`, `SequenceStep`, `RecordedAction`, `SequenceBuilder`)**: Models all 44 `Record*` natives as a typed `RecordedAction` enum grouped into `SequenceStep { level, action }` entries incremented by `IncrementSequenceLevel` (#32).
- **`src/host.rs` (`NativeHost`, `TraceHost`)**: `NativeHost::call(&mut self, index: u16, args: &[NativeArg]) -> Result<Value, HostError>` dispatches native calls by index. `TraceHost` logs every call with class/handler context, maintains plausible stateful defaults (script globals, campaign/NPC custom values, actor flags/properties, synthetic tagged handles with round-tripping `*Index` lookups, blazons, objectives, gate flags, bitwise ops), and collects completed `Sequence`s.
- **`src/vm.rs` (`MissionVm`, `VmInstance`, `EventHandler`)**: Instantiates one `VmInstance` (persistent `H` variable block) per class in the `.scb` file, executes handlers with an explicit instruction budget (`budget`) and call-depth cap (`max_call_depth = 256`), and provides `MissionVm::run_startup()` (`StartUp.Initialize(0)`, all object `Initialize()` handlers, `StartUp.PostInitialize()`).
- **`src/bin/rhvm-trace.rs`**: CLI `rhvm-trace [--budget N] [--sequences] MISSION.scb`.

## Opcode Coverage

All 48 opcodes (`0x00`..=`0x2f`) from `notes/scripts.md` are implemented:

| Range | Opcodes | Notes |
|---|---|---|
| `0x00..=0x04` | `EMPTY`, `NOP`, `PARAM`, `BEGINFUNC`, `ENDFUNC` | `EMPTY` and `ENDFUNC` return explicit `VmError`s |
| `0x05..=0x0a` | `CALL`, `RETURN`, `RETURNV`, `GETPARAM`, `SETPARAM`, `GETRETURN` | `RETURNV` writes caller's `last_call_return` before popping |
| `0x0b..=0x0d` | `NATIVEPARAM`, `NATIVECALL`, `NATIVEGETRETURN` | Validates arg count against `NATIVES[idx]`; applies thunk masking (`void`->0, `bool`->`& 0xff`) |
| `0x0e..=0x10` | `GOTO`, `IFNZ`, `IFZ` | `GOTO 0xffffffff` stops the handler cleanly |
| `0x11..=0x18` | `MOVI`, `MOVF`, `LDI`, `LDF`, `NEGI`, `NEGF`, `FTOI`, `ITOF` | 4-byte slot moves, loads, negations, and int/float casts |
| `0x19..=0x1f` | `ADDI`, `SUBI`, `MULI`, `DIVI`, `ORI`, `ANDI`, `XORI` | Wrapping signed 32-bit int arithmetic; `DIVI` by 0 errors |
| `0x20..=0x23` | `ADDF`, `SUBF`, `MULF`, `DIVF` | IEEE 754 `f32` arithmetic |
| `0x24..=0x29` | `LEI`, `LTI`, `GEI`, `GTI`, `NEI`, `EQI` | Signed `i32` comparisons storing `0`/`1` |
| `0x2a..=0x2f` | `LEF`, `LTF`, `GEF`, `GTF`, `NEF`, `EQF` | `f32` comparisons storing `0.0f32`/`1.0f32` bits (`0`/`0x3f800000`) |

## Assumptions & Observations

1. **`GOTO 0xffffffff` (`H10_Yor_VL.scb`)**: `EndZoneEst_80000224` and `EndZoneSud_80000225` contain an unresolved `GOTO -1` after `DisplayPopupText(2)`. `rhvm` treats `GOTO 0xffffffff` as stopping execution of the active handler cleanly (`return_value: None`), matching `VMCore::Run` exiting when `pc == -1`.
2. **Unsequenced `Record*` calls (`Tac17_FoC_EC.scb`)**: `buches_b1_800000a2.ActivatedByLever` (and `rocher_b1_800000ab`) calls `RecordSendMessageWithArguments` *after* `EndSequence()`. `MissionVm` routes `Record*` calls made outside `BeginSequence..EndSequence` to `NativeHost::on_unsequenced_record` instead of panicking or dropping them silently.
3. **`CreateRepulsivePoint` (#224) float arguments**: `notes/natives.json` types `#224` as `(location, int, int, int)`, whereas shipped scripts (`Emb01_FoA_EC.scb`, `H01_Lin_VL.scb`, etc.) convert arguments 1 and 2 with `ITOF` before pushing them (`30.0f32` = `0x41f00000`, `10.0f32` = `0x41200000`). `NativeArg::raw_u32()` preserves the exact 4-byte pattern so a host can recover the `f32`.
4. **Startup handler execution order & arguments**: `MissionVm::run_startup` runs `StartUp.Initialize(0)`, then every object class's `Initialize()`, then `StartUp.PostInitialize()`. Verified across all 39 `.scb` files that `StartUp.Initialize` never reads its single int parameter (`GETPARAM` count = 0) and no object `Initialize` reads `GetScriptGlobal`.
5. **Storage `G` and `SETPARAM` / `FTOI` / `NEGF` / unused opcodes**: 14 opcodes (`0x09`, `0x10`, `0x16`, `0x17`, `0x1c`, `0x1f`, `0x20`, `0x21`, `0x23`, `0x2a`, `0x2c..=0x2f`) and `G` storage never occur in the 39 shipped `.scb` files; their semantics follow `notes/scripts.md` (with `G` auto-resizing on write like `VMArray`).
6. **Float comparisons (`LEF..EQF`)**: Stored as `1.0f32.to_bits()` (`0x3f800000`) / `0.0f32.to_bits()` (`0`) per `notes/scripts.md` (`fild`/`fstp`), which also satisfies `IFNZ` (`!= 0`).
7. **Synchronous `SendMessage` / `Debrief` / `CallFilterAIEvent`**: In `TraceHost`, natives `#108`, `#109`, `#110`, and `#239` log the call and return defaults rather than recursively re-entering the VM; a full engine host can queue or dispatch `EventHandler::ProcessMessage` / `FilterAIEvent` / `Debrief` on `MissionVm`.

## Open Questions (to confirm against `Game.exe`)

- Exact meaning of the single `int` parameter passed by `Game.exe` to `StartUp.Initialize`, `StartUp.Hourglass`, `StartUp.CheckVictoryCondition`, `StartUp.Finalize`, `ReachPoint`, `IsTaken`, and the two `int` parameters of `ActionChange` and `FilterAIEvent`.
- Exact behavior of `Game.exe` when `Record*` is called with `*0x6c0f78 == NULL` (whether `Tac17_FoC_EC.scb`'s post-`EndSequence` `RecordSendMessageWithArguments` is ignored or dispatched immediately).
- Whether `#224 CreateRepulsivePoint` interprets args 1 and 2 as `f32` in `FUN_0057adf0` (and whether `notes/natives.json` should be updated to `location,float,float,int`).
- Whether `StartUp.Initialize` runs strictly before or after object `Initialize` calls in `Game.exe`, and whether `RETURN` (without `RETURNV`) leaves `VMCore+0x2c` untouched or clears it.
- Purpose of the 20 `?`-confidence natives in `notes/natives.json` (`#17, #22, #23, #29, #106, #107, #139, #157, #171..=#174, #190, #225, #238, #253..=#255, #261, #262`).
