# Mission scripts (`.scb`) and the script VM

Tool: `tools/rhscript.py` (`info`, `disasm [-o]`, `verify`, `stats`, `natives [--json [-o F]]`). Native table: `_SIG` in the tool.

Confidence tags: **[O]** observed in code/bytes.

[O] 39 files, 1,448 classes, 208,679 quads. BEGINFUNC sizes match the header. CALL targets function starts. Only two compiler-generated `GOTO -1` jumps fall out of range. All 42,734 NATIVECALL sites supply exactly the thunk’s NATIVEPARAM count.

Source modules (from assert paths): `P:\Robin Hood\VirtualMachine\{SCSerialize,SCQuad,VMCore,
SBSimpleVirtualMachine,VMArray}.cpp`, natives in `P:\Robin Hood\RHScript.cpp`. The game also
contains the compiler's error table (0x6be8a0 → "W04:Function already declared" … "E31:Switch
expression must be integer") — the language had functions, events, classes, native types,
break/continue, switch/case. Scripts were compiled from a temp `script.scs` by the level editor;
no source or native-declaration file ships with the game.

## File format [O] (reader `FUN_0063b2d0` SCSerialize, per-class `FUN_0063a940`)

All little-endian. `str32` = u32 length + bytes (no NUL). `str8` = u8 length + bytes.

```
"SBSCRIPT"                      8 bytes   (compared with 0x6be350; "corrupted file" otherwise)
f32  version = 1.5              (else "File version of .scb not good expecting %f got %f.")
u32  class_count
class_count × Class:
    str32 source_path           always "C:\DOCUME~1\ECoste\LOCALS~1\Temp\\script.scs"
    str32 class_name            "StartUp" (mission script) or "<object>_<8 hex id>"
    u32   var_count
    u32   var_block_size        bytes of class (H) variables
    var_count × Var:            (FUN_0063a5c0 → base symbol FUN_00639f80)
        u8    type              SCType: 1 bool, 2 int, 3 float, 4 void, 7 native type [O: 0x639f58 table]
        str8  native_type_name  "" for basic types, else "Actor" / "Location" (only ones seen)
        str32 name
        u32   offset            byte offset in the H block
    u32   func_count
    func_count × Func:          (FUN_0063b070; object 0x44 bytes, fields +0x14..+0x34)
        str32 name
        u32   start             quad index of BEGINFUNC [O: CALL operands use it]
        u32   f1                unused by the VM; correlated with param count (2..6; ≈ max(2, nparams[+1]))
        u32   ret_size          [O] 4 if function returns a value (RETURN a present), else 0 (see Function header fields)
        u32   param_size        [O] bytes of caller-pushed params, 4·nparams + ret_size (every CALL site)
        u32   locals_size       [O] = BEGINFUNC operand 1 ("slSizeOfVolatile")
        u32   temps_size        [O] = BEGINFUNC operand 2 ("slSizeOfTemporary")
    u32   quad_count
    quad_count × VMQuad (9 bytes on disk; 12 in memory: u8 op, pad[3], 8 operand bytes):
        u8    op
        u8[8] operands          see below
```
Observed var types in shipped data: int ×675, Actor ×11, Location ×5. Class names carry the
level object's ID (e.g. `hidden_pc01_800000c1` → object 0x800000c1); the disassembler uses
this to annotate 0x8000xxxx constants.

The `else` branch of the same functions is the *writer* (used by the editor/compiler): it writes
richer SCQuad objects (`FUN_0063bbe0`, `SCQuad::Serialize`) — the shipped files contain only
the already-lowered VM quads, so there is **no symbol/string table**: locals/temps/params are
anonymous offsets, and there are **no string constants** in the bytecode.

### Operand encoding [O] (`FUN_0063c360` InitializeVMQuadWithSCQuad, `FUN_0063c5e0`)
Operand area = `u16 a @+0, u16 b @+2, u16 c @+4` or `u16 a @+0, u32/i32/f32 c @+4` or `u32 @+0`.
A u16 symbol operand = `storage<<14 | byte_offset` (low 14 bits):

| bits | letter | SCSymbol storage | VM location | use |
|---|---|---|---|---|
| 00 | G | 2 | `VMCore+0x08` block | never used by shipped scripts, so without effect [O] |
| 01 | H | 3 | `VMCore+0x1c` block | class variables (named in the file) [O] |
| 10 | S | 4,5 | top frame `+0x0c` block | function locals ("volatile") [O] |
| 11 | T | 6 | top frame `+0x14` block | compiler temporaries [O] |

All values are 4 bytes (int, bool, float bit-pattern, or engine pointer/handle).
SCQuadArg text form (debug printer `FUN_0063b9d0`): prefixes `*@` (deref, ref=-1), `@`, `&@`
(address-of, ref=1); storage letters G/H/S/T; arg kinds 1=symbol, 2=int const, 3=float const.
In the VM form no by-reference operands remain: the 9-byte disk quad has no ref field [D].

## Instruction set [O] (dispatch `FUN_00639370` VMCore::Run, handlers 0x634bf0–0x638e90)
`a := b OP c` for the 3-operand ops. pc = quad index within the class (`VMCore+0x24`).

| op | name | operands | semantics | handler |
|---|---|---|---|---|
| 00 | EMPTY | – | error "VMCore::Empty", pc=-1 (stop) | 634bf0 |
| 01 | NOP | – | | 634c20 |
| 02 | PARAM | a | append a (4 B) to pending script-call param block (`VMCore+0x0c`) | 634c30 |
| 03 | BEGINFUNC | u16 locals, u16 temps | allocate frame blocks | 634d30 |
| 04 | ENDFUNC | – | error "EndFunction: add a Return !!!" (never reached) | 634d80 |
| 05 | CALL | u32 quad | push frame (takes param block, return pc=pc+1), pc=quad | 634db0 |
| 06 | RETURN | – | pop frame, pc = saved return pc; **-1 ⇒ Run() returns** | 634dd0 |
| 07 | RETURN a | a | store a as return value (`VMCore+0x2c` and caller frame), then RETURN | 634de0 |
| 08 | GETPARAM | a, u32 off | a := frame.params[off] | 634eb0 |
| 09 | SETPARAM | a, u32 off | frame.params[off] := a (unused in data) | 634fa0 |
| 0a | GETRETURN | a | a := return value of last CALL | 635090 |
| 0b | NATIVEPARAM | a | append a to native arg buffer (`VMCore+0x30`, len `+0x34`) | 635150 |
| 0c | NATIVECALL | u32 idx | `VMCore+0x38 = natives[idx](&argbuf)` (table `*0x6c1944`) | 635210 |
| 0d | NATIVEGETRETURN | a | a := `VMCore+0x38` | 635240 |
| 0e | GOTO | u32 quad | | 635320 |
| 0f | IFNZ | a, u32 quad | if a≠0 goto (compiler emits `IF t != 0 GOTO`) | 635330 |
| 10 | IFZ | a, u32 quad | if a=0 goto (unused in data) | 6353f0 |
| 11 / 12 | MOVI / MOVF | a, b | a := b (4-byte copy) | 6354b0/635630 |
| 13 | LDI | a, i32 | a := int constant | 6357b0 |
| 14 | LDF | a, f32 | a := float constant | 6358a0 |
| 15 | NEGI | a, b | a := -b | 635990 |
| 16 | NEGF | a, b | a := -b (float) [O] (`0x635be8`) | 635b20 |
| 17 | FTOI | a, b | a := (int)b (`__ftol`) | 635cb0 |
| 18 | ITOF | a, b | a := (float)b [O] (`0x635f18`) | 635e50 |
| 19–1f | ADDI SUBI MULI DIVI ORI ANDI XORI | a,b,c | int (DIVI = idiv quotient) | 635fd0… |
| 20–23 | ADDF SUBF MULF DIVF | a,b,c | x87 float | 636f80… |
| 24–29 | LEI LTI GEI GTI NEI EQI | a,b,c | a := (b op c) ? 1 : 0 (int) | 637840… |
| 2a–2f | LEF LTF GEF GTF NEF EQF | a,b,c | float compare; result stored as **float** 0.0/1.0 (`fild`/`fstp`) | 638440… |

Opcode ids equal the compiler's SCQuad ids (`*param_2 = *param_1` in 0x63c360) [O]. The
debug printer strings (`IF ( `, `) THEN GOTO`, `NATIVECALL`, `:= NATIVEGETRETURN`,
`slSizeOfVolatile`, `+I -I *I /I +F … ==F`) match this table.
Ops 0x10 IFZ, 0x09 SETPARAM, 0x16, 0x17, 0x1c, 0x1f, 0x20, 0x21, 0x23, 0x2a, 0x2c–0x2f never
appear in the shipped files (`rhscript.py stats`).

Compiler oddities [O]: every function ends `NOP, RETURN, RETURN, ENDFUNC`; conditions are
`LDI t,const; EQI t2,x,t; IFNZ t2 → then; GOTO else`. `H10_Yor_VL.scb` classes
`EndZoneEst_80000224`/`EndZoneSud_80000225` contain `GOTO 0xffffffff` (an unpatched jump,
probably break/continue) — a reimplementation should treat it as "stop" or skip it.

## VM model
- One `VMCore` per engine object with a script [O]: each object holds its own (`0x6390b0`; the handler wrappers take
  `[obj+0x60 / +0x64 / +0x15c / +0x160]`). The program (`+4`, classes and quads) is shared; `0x639270` finds the class by name
  (`+0x40`) and allocates that object's class variables (`+0x1c`). Quads are indexed per class [O].
- Frame (0x1c bytes, `FUN_0063a250`) [O]: +0 param block (taken from pending PARAM buffer),
  +4 return value, +8 return pc, +0xc locals block (S), +0x14 temps block (T); call stack list
  at `VMCore+0x14`, depth `VMCore+0x18`.
- RETURNV (`0x634de0`) stores the value in `VMCore+0x2c` and, when the depth is not 1, in the **caller's** frame `+4`,
  then pops (`0x63a320` returns the frame's return pc). GETRETURN (`0x635090`) reads the top frame's `+4`, by then the
  caller's. The engine reads a handler's value from `+0x2c` (`0x639360`) [O].
- Run loop (`FUN_00639370`): fetch quad `pc`, dispatch; exits only when RETURN pops a frame
  whose return pc is -1, i.e. the engine calls a handler synchronously to completion [O]. There
  is **no yield/wait opcode**: long-running behaviour is done with engine "sequences"
  (`BeginSequence` #30 … `Record*` natives … `EndSequence` #31) and timers/events [O: no yield opcode in the 48-case dispatch].
- Native calling convention [O]: arguments are pushed in source order into a byte buffer
  {ptr,len}; each engine thunk (0x404a80–0x407590) pops its args from the end, calls the
  RHScript.cpp implementation (cdecl) and returns eax (void thunks return 0; bool thunks
  `and eax,0xff`). Return value read via NATIVEGETRETURN. Floats travel as raw 4-byte patterns.
- Engine entry points are looked up **by function name** [O: name strings at 0x6a6ba0–0x6a6d00
  wrapped by static initialisers such as `FUN_004030a0` → `FUN_00639300`]. Handlers and their
  shapes and engine call sites below.

### Function header fields [O unless marked]
Each function record is `name, start, f1, f2, f3, f4, f5`:
- `f2` = return-value size (0 or 4); `f3` = parameter-block bytes = `4*nparams + f2`. Verified on
  every script CALL site: the number of preceding PARAMs equals `(f3-f2)/4` and GETPARAM
  offsets are P0, P4, … for params with the return slot after them.
- `f1` = `nparams + 1` (minimum 2) for every function that scripts CALL [D: all
  called functions]. The VM works from `f2`/`f3`, so it changes nothing. Only exception:
  `HandleEvent` (f1=3, f2=0, f3=4; 73 classes) — never CALLed by scripts and never looked up by
  the engine (no name string), so it is dead code.
- `f4`/`f5` = BEGINFUNC locals / temporaries sizes.
The disassembler prints `nparams= ret= parambytes= (f1=) locals= temps=`.

### Engine-called handlers [O]
Mechanism: per handler a thiscall wrapper pushes each argument with `FUN_006392e0(&v,4)`,
calls the script function **by name** via `FUN_00639300`, and (if it returns) reads the value
with `FUN_00639360`. Name strings 0x6a6ba0–0x6a6d00, plus `"Debrief"` 0x6b090c. Before
dispatching, the engine stores the relevant actor in `*0x6c100c`, read by native #74
`GetContextActor` (the entering actor for Enter/ExitZone, the object itself for ActivatedBy*).

| handler | params (×4 B) | returns | engine wrapper ← call sites / when |
|---|---|---|---|
| Initialize | StartUp 1, objects 0 (some objects ret int) | StartUp int | 0x4030a0 ← 0x46e94a, 0x4a1418; 0x4034e0 ← 0x4bbef9; 0x404080 (StartUp) ← 0x4c3779; 0x404780 ← 0x4b9fbd; 0x408660 ← 0x551d4b; 0x408900 ← 0x57faa5 — level/object creation |
| PostInitialize | 0 | no | 0x404570 ← 0x510074 (StartUp, after all Initialize) |
| Hourglass | StartUp 1 / objects 0 | StartUp int | 0x404180 ← 0x4c71af (StartUp), 0x404960 ← 0x4b9f79 (objects) — periodic tick |
| CheckVictoryCondition | 1 | int | 0x404280 ← 0x4c71e6 (same routine, right after Hourglass); scripts set #28 SetMissionEndState |
| Finalize | 1 | no | 0x404480 ← 0x4c7036, 0x4c70c5 (mission end) |
| ProcessMessage | 3: msg, arg1, arg2 | no | objects 0x4033b0 ← 0x467861 (order type 0xf in FUN_00467230); StartUp 0x404380 ← 0x4caa03. Args = order fields 3/4/5 set by #109/#110/#43/#44/#70/#71 |
| ActionChange | 2: new action id, previous action id | no | 0x403190 ← 0x4644f4 (`FUN_00464230`, any character whose current element's action id changes; 283 = none) [bin], see `notes/script-runtime.md` |
| FilterAIEvent | 2 | int | 0x4032a0 ← 0x40ddc4, 0x4108bc, 0x434fc7 (NPC AI) and native #108 |
| ActivatedBy{Arrow,Sword,Hand,Lever,Search,Stone,Apple,Heal,Money} | 1: acting actor | bool (ignored) | wrappers 0x4035d0..0x403dd0, jump table 0x4bc374 on order types 0x93..0x9b via FUN_004bae60; only if scripting enabled (`*0x6c0691`) and object+0x154 |
| ActivatedByListenable | 1 | bool | 0x403ed0 ← 0x4bc3f9 |
| EnterZone / ExitZone | 1: actor | int | 0x4089f0 ← 0x57fd56 (FUN_0057fcc0) / 0x408af0 ← 0x57fea2 (FUN_0057fdb0); only sectors with script flag +0xb8; re-fires for a body carried by a PC (+0x5cc) |
| ReachPoint | 1 | int | 0x408750 ← 0x4105e7, 0x4ac036 |
| IsTaken | 1 | int | 0x404860 ← 0x4ba521 |
| Debrief | — | — | only from native #239 |

Not engine-called: `HandleEvent` (dead), `EnterGame` (ordinary script function in one file).
Arguments [O]: Initialize gets 0 (`0x4c3774`); Hourglass and CheckVictoryCondition the mission's seconds (ticks / 25,
`0x4c7196`; the check runs every third second or when `+0x4a56` asks for it, `0x4c71c6`); Finalize 0 when won
(`0x4c7030`), 1 when lost (`0x4c70c3`); ReachPoint the arriving actor; IsTaken the taker (`0x4ba51a`). ActionChange and
FilterAIEvent: see [events](script-runtime.md).

**Message ids** [O]: ProcessMessage ids are entirely script-defined (no engine-generated ids
were found); sent ranges include 0–40, 100–112, 200/201, 1000–1008, 2000–2010, 2987–3017,
4000–4008, 5000/5001. Ids handled but never sent by any script: objects 105, 113, 1007;
StartUp 444, 8888 (dead or debug).

### Global storage [O]
The VM `G` storage class (VMCore+0x08) is never used by shipped scripts. Cross-class state is
kept via natives #0 InitScriptGlobal / #1 SetScriptGlobal / #2 GetScriptGlobal, an id-indexed
int vector at `*0x6c0a88 + 0x4c5c` (auto-grown by #0, FUN_004e3d20). Per-class state lives in H
variables; per-NPC state in #197/#198 custom values; campaign state in #195/#196.

### Actor handle types [O] (actor+4 type word, used by #76–#84)
`&3`: 0 character, 1 background animation/FX, 2 cart, 3 object. Characters: `&7==4` human,
`&7==0` animal; `&0xf==0xc` PC, `==4` NPC, `==9` target; `&0x1f==0x14` soldier, `==4`
civilian. Object subtype at +0xb0 (0xc scroll, 0x1a..0x20 special items #215). Other fields:
+0x12 active, +8 blipped, +0x50 position node.

## Native functions
[O] `FUN_004075c0` registers 265 fixed indices (`*0x6c1948 = 0x109`, table `*0x6c1944`). No names ship. Thunks give arity and return width. Export with `rhscript.py natives --json`.

- src: E = error string, I = inferred name.
- conf: O = observed purpose, I = inferred, ? = placeholder.

- **args/ret kinds**: int, bool, float, actor, pc, npc, human, soldier, object, scroll, target,
  anim (background-animation actor), gate, patch, location, zone (sector location), sound,
  building, path, text, msg, anim_id, action, dir, posture, style, repulsor, any.
  Floats (raw 4-byte pattern) only in #19, #21, #35, #57/#70/#71 (distance), #213 [O from
  the impls' `fld` use and script constants]; #25 takes an int and converts it.
- Handle-returning natives return engine pointers; 0 = NULL (#111/#159 return a literal 0).
- Sequences: #30 BeginSequence … `Record*` … #31 EndSequence; Record* natives append orders to
  the current sequence object (`0x6c0f78`, level `0x6c0fa4`) instead of acting immediately.

| # | name | src | conf | args | ret | uses | impl | description |
|---|---|---|---|---|---|---|---|---|
| 0 | InitScriptGlobal | I | O | int, int | void | 107 | 0x577090 | Grow the engine script-global vector (engine+0x4c5c) to hold id and store value |
| 1 | SetScriptGlobal | I | O | int, int | void | 192 | 0x5770b0 | Store value in script global [id] |
| 2 | GetScriptGlobal | I | O | int | int | 201 | 0x577100 | Read script global [id] |
| 3 | GetActor | I | O | int | actor | 9091 | 0x571590 | Actor handle by level index (0x6c0f34 list, then engine+0x497c) |
| 4 | GetGate | I | O | int | gate | 460 | 0x5716a0 | Gate/door handle by level index |
| 5 | GetPatch | I | O | int | patch | 896 | 0x571700 | Patch handle by level index |
| 6 | GetLocation | I | O | int | location | 2470 | 0x5714f0 | Location (point/zone) handle by level index |
| 7 | GetSoundSource | I | O | int | sound | 4 | 0x5755f0 | Sound-source handle by level index |
| 8 | GetBuilding | I | I | int | building | 81 | 0x571760 | Building handle by index (level+0x40c4) |
| 9 | GetPath | I | I | int | path | 689 | 0x571780 | Patrol path handle by index (0x6c0b9c+8) |
| 10 | GetActorIndex | I | O | actor | int | 342 | 0x579bd0 | Reverse lookup: level index of actor, -1 if none |
| 11 | GetGateIndex | I | O | gate | int | 0 | 0x579c90 | Reverse lookup of a gate, -1 if none |
| 12 | GetPatchIndex | I | O | patch | int | 5 | 0x579d00 | Reverse lookup of a patch, -1 if none |
| 13 | GetLocationIndex | I | O | location | int | 25 | 0x579d70 | Reverse lookup of a location (level+0x40e4), -1 if none |
| 14 | GetSoundSourceIndex | E | O | sound | int | 0 | 0x579de0 | Reverse lookup of a sound source, -1 if none |
| 15 | GetBuildingIndex | I | O | building | int | 0 | 0x579e80 | Reverse lookup of a building, -1 if none |
| 16 | GetPathIndex | I | O | path | int | 3 | 0x579ef0 | Reverse lookup of a path, -1 if none |
| 17 | ShowDialogBox | I | O | int | void | 1 | 0x5714a0 | Modal .red dialogue menu (RHMenuDialogue, FUN_0052b070) |
| 18 | CameraScrollTo | I | O | location | bool | 2 | 0x571270 | Scroll camera to location (speed 2.0); error on NULL |
| 19 | CameraMoveTo | I | O | location, float | bool | 1 | 0x571330 | Move camera to location at given speed |
| 20 | CameraJumpTo | I | O | location | bool | 18 | 0x5713f0 | Jump camera to location ("Trying to move the camera to NULL") |
| 21 | SetZoom | I | O | float | bool | 8 | 0x571200 | Set map zoom (0.5 / 1.0 / 2.0) |
| 22 | ShowMinimap | I | O | bool | bool | 0 | 0x5714b0 | Shows (1) or hides (0) the minimap with its slide, FUN_0054b150(p,0) on 0x6c0c50; returns 1. The immediate form of RecordDisplayMap |
| 23 | OpenCheatConsole | I | O |  | void | 0 | 0x576170 | game+0xdc 0x5ef380(1), then posts option message 0x24, whose listener (0x512876) opens the cheat console FUN_005138b0 like F11; engine has no console |
| 24 | SetMinimapDisplay | I | O | actor, int | void | 16 | 0x5788a0 | Minimap dot code for actor (0,1,100-102,111,200-202,222,300-302,333,500,666) |
| 25 | ForceEmergencyBox | I | O | zone, int | void | 0 | 0x578c70 | Zone must be a sector without a name (+0xb8); 0x57ff70 sets flags +0x30 = 0x20000 and +0xf0 = n. Losing bit 8 takes it off the tracker 0x46ea20, so its member list freezes |
| 26 | AddObjective | I | I | text, bool | void | 167 | 0x5785b0 | Add mission objective (text id, primary flag) to engine+0x42f4 |
| 27 | CompleteObjective | I | I | text | void | 125 | 0x5785d0 | Mark objective done (FUN_005a2df0) |
| 28 | SetMissionEndState | I | I | int | void | 55 | 0x570a30 | Mission result 0 running / 1 / 2 (0x6c0fa8+0x4a58); used by CheckVictoryCondition |
| 29 | SetMissionEndFlag | I | O |  | void | 5 | 0x578c60 | engine+0x4a56 = 1: run CheckVictoryCondition on this tick |
| 30 | BeginSequence | I | O |  | bool | 1615 | 0x570f00 | Open a recorded sequence (error text says "Script error in Start") |
| 31 | EndSequence | I | O |  | bool | 1615 | 0x571020 | Close and launch the current sequence (error text "Script Error in Thanx") |
| 32 | IncrementSequenceLevel | I | O |  | int | 3914 | 0x571100 | Increment sequence nesting level, returns it |
| 33 | RecordScrollCameraTo | E | O | location | bool | 176 | 0x572ab0 | Sequence: scroll camera to location |
| 34 | RecordJumpCameraTo | E | O | location | bool | 114 | 0x572ba0 | Sequence: jump camera to location |
| 35 | RecordSetZoom | E | O | float | bool | 85 | 0x572d50 | Sequence: set zoom |
| 36 | RecordDisplayMap | E | O | int | bool | 0 | 0x572e40 | Sequence: show/hide map |
| 37 | RecordActionAvailable | E | O | pc, action, bool | bool | 0 | 0x577d30 | Sequence: enable/disable a PC action |
| 38 | RecordCharacterAvailable | E | O | pc, bool | bool | 5 | 0x577e70 | Sequence: enable/disable a PC |
| 39 | RecordLockCameraOn | E | O | actor | bool | 7 | 0x577f30 | Sequence: lock camera on actor |
| 40 | RecordClearCameraLock | E | O |  | bool | 7 | 0x577fe0 | Sequence: clear camera lock |
| 41 | RecordPlayDialog | E | O | text | bool | 24 | 0x572a20 | Sequence: play dialog id |
| 42 | RecordMoveCameraTo | E | O | location, int | bool | 20 | 0x572c70 | Sequence: move camera to location at speed |
| 43 | RecordSendMessage | E | O | actor, msg | void | 949 | 0x578cb0 | Sequence: send message (actor NULL = StartUp) |
| 44 | RecordSendMessageWithArguments | E | O | actor, msg, int, int | void | 507 | 0x578e50 | Sequence: send message with two args |
| 45 | RecordMove | E | O | actor, location, style | bool | 359 | 0x5740b0 | Sequence: move actor to location (0 walk, 1 run, 2 ?) |
| 46 | RecordEnterGame | E | O | actor, location, dir, style | bool | 19 | 0x577650 | Sequence: actor enters map at location |
| 47 | RecordMoveAndFace | I | I | actor, location, dir, style | bool | 15 | 0x5779a0 | Sequence: move to location then face direction (no name string) |
| 48 | RecordTurnTo | E | O | actor, location | bool | 527 | 0x574e70 | Sequence: turn actor towards location |
| 49 | RecordPlayAnim | E | O | actor, anim_id | bool | 248 | 0x573190 | Sequence: play animation once |
| 50 | RecordPlayAnimLoop | E | O | actor, anim_id | bool | 52 | 0x573280 | Sequence: loop animation |
| 51 | RecordPlayAnimFreeze | E | O | actor, anim_id | bool | 676 | 0x573370 | Sequence: play animation and hold last frame |
| 52 | RecordLockAI | E | O | actor | bool | 108 | 0x575120 | Sequence: lock AI of actor |
| 53 | RecordUnlockAI | E | O | actor | bool | 393 | 0x5751d0 | Sequence: unlock AI of actor |
| 54 | RecordLockUser | E | O |  | bool | 162 | 0x5753d0 | Sequence: lock player input |
| 55 | RecordUnLockUser | E | O |  | bool | 161 | 0x575470 | Sequence: unlock player input |
| 56 | RecordTimer | E | O | int | bool | 1604 | 0x575350 | Sequence: wait N ticks |
| 57 | RecordSeekActor | E | O | actor, actor, style, float | bool | 0 | 0x573d10 | Sequence: actor walks/runs to within distance of target |
| 58 | Stub58 | I | O | any | bool | 1 | 0x6390a0 | Stub: returns 0 |
| 59 | RecordAction | E | O | actor, action, int | bool | 26 | 0x573450 | Sequence: actor performs action (1=face dir, 4=bow shoot, 5=sword strike, 6=stand; others logged once) |
| 60 | RecordReplaceAnim | E | O | actor, anim_id, anim_id | bool | 0 | 0x574f80 | Sequence: replace one animation by another |
| 61 | RecordRestoreAnim | E | O | actor, anim_id | bool | 0 | 0x575050 | Sequence: restore replaced animation |
| 62 | RecordSpeakPC | E | O | pc, text, int | bool | 10 | 0x5730b0 | Sequence: PC speech |
| 63 | RecordTakeCorpse | E | O | pc, actor, bool | bool | 0 | 0x574a70 | Sequence: PC picks up body (run flag) |
| 64 | RecordEnterBuilding | I | I | actor, location, style | bool | 25 | 0x574860 | Sequence: enter building via door within 300 px of location |
| 65 | RecordLeaveCorpse | E | O | pc | bool | 0 | 0x574db0 | Sequence: PC drops carried body |
| 66 | RecordRestartAnimation | I | I | anim | bool | 0 | 0x570dd0 | Sequence: restart/stop background animation (FUN_005bd5b0(0); SetAnimationState error text) |
| 67 | RecordStartMobileElement | E | O | int | void | 0 | 0x5783b0 | Sequence: start mobile element |
| 68 | RecordStopMobileElement | E | O | int | void | 0 | 0x578430 | Sequence: stop mobile element |
| 69 | RecordSpeak | E | O | human, text | bool | 188 | 0x572ef0 | Sequence: NPC/PC speech id (<120) |
| 70 | RecordSeekActorMessage | E | O | actor, actor, style, float, actor, msg | bool | 4 | 0x573da0 | Sequence: seek target then send message to msgTarget |
| 71 | RecordSeekActorMessageWithArguments | E | O | actor, actor, style, float, actor, msg, int, int | bool | 0 | 0x573f00 | Same, message >= 1000 with two args |
| 72 | RecordActiveMobileElement | E | O | int | void | 10 | 0x5784b0 | Sequence: activate mobile element |
| 73 | RecordDeactivateMobileElement | E | O | int | void | 11 | 0x578530 | Sequence: deactivate mobile element |
| 74 | GetContextActor | I | O |  | actor | 1622 | 0x578050 | Returns *0x6c100c: actor the current handler is about (zone enterer, activated object, ...) |
| 75 | GetNumberOfActors | I | O |  | int | 159 | 0x5714d0 | Number of level actors |
| 76 | IsActorAnimation | I | O | actor | bool | 0 | 0x570a70 | actor type&3 == 1 (background animation) |
| 77 | IsActorObject | E | O | actor | bool | 0 | 0x570ae0 | type&3 == 3 |
| 78 | IsActorCharacter | E | O | actor | bool | 0 | 0x570a90 | type&3 == 0 |
| 79 | IsActorPC | E | O | actor | bool | 376 | 0x570b80 | type&0xf == 0xc |
| 80 | IsActorNPC | E | O | actor | bool | 35 | 0x570c10 | type&0xf == 4 |
| 81 | IsActorSoldier | E | O | actor | bool | 51 | 0x570c60 | type&0x1f == 0x14 |
| 82 | IsActorCivilian | E | O | actor | bool | 2 | 0x570cb0 | type&0x1f == 4 |
| 83 | IsActorAnimal | E | O | actor | bool | 0 | 0x570bd0 | character with type&7 == 0 |
| 84 | IsActorCart | E | O | actor | bool | 0 | 0x570b30 | type&3 == 2 |
| 85 | IsNull | I | O | any | bool | 225 | 0x570a50 | handle == 0 |
| 86 | IsSame | I | O | any, any | bool | 116 | 0x570a60 | handle == handle |
| 87 | IsActorDead | E | O | actor | bool | 25 | 0x579a70 | vfunc +0x48 |
| 88 | IsActorKO | E | O | actor | bool | 1 | 0x579ac0 | knocked out |
| 89 | IsActorTied | E | O | actor | bool | 3 | 0x579b10 | state 0x12 |
| 90 | IsActorHS | E | O | actor | bool | 159 | 0x579b60 | dead, tied or KO ("hors service") |
| 91 | GetPosture | I | O | human | posture | 1 | 0x5762d0 | Posture code (0,2,4..16,666) |
| 92 | SetPosture | I | I | human, posture | void | 1 | 0x5763e0 | Set posture: 0..17 pick postures, 100 = sprite posture 0x17 (H07 contest archer; `notes/ai.md`) |
| 93 | GetActorDirection | I | O | actor | dir | 58 | 0x571a70 | Facing 0..15 |
| 94 | SetActorDirection | I | O | actor, dir | bool | 10 | 0x571ab0 | Set facing |
| 95 | GetActorLocation | E | O | actor | location | 359 | 0x5717a0 | Allocates a temporary location at the actor position |
| 96 | SetActorLocation | I | O | actor, location | bool | 644 | 0x5718d0 | Teleport actor, its order goes on from there (NULL location = remove from map; see `script-runtime.md`) |
| 97 | IsCharacterInside | I | O | actor, zone | bool | 179 | 0x571de0 | Actor is inside zone |
| 98 | IsActorInBuilding | I | I | actor, building | bool | 20 | 0x577cf0 | Actor inside building (0 = any interior) |
| 99 | UnBlip | E | O | actor | bool | 225 | 0x570e70 | Clear blipped flag (actor+8) |
| 100 | GetMovementStyle | E | O | actor | bool | 0 | 0x571550 | Returns 1 if actor+0x144 movement style == 3 (running) |
| 101 | GetAction | E | O | actor | action | 3 | 0x578060 | Current active action/order id of actor (0 when idle) [eng]; Game.exe: element `+0x24`, or `0x11b` without an element [bin] |
| 102 | InflictPain | I | I | actor, int, bool | void | 39 | 0x577500 | Damage actor by amount |
| 103 | StopActor | I | O | actor | bool | 42 | 0x571b30 | Stop current movement/orders |
| 104 | NPCSees | I | O | npc, human | bool | 0 | 0x578160 | NPC can see character: FUN_00489e80, visibility FUN_00489680 > 0 |
| 105 | EnableViewCone | I | O | npc | void | 0 | 0x5786b0 | Sets game+0xd4, the NPC whose view cone is drawn (with debug flag 0x6c068d: kills him instead) |
| 106 | GetDisplayOutlines | I | O |  | bool | 0 | 0x578820 | Reads options+0x17, the Display outlines option |
| 107 | SetDisplayOutlines | I | O | bool | void | 0 | 0x578830 | If different, posts option message 0x27, which toggles options+0x17 (the CapsLock key) |
| 108 | CallFilterAIEvent | I | O | any, int, int | bool | 0 | 0x578690 | Runs the actor's script handler FilterAIEvent(arg2,arg3) (FUN_004032a0 on actor+0x108); result != 0 |
| 109 | SendMessage | I | O | actor, msg | void | 198 | 0x578d80 | Call ProcessMessage(msg,0,0) on actor script (NULL = StartUp) |
| 110 | SendMessageWithArguments | I | O | actor, msg, int, int | void | 21 | 0x578f20 | ProcessMessage(msg,a1,a2) |
| 111 | GetNullActor | I | O |  | actor | 929 | 0x579a20 | Returns 0 (shared thunk with #159) |
| 112 | Select | E | O | int | bool | 4 | 0x578710 | Select PCs by mask (31 all, 0 none) ("For the method Select") |
| 113 | Deactivate | I | O | actor | bool | 850 | 0x575640 | Deactivate actor (actor+0x12) |
| 114 | Activate | E | O | actor | bool | 592 | 0x5756f0 | Activate actor |
| 115 | SetActionAvailable | I | O | pc, action, bool | bool | 0 | 0x575760 | Enable/disable HUD slot 0..=5 (HUD msg 0x1d/0x1c) |
| 116 | SetCharacterAvailable | I | O | pc, bool | bool | 0 | 0x575870 | Enable/disable PC |
| 117 | SetProperty | I | O | actor, int, int | bool | 40 | 0x572300 | Property 0 arrows, 1 money, 2 life, 3 concussion, ... |
| 118 | GetProperty | I | O | actor, int | int | 22 | 0x571fb0 | Read property |
| 119 | IsAnyCivilianDead | I | O |  | bool | 1 | 0x5761f0 |  |
| 120 | IsAnySoldierDead | I | O |  | bool | 0 | 0x576260 |  |
| 121 | GetMaxSoldierAlertState | I | O |  | int | 0 | 0x576a30 | 0..2 |
| 122 | GetMaxCivilianAlertState | I | I |  | int | 0 | 0x576af0 | 0..2 |
| 123 | SetAlertState | I | O | npc, int | bool | 0 | 0x575af0 | 0 calm, 1 suspicious, 2 alert |
| 124 | GetAlertState | I | O | npc | int | 0 | 0x575bf0 |  |
| 125 | SetAIState | I | O | npc, int | bool | 65 | 0x575c80 | AI state (1,3,7,...) |
| 126 | GetAIState | I | O | npc | int | 18 | 0x575e20 |  |
| 127 | SetAIAttitude | E | O | npc, int | bool | 0 | 0x575ee0 | Obsolete: only raises an error |
| 128 | GetAttitude | I | O | npc | int | 103 | 0x575f00 |  |
| 129 | SetAILevel | I | O | npc, int, int | bool | 0 | 0x575f70 | No-op |
| 130 | StareAtActor | I | O | npc, actor, int | void | 3 | 0x575fc0 | No effect: calls the empty `0x486f50` (`ret 8`) |
| 131 | StareAtLocation | I | O | npc, location, int | void | 0 | 0x5760b0 | No effect: calls the empty `0x486f50` (`ret 8`) |
| 132 | SetPatrolPath | I | O | npc, path | void | 455 | 0x576c50 |  |
| 133 | SetPost | I | O | npc, location, dir | void | 110 | 0x576cc0 | Guard post and facing |
| 134 | LockAI | I | O | actor, bool | void | 726 | 0x576d80 |  |
| 135 | UnlockAI | I | O | actor | void | 347 | 0x576e00 |  |
| 136 | ForceBattleDecision | I | O | soldier, int | void | 0 | 0x576eb0 | Soldier +0xa14 = n+3 (n 0..16, 99 = 0, +100 = flag in +0xa18); nothing reads +0xa14/+0xa18 |
| 137 | MakeNoise | E | O | location, int | void | 43 | 0x571160 | Noise at location (0/1 loudness) |
| 138 | Freeze | I | O | human, bool | void | 0 | 0x576bb0 |  |
| 139 | SetActorsFrozen | I | O | bool | void | 4 | 0x576c30 | engine+0x4d84: skips actor AI and sight updates and sprite animation while set |
| 140 | SetPathWalkingStyle | I | O | npc, style | void | 158 | 0x5780d0 | 0 walk / 1 run |
| 141 | GetRank | I | O | soldier | int | 0 | 0x579a30 | Soldier AI role: [+0xa1c]+0x58 |
| 142 | IsAnimationActive | E | O | anim | bool | 0 | 0x570d00 |  |
| 143 | SetAnimationState | E | O | anim, bool | bool | 20 | 0x570d80 |  |
| 144 | IsPatchActive | I | O | patch | bool | 150 | 0x570e20 | First byte of patch |
| 145 | ActivatePatch | I | O | patch | bool | 659 | 0x570e30 | `FUN_00550150`: off → on (`0x5501d1`); on + repeatable (`[patch+1] == 0`, i.e. `flags[0] != 0`) → off (`0x550174..0x5501cf`); on + one-shot → ignored (`0x550179`). `0x95` is a `SetAnimation` id (`FUN_005b76e0` at `0x550194`/`0x5501dd`), not a sound |
| 146 | DeactivatePatch | I | O | patch | bool | 1 | 0x570e50 | `FUN_00550220`: always `[patch+0] = 0` (`0x550240`); `0x94` is a `SetAnimation` id (`0x550261`), not a sound |
| 147 | StopAllScriptSounds | I | I |  | bool | 0 | 0x575510 |  |
| 148 | RestartAmbientSounds | I | I |  | bool | 0 | 0x575530 |  |
| 149 | PlaySoundSource | I | I | sound | bool | 3 | 0x575560 |  |
| 150 | StopSoundSource | I | I | sound | bool | 1 | 0x575590 |  |
| 151 | DestroySoundSource | I | I | sound | bool | 0 | 0x5755c0 |  |
| 152 | RemoveActorFromBuilding | I | O | actor | bool | 4 | 0x577150 |  |
| 153 | RemoveActorFromScriptZone | I | O | actor, zone | bool | 0 | 0x577220 | Takes an actor that is inside a script zone (+0xbc==2) out of its member list and runs ExitZone if the zone is named (0x57fdb0) |
| 154 | AddActorToScriptZone | I | O | actor, zone | bool | 0 | 0x577390 | Wants the actor already inside; warns "entering a script sector twice" and runs EnterZone again (0x57fcc0) |
| 155 | Stub155 | I | O | any | void | 1 | 0x578c50 | No-op |
| 156 | PutActorInBuilding | I | O | actor, building | void | 61 | 0x5781f0 |  |
| 157 | SetSectorActive | I | O | zone, bool | void | 0 | 0x5782a0 | Sets zone+0x34 and byte +8 of its grid entries; only the grid queries 0x4e89d0/0x4e8fc0 read them |
| 158 | GetFirstActorInSector | I | O | zone | actor | 0 | 0x571ea0 | First actor inside zone (0 if empty) |
| 159 | GetNullLocation | I | O |  | location | 126 | 0x579a20 | Returns 0 (shared thunk with #111) |
| 160 | GetDistance | E | O | location, location | int | 22 | 0x571b80 |  |
| 161 | Random | I | O | int | int | 72 | 0x578680 | 0..n-1 |
| 162 | DebugPrint | I | I | int | void | 1 | 0x579f10 | printf("%d\n") |
| 163 | GetNumberOfGangMembers | I | O |  | int | 4 | 0x5791d0 |  |
| 164 | GetGangMemberPC | I | O | int | pc | 1 | 0x5791f0 | FUN_004e3020 |
| 165 | AddPCToNextMissionTeam | I | O | pc | void | 1 | 0x579210 |  |
| 166 | RemovePCFromNextMissionTeam | I | O | pc | void | 1 | 0x579280 |  |
| 167 | GetNumberOfMissionTeamProfiles | I | O |  | int | 0 | 0x5792d0 |  |
| 168 | GetMissionTeamPC | I | O | int | pc | 0 | 0x579350 |  |
| 169 | IsPCInMissionTeam | I | O | pc | bool | 0 | 0x5793a0 |  |
| 170 | IsMissionTeamComplete | I | I |  | bool | 1 | 0x5793e0 | FUN_00453cd0 |
| 171 | GetPreviousMission | I | O |  | int | 0 | 0x5793f0 | Two-letter id of the previous mission (campaign+0x174), 0 = none |
| 172 | GetChosenMission | I | O |  | int | 3 | 0x579410 | Two-letter id of the mission chosen on the map (campaign+0x17c), 0 = none |
| 173 | IsSelectingTeam | I | O |  | bool | 14 | 0x5795b0 | Game object +0x57: the map's "Select team" mode |
| 174 | HQMissionMethod | I | O |  | int | 1 | 0x579300 | HQ only: deployment count of the chosen mission (+0x72), 5 if none |
| 175 | SetBeamMeLocation | I | I | int, location | void | 0 | 0x579000 | Pairs with GetBeamMe |
| 176 | SetCompanyNumber | I | O | soldier, int | void | 0 | 0x5790b0 | Soldier +0xa20 = company; its one reader 0x430737 compares it with AI+0x338, always 0 |
| 177 | SetAlwaysAttentive | E | O | npc, bool | void | 381 | 0x5790f0 |  |
| 178 | WinBlazon | E | O | actor | void | 38 | 0x5795c0 |  |
| 179 | LoseBlazon | E | O | actor | void | 7 | 0x5796d0 |  |
| 180 | SetInvisible | E | O | actor, bool | void | 41 | 0x579760 |  |
| 181 | IsInvisible | E | O | actor | bool | 0 | 0x5797c0 |  |
| 182 | GetGateFlag8c | I | I | gate | bool | 3 | 0x579810 | gate+0x8c (locked?) |
| 183 | GetGateFlag8f | I | I | gate | bool | 0 | 0x579820 | gate+0x8f |
| 184 | GetGateFlag8e | I | I | gate | bool | 0 | 0x579830 | gate+0x8e |
| 185 | GetGateFlag8d | I | I | gate | bool | 0 | 0x579840 | gate+0x8d |
| 186 | SetGateFlag8c | I | I | gate, bool | void | 105 | 0x579850 | gate+0x8c (used by LockDoor helpers) |
| 187 | SetGateFlag8f | I | I | gate, bool | void | 35 | 0x579870 | gate+0x8f |
| 188 | SetGateFlag8e | I | I | gate, bool | void | 36 | 0x579880 | gate+0x8e |
| 189 | SetGateFlag8d | I | I | gate, bool | void | 50 | 0x5798a0 | gate+0x8d |
| 190 | SetAreaCacheValid | I | I | any, any, any | void | 0 | 0x5786f0 | obj+0xb4 = 1 via 0x57dea0, args 2 and 3 unused; on a walk area the valid flag of its third list cache |
| 191 | SetDoorActivation | I | O | bool, gate | void | 221 | 0x5787f0 | "Door for activation not found" |
| 192 | GetSelfObject | I | O |  | object | 139 | 0x5798c0 | *0x6c09ec (current object; used as scroll) |
| 193 | GetScrollStatus | E | O | scroll | int | 102 | 0x5798f0 | 0..3 |
| 194 | SetScrollStatus | E | O | scroll, int | void | 146 | 0x579950 | 0..3 |
| 195 | GetCampaignValue | I | O | int | int | 56 | 0x579430 | id 0..19 |
| 196 | SetCampaignCustomValue | I | O | int, int | void | 44 | 0x579470 |  |
| 197 | GetNPCCustomValue | I | O | npc, int | int | 43 | 0x5794b0 | slot 0..9 |
| 198 | SetNPCCustomValue | I | O | npc, int, int | void | 339 | 0x579520 |  |
| 199 | SetProductionZone | I | I | int, location, int | void | 13 | 0x5799d0 | Sherwood InitializeProductionZones |
| 200 | AddProductionZonePoint | I | I | int, location | void | 55 | 0x579a00 |  |
| 201 | GetBeamMe | I | I | int | pc | 0 | 0x571610 |  |
| 202 | DisplayPopupText | I | I | text | void | 242 | 0x579f30 | Immediate version of #203 |
| 203 | RecordDisplayPopupText | E | O | text | void | 85 | 0x579fa0 |  |
| 204 | GetNumberOfActorsInSector | E | O | zone | int | 26 | 0x57a060 |  |
| 205 | GetActorInSector | E | O | zone, int | actor | 26 | 0x57a0a0 |  |
| 206 | BitAnd | I | O | int, int | int | 0 | 0x57a280 |  |
| 207 | BitOr | I | O | int, int | int | 0 | 0x57a290 |  |
| 208 | BitXor | I | O | int, int | int | 0 | 0x57a2a0 |  |
| 209 | HasPCAction | E | O | pc, action | bool | 2 | 0x57a2b0 | Returns 1 if the PC has the action's item (+1 up to 21) in its profile slots or skills (no state or #115 test) |
| 210 | HasAnyPCAction | E | O | action | bool | 11 | 0x57a4c0 | Returns 1 if any PC has the action's item (+1 up to 21) in its profile slots or skills (no state test) |
| 211 | GetMainPC | I | I |  | pc | 82 | 0x57a8e0 | First PC whose vfunc+0x168 is true: Robin (`PC+0x5f5`), 0 without him |
| 212 | RecordMoveNear | I | I | actor, location, style, int | bool | 7 | 0x5743a0 | Sequence: move to within distance of location |
| 213 | ComputeLocationBetween | E | O | location, location, float | location | 14 | 0x571c60 | Interpolated location (t) |
| 214 | DeclareAsCombatTrainer | E | O | npc | void | 1 | 0x579160 |  |
| 215 | GetSpecialItem | I | I | int | object | 14 | 0x57a950 | Object with subtype 0x1a+i (0..6) |
| 216 | GetNumberOfPCs | I | O |  | int | 44 | 0x57aa20 |  |
| 217 | GetPC | I | O | int | pc | 46 | 0x57aa50 |  |
| 218 | AddAsSubordinate | E | O | npc, npc | void | 83 | 0x57aa70 | chief, subordinate |
| 219 | RemoveAllSubordinates | E | O | npc | void | 18 | 0x57acc0 |  |
| 220 | SwitchToAlertPath | E | O | npc | void | 51 | 0x57ad30 |  |
| 221 | IsActorRider | E | O | actor | bool | 89 | 0x57ad90 |  |
| 222 | IsUnblipped | E | O | actor | bool | 94 | 0x570ec0 |  |
| 223 | IsBlazonWon | I | I | actor | bool | 9 | 0x579730 | Error text mentions LoseBlazon |
| 224 | CreateRepulsivePoint | E | O | location, float, float, int | repulsor | 159 | 0x57adf0 | Create repulsive point (pos, strength, radius, kind) for path avoidance; returns handle |
| 225 | SetSightRange | I | O | int | void | 0 | 0x57ae60 | game+0x4cc0 = n; every NPC gets 0x48ebe0: +0x6c0 = +0x6c2 = n (sight range, 400 day / 300 night) |
| 226 | RecordFreezeAll | E | O | bool | void | 73 | 0x577df0 |  |
| 227 | RemoveRepulsivePoint | E | O | repulsor | void | 0 | 0x57ae40 | Remove a previously created repulsive point (FUN_004eca10) |
| 228 | SetEmoticon | I | O | npc, int, int | void | 170 | 0x57aed0 | type, duration |
| 229 | ConfiscateMoney | I | O | human | void | 49 | 0x5729a0 |  |
| 230 | AreAllPCsInside | I | O | zone | bool | 0 | 0x571e30 |  |
| 231 | AreAllEnemiesInsideHS | E | O | zone | bool | 5 | 0x571ef0 |  |
| 232 | AddPCToGang | I | I | pc | void | 10 | 0x57afe0 |  |
| 233 | AttachScrollToNPC | I | O | npc, scroll | void | 77 | 0x5785f0 | NULL scroll detaches |
| 234 | AreAllBlazonsWon | I | I |  | bool | 1 | 0x579690 |  |
| 235 | IsBonusItemPickedUp | E | O | object | bool | 72 | 0x57b080 | Returns 1 if ZORG bonus item has been picked up, else 0 |
| 236 | GetRansomMoney | E | O |  | int | 8 | 0x57b0f0 |  |
| 237 | SetRansomMoney | E | O | int | void | 5 | 0x57b120 |  |
| 238 | GetDifficulty | I | O |  | int | 0 | 0x57b150 | Current profile ([0x6c0e48+0x28]) +0x1c, the difficulty |
| 239 | Debrief | I | O |  | void | 1 | 0x57b160 | Invokes script handler "Debrief" |
| 240 | IsActorActive | E | O | actor | bool | 22 | 0x570d40 |  |
| 241 | SetProfileExperiences | I | I | int, int, int | void | 1 | 0x57b2b0 | Profile variant of #242 |
| 242 | SetExperiences | E | O | pc, int, int | void | 0 | 0x57b2f0 |  |
| 243 | RecordUnBlip | E | O | actor | bool | 343 | 0x575290 |  |
| 244 | SetPatchAnimationActive | I | I | patch, bool | void | 87 | 0x57b350 | patch+0x18 -> +0x12 |
| 245 | GetNumberOfLivingPCs | I | I |  | int | 2 | 0x57b370 |  |
| 246 | AreAllLivingPCsInside | I | I | zone | bool | 3 | 0x57b3d0 |  |
| 247 | TransformHandleTargetToTakeTarget | E | O | target | void | 1 | 0x57b450 |  |
| 248 | IsPCSelected | E | O | pc | bool | 1 | 0x57b4f0 | Returns 1 if PC actor is currently selected |
| 249 | GetNumberOfSelectedPCs | E | O |  | int | 1 | 0x57b5e0 | Count of currently selected present PCs |
| 250 | GetSelectedPC | E | O | int | pc | 13 | 0x57b5f0 | Returns kth (0-based) currently selected present PC, or NULL |
| 251 | PlayJingle6 | I | I |  | void | 0 | 0x57b780 | FUN_005a88e0(6): `Jingle_07.wav` ([audio](audio.md#4-playback)) |
| 252 | MakePCCrouched | E | O | pc | void | 1 | 0x57b7a0 |  |
| 253 | TestPCActionTable253 | E | O | action | bool | 7 | 0x57b800 | Returns 1 if a PC with the action's item (+1 up to 21) in slots/skills is not dead (or a dead merry man could be replaced) |
| 254 | SetPatchFlagC | I | ? | patch, bool | void | 3 | 0x57ba50 | Sets patch+0xc, which nothing reads ([world-objects](world-objects.md)) |
| 255 | TestPCActionTable255 | E | O | action | bool | 7 | 0x57a6d0 | Returns 1 if a PC with `+0x4e8` set has the action's item (+1 up to 21) in slots/skills |
| 256 | GetPCType | I | O | pc | int | 2 | 0x57ba60 | Compares profile names (RobinTown, ...) |
| 257 | SelectPC | I | O | pc, bool | void | 0 | 0x57bdb0 | NULL allowed |
| 258 | HasAnyActionSelected | E | O | pc | bool | 1 | 0x57bed0 | Returns 1 if any PC currently has an armed action selected |
| 259 | GetActionState | E | O | human | int | 5 | 0x5766f0 | Current actor movement/posture state (+0x144: 1 idle, 2 walk, 3 run, 10 crouch) |
| 260 | SetActionState | I | I | human, int | void | 0 | 0x576830 |  |
| 261 | HasLostMemberReturned | I | O |  | bool | 1 | 0x57bfe0 | campaign+0x1c0: #241 brought a lost band member back |
| 262 | FadeOutAndIn | I | O | int | void | 1 | 0x57bff0 | Blocking fade to black over n frames, then back over n frames |
| 263 | LinkTargetToPatch | E | O | target, anim | void | 0 | 0x57c500 |  |
| 264 | ForbidNPCRemark | I | O | npc, int, bool | void | 12 | 0x573010 | remark id < 120 |

## Key Ghidra addresses (Game.exe, image base 0x400000)
| address | what |
|---|---|
| 0x63b2d0 | SCSerialize: read/write .scb header + classes (`"SBSCRIPT"`, version 1.5) |
| 0x63a940 | per-class (de)serializer: names, vars, funcs, VM quads |
| 0x63a5c0 / 0x639f80 | variable symbol / base symbol (type, native type name) |
| 0x63b070 | function symbol (name + 6 u32) |
| 0x63bbe0 / 0x63b9d0 | SCQuad::Serialize / SCQuadArg::Serialize (writer & text dump) |
| 0x63c360 / 0x63c5e0 | InitializeVMQuadWithSCQuad / operand storage encoding |
| 0x639370 | VMCore::Run dispatch (48 cases) |
| 0x634bf0–0x638e90 | opcode handlers (see table) |
| 0x63a140, 0x63a1e0, 0x63a250, 0x63a320, 0x63a370, 0x63a3b0 | VM block resize, block[off], push frame, pop frame, push param, param[off] |
| 0x639c00..0x639f34 | SCType::GetTypeName (jump table 0x639f58) |
| 0x4075c0 | native table registration (265 thunks → `*0x6c1944`) |
| 0x404a80–0x4075bf | native thunks; implementations 0x570a30–0x57c500 (RHScript.cpp) |
| 0x6a6ba0–0x6a6d00 | event handler name strings; 0x6af0d8 "StartUp" |
| 0x6be8a0 | compiler error-message table (W04..E31) |
| 0x6392e0 / 0x639300 / 0x639360 | handler call: push arg / call script function by name / read return |
| 0x4bc374 | jump table dispatching ActivatedBy* (order types 0x93..0x9b), via 0x4bae60 |
| 0x57fcc0 / 0x57fdb0 | sector enter / exit → EnterZone / ExitZone |
| 0x467230 | order 0xf → ProcessMessage(msg, a1, a2) |
| 0x6c100c | context actor (native #74); 0x6c09ec current object (#192) |
| 0x6c0a88+0x4c5c | script-global int vector (#0/#1/#2) |
| 0x005f8030 | RHScript error reporter (file, line, message) — source of E names |

## Runtime notes
- [Runtime coverage](script-runtime.md#native-coverage): every native is modelled or is a decoded Game.exe no-op (#23, #105, #136, #157, #176, #190 do nothing the engine shows; #58, #127, #129, #155 do nothing in Game.exe).
### Engine integration
  - `RecordAction` (#59): all shipped order ids `0..=20` are handled in `engine/src/script/player.rs`.
  - `#263 LinkTargetToPatch`: `ScriptRuntime::targets_activated` activates linked patches and elements when the linked `BOOM` target fires.
  - `#224`/`#227` Repulsive points: `ScriptRuntime::apply_world_ops` syncs `Scene::repulsive_points`, and `Ai::avoid_repulsive_points` steers non-attacking NPCs around active zones whose kind bits match the walker: `0x4ec910` unpacks kind bits 0..3 to `+0x35..+0x38`; the planner (`0x4ecb50`, from `0x5614ff`) keeps a zone only for the walker's element type: bit 0 PC (0xc), bit 1 soldier (0x14), bit 2 civilian (4), bit 3 type 0 **[bin]**. A trap's `SetTrap` points are kind 1 (PCs only), so guards walk over a covered pit and fall; after `ejectage` the point is kind 6. Heroes keep out of the zones for PCs too: the zones are read only by `0x4ecb50`, called from the anticollision step `0x561040` that every walker's mover tick runs (`0x5b8b2f`, PCs included), which steers round them like round another walker; the A* route does not know them **[bin]**. Engine: `ai::keep_pc_out_of_repulsive_points` bends a hero's path (`Scene::move_group`) round kind-bit-0 zones. A goal inside one is unreachable: the blocked anticollision drops the walk after 50 tries (`0x563e90`, "Anticollision error : Blocked") **[bin]**, so the engine ends the walk at the rim **[eng]**.
  - `#264 ForbidNPCRemark`: `GameplayAudio::sync_forbidden_remarks` blocks matching non-hero remarks.

### VM questions

- RecordPlayAnim* takes animation IDs (3, 54, 158–160, 206, 210, 211, 216, 250, 269, 270). See [animation](animation.md).

- The function field `f1`: `0x63b070` reads it into `+0x18`; the VM's call path (`0x639300`, `0x634db0`,
  `0x63a250`) never uses it.
