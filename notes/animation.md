# Animation timing and selection

Sources: Ghidra 12.2 decompilation of `game/Game.exe` (all functions 0x400000–0x640000 exported with REA),
`.rhs`/`.rhm` data. Tools: `tools/rhanim.py` (anim tables, contact sheets, JSON), engine module
`engine/src/anim.rs`. Machine-readable table: `notes/anim-ids.md`.

Legend: **[bin]** read in Game.exe code · **[data]** checked against the shipped files · **[vis]** judged from the
frames (`rhanim.py sheet`) · **[inf]** inferred, not proven.

## 1. Tick length: 40 ms (25 ticks/s) [bin]

- Main loop `FUN_0050f710` (RHgame): stores `GetTickCount()` at the start of every frame and, after
  update and draw, **busy-waits until 40 ms (`0x28`) have passed**. A debug/slow flag (`FUN_00546050()+0x18`)
  uses 400 ms instead, and `+0x1b` disables the limiter.
- One level update per frame: `FUN_004c6ef0` (`RHengine`) increments the tick counter `level+0x4a94` once per call
  and uses `tick % 25 == 0` / `tick / 25` as whole seconds (it calls the script hourglass with `tick/25`).
  Other AI code uses `% 0x14`, `% 100`, `& 7` and `& 0x1f` on the same counter.
- `timeGetTime` is only used for sound (`FUN_005a9420`) and CPU-MHz calibration (`FUN_0060f250`, RDTSC). There is no
  QueryPerformanceCounter. The game speed is frame-locked: a slow PC runs slower.

### How frame `duration` is consumed [bin]
Per sprite: `+0x184` current group, `+0x186` frame index, `+0x188` tick counter inside the frame.
`FUN_005b7820(mode)` runs once per tick. In the loop modes it increments `+0x188`, and if `duration[frame] < +0x188`
it advances the frame and resets the counter to 0. Resets put `+0x188 = 0xFFFF` (−1).
**A frame is shown for `duration + 1` ticks.** A 0 duration means 1 tick, so `duration` is not a plain tick count.
(`engine/src/formats/rhs.rs::frame_at` still uses `max(duration,1)`. `engine/src/anim.rs` implements the
exact rule, and scene.rs now uses it.)

Play modes of `FUN_005b7820` (third argument of `FUN_005b8050`, set up by `FUN_005b7300`):
| mode | behaviour |
|---|---|
| 0, 6 | loop. Mode 6 starts at frame `unk` (key frame). Returns 1 when the last frame's last tick is reached |
| 1 | play once, then frame 0 (returns 0) |
| 2 | one frame per tick, ignores durations (`0x5b7a46`; not used by climbs) |
| 3 | advance 2 frames per step |
| 4, 5 | idle loops that start only with probability (`rand() > 0x82` / `> 0x146` → wait) |
| 7 | turn in place: at the key frame, rotate facing by −2 (mod 16), up to 8 times |
| 8, 9 | play to frame n−1 / n−2 and hold |
| 0xb | hold frame 0 |
| 0xc | jump to the last frame |
| 0xd | play backwards |
| 0xe | play forward 2 frames per step and hold at n−2 |

## 2. Action id → animation [bin]

**There is no separate action→animation table: an action id *is* the `.rhs` `anim_id`.**
- `FUN_005bf160` (RHSpriteScriptor.cpp, loads a character `.rhs` for a profile) allocates a **283-entry
  (0x11b) u16 table** filled with 0xFFFF. `FUN_005bfef0` reads the groups (14-byte header each) and sets
  `table[anim_id] = index of the first group with that anim_id`.
- `FUN_005b8050(order, anim, mode, …)` / `FUN_005b86b0` (move variant) compute
  **`sprite+0x184 = table[anim] + facing(sprite+0xd8)`**. If `table[anim] == 0xFFFF` the game logs
  "Trying to play non-existing animation %i of sprite %s".
- Orders (`RHorder`) carry the action at `+0x24`. `FUN_00475bd0` dispatches on it: ids `0x28..0x145` use a byte jump
  table at 0x47881c, and ids < 0x28 or unknown go to `FUN_00464b20`. Most cases call `FUN_005b8050(order, action, 0, 0)`
  with the action id itself.
- Script natives RecordPlayAnim/Loop/Freeze (#49–51) pass anim ids straight through. The ids 3, 54, 158–160, 206, 210,
  211, 216, 250, 269 and 270 seen in scripts are therefore `.rhs` anim ids. The NOTES claim "anim_id 0..45" was
  only Allan's count of animations: **anim_ids range from 0 to 282 across `Characters/*.rhs`** [data].
- The mission `action` fields (SCOT `action`, TOTO/OILE/BORG `action`) are initial anim ids too [data].
  Seen values: 3 (2,500+), 0, 14, 45, 47, 48, 134, 136, 159, 162 and 270.

Confirmed names: **6 = walk** and **10 = run** (`RecordMove` native 0x5740b0: style 0/2 → action 6, style 1/3 → 10;
`SetPathWalkingStyle` 0 walk / 1 run). 0 and 1 are alternating idles (`FUN_00464b20` cases 0 and 1 switch the order's
action to each other). Posture side effects come from `FUN_0046bcf0(p)` (stores `p` at `+0x144` and calls vtable+0x44).
After the anim ends, p = 1 for standing (2, 4, 5, 8, 12, 18, 23), 10 for crouched (13, 15, 17, 22) and 5 for
climbing (19, 21, 24) [bin]. `p` is the human state `sprite+0x8c`: vtable `+0x44` (`0x485e90`) → `FUN_00462940`
stores it (`0x462970`) unless the current state is 0xc / 0xd and `p != 7`, and it moves the character in or out of the
"lying" set 3/0xc/0xd/0x11/0x12 for the area's body list (`FUN_004e39b0`). The native GetPosture (`0x5762d0`) reads the
same `+0x8c` and maps it through the jump table `0x5763b0` to its own codes (0, 2, 4..16, 666), a different encoding
of the same state (1 → 0, 4 → 4, 5 → 9, 6 → 5, 8 → 0x10, 9 → 8, 10 → 0xa, 11 → 0xb, 12 → 0xf, others → 666; 3 → 2 or 0x11 by the
KO flag `+0x1ce`).
Running climb actions 0x12a / 0x12b (wall) and 0x128 / 0x129 (ladder) play anims 0x14 / 0x15 and 0x23 / 0x26 in frame mode 0, twice per tick [bin].

[Animation IDs](anim-ids.md) names every id of `Characters/*.rhs`, each with a
confidence (binary, data, visual or inferred). `tools/rhanim.py` reads that table.

- 0–12, 34–41, 44, 45, 47–51, 127, 215, 268–270: nearly all humans.
- 13–18, 42, 43, 46, 81–84, 126, 134–139, 248: the 10 PC heroes.
- 19–24: climbers (RobinHood, RobinTown, Stuteley, WillScarlet, MerryManB).
- 25–33, 97–99, 128–132: RobinHood, RobinTown, WillScarlet and MerryManA (the jumpers; 97–99 are the hop played with melee opponents **[bin]**, `0x49e395`).
- 52–79, 85–96, 100–123, 140–166, 202–209, 227–237: soldiers.
- 180–188 and 199–201: LittleJohn.
- 272–281: RobinTown only.
- 190–197 and 221–226: bonus and accessory objects.

Speeds [data]: walk (6) 22 frames, 88 px per cycle = 4 px/tick = 100 px/s. Run (10) 16 frames, 112 px = 7 px/tick
= 175 px/s. Crouch-walk (16) 27 px over 32 ticks ≈ 0.84 px/tick.

### Facing [bin]
- dir → vector: `FUN_005fcd40(d, s)` = (`table_x[d]`, `s * table_y[d]`). The tables at 0x67a7a0/0x67a7e0 are
  sin(d·22.5°) and −cos(d·22.5°). **0 = up, 4 = right, 8 = down, 12 = left (clockwise).**
  `s` is 1.0 or `0x3f12d5e8` = 0.5736 (isometric y compression; elsewhere the inverse 1.7434468 is used).
- vector → dir: `FUN_005fcc50(s)` rotates by 11.25°, scales x by `s` and picks the octant/half by comparisons, i.e.
  **`dir = round(atan2(s·dx, −dy) / 22.5°) mod 16`** (60 call sites with s = 0.5736 and 24 with s = 1).
- Movement: `FUN_005b86b0` turns `+0xd8` (current facing) toward `+0xda` (wanted facing). While they differ, the speed
  is ×0.6 (min 0.7).
- `FUN_005fcdf0(d)` = d/16·2π + 0.1 rad: dir → angle.

## 3. `.rhs` fields [bin]

Loader `FUN_005bfef0` builds a 100-byte in-memory group:
| offset | content | from file |
|---|---|---|
| +0x00 u16 | **key frame** | group `unk` |
| +0x04 f32 | average speed = Σ extra / Σ max(duration,1) | |
| +0x10 u16 | Σ extra (total displacement) | |
| +0x18 vec<u32> | bank frames | frame `bank_frame` |
| +0x28 vec<u16> | durations | frame `duration` |
| +0x38 vec<u16> | **abs(extra)** | frame `extra` |
| +0x48 vec<pt> | frame offsets (x, y as float pair) | frame `x`, `y` |
| +0x58 vec<u16> | **SFX ids** | frame `flags` |
The group `point` is read into a float pair (facing vector / hot spot, not used by the code above).

- **group `unk` = key ("action") frame.** `FUN_005b7720` turns it into the trigger point `(+0x18c frame, +0x18e tick)`:
  - normally (unk, 0);
  - if unk == 0: (1, 0) when `duration[0] == 0`, else (0, 1);
  - if unk ≥ n−1 and n > 2: (n−2, duration[n−2]), the end of the second-to-last frame;
  - 1-frame groups with duration < 2 never trigger.
  `FUN_005b8050` returns 0 ("event now") when playback reaches that point. This is when an arrow leaves the bow,
  a blow lands, and so on. 76 % of groups have unk = n−1, which is "near the end". Mode 6 starts playing at this frame.
- **frame `extra` = movement step.** When a frame starts (counter 0), a moving character advances |extra| × speed
  pixels (`FUN_005b86b0` via `FUN_005bdc20`; mode 3 doubles it). Negative values move the same distance.
  The sign is dropped by the loader; what it meant to the authoring tool is **[inf]** and cannot be told from
  Game.exe, which only reads |extra|.
- **frame `flags` = SFX id** played when the frame starts. `FUN_005bb5f0` returns it when the counter is 0 and it
  differs from the last one (`+0x18a`). Callers (`FUN_00486a80`, `FUN_00491570`, `FUN_004a6070`, `FUN_004a8300`)
  post it with the sprite position and `sprite+0xfc` (or 9) through `FUN_0045abf0` (event type 4). RHsoundcache
  `FUN_005ae380(sfx, material)` warns "Incorrect material type supplied (SFX id %d). Probably due an incorrect edition of
  the animation" when the material is > 8. Common ids: 150/159 (all footsteps), 95/104 (walk), 40/49 (run), 114/123
  and 191/192 (ladder). `sprite+0xfc` is the ground material (0..8) [bin]: the walk step queries the TEXT material zones into it
  (`0x46ce13..0x46ce51`, default `+0x4188`), the sound event takes it as the material, and the footstep noise radius
  `FUN_0047ef70` switches on it (`notes/ai.md`). The SCOT/actor field NOTES calls `light` (also the initial `+0xfc`)
  is therefore the starting material, so "light" is a misnomer.

## 4. Heroes per SCOT slot [bin]

- SCOT records (`FUN_004c2200`) become 0x30-byte beam points. The last byte of the file record (the
  `last` field in notes/levels.md) is stored at **+0x18 and names a fixed hero**. `FUN_00453e60` (RHCampaign.cpp)
  does `switch(last-1)` at 0x453f45 (jump table 0x4549f0) and finds the team member whose profile name (`+0x40 → +0x18`)
  matches:
  | last | profile name (Game.exe string) | `.rhs` |
  |---|---|---|
  | 1 | "Frere Tuck" 0x6ab988 | Friar Tuck |
  | 2 | "Lady Marianne" 0x6ab960 | LadyMarian |
  | 3 | "Petit Jean" 0x6ab994 | LittleJohn |
  | 4 | "Robin des bois" 0x6ab9a0 or "Robin des villes" 0x6abb98 | RobinHood / RobinTown |
  | 5 | "Stutely" 0x6ab980 | Stuteley |
  | 6 | "Will Ecarlate" 0x6ab970 | WillScarlet |
  | 0 | none: assigned below | |
  In the data [data]: 204 × 0, 12 × 4 (Robin), 1 × 2 (H09: Marian), 1 × 5 (SherwoodOutro: Stuteley).
- The other points are filled from the team the player chose (`+0x1b4` list) with `FUN_00454c00(point, hero)`. It
  accepts a hero only if the hero's item/skill ids (profile +0x48..+0x50 and +0x5c..+0x68) cover the point's
  **10 SCOT flag bits**: bit0 needs skill 0x15, bit1 0x16, bit2 0x1c, bit3 item 1, bit4 0x19/0x1a, bit5 0x1b,
  bit6 item 2/3, bit7 9, bit8 0xd/0xe, bit9 0x17. The skill names are not identified yet.
  When no candidate fits, the next pass takes any hero. In campaign mode 8 the points are shuffled (100 random swaps).
- The PC object stores its beam index at `+0x4ea` (`FUN_00491fd0`). The script native at 0x571610 maps beam index →
  PC, and `hidden_pcNN` / `BeamMe…` names are just script handles of the points.
- profile.cpf section 3 (PCs) gives `rhs` directly (`RobinHood`, `RobinTown`, `LittleJohn`, `Friar Tuck`,
  `Stuteley`, `WillScarlet`, `LadyMarian`, `MerryManA/B/C`). `name_fr` is the string matched above.
- Viewer (`engine/src/anim.rs::assign_heroes`): fixed heroes from `last`. The rest come from a default team
  (Robin, Little John, Will, Tuck, Stuteley, Marian, MerryManA) without repeats. Flag requirements are ignored.

## Playback

Actors start in their mission action, falling back to 3 then 0. Sort by current feet. See [AI](ai.md) for RAIL patrols.

## Action and reaction anims
Full addresses in `notes/actions.md`.

| ids | meaning | confidence |
|---|---|---|
| 13 / 14 / 16 / 18 | crouch down / crouched idle / sneak walk / stand up | binary+visual |
| 40, 41 | standing hit (alive) / standing hit, killed (`FUN_004748f0`) | binary+visual |
| 42, 43, 46 | crouched (sprite posture 10, PCs): hit / killed / knocked flat | binary |
| 44, 49 | knocked down (KO), get up (`FUN_00474ad0`, `FUN_00483d90`) | binary+visual |
| 104, 105, 107, 110 | sword stance (`human+0x144` 7–11, 15): hit / killed / knocked down / get up | binary |
| 106, 108, 109 / 113, 115, 116 | sword / bow stance lying: face down, on back, dead (as 47, 48, 45) | binary+visual |
| 52–58, 76–79 | sword stance: enter, leave, idle, forward, back, sidesteps; parry raise, hold, lower, jump | binary+visual |
| 111, 112, 114, 117 | bow stance: hit / killed / knocked down / get up | binary |
| 85, 86, 93, 94 | bow draw / put away / shoot / shoot crouched (arrow at the key frame) | binary+visual |
| 87–92 | bow stretch, relax, aim hold, raise, lower, raised hold | binary |
| 272–281 | the same bow set while cloaked (same dispatcher cases as 85–94) | binary |
| 95 | flying arrow (`ACCESSORIES_Arrow.rhs`, 16 dirs × 9 pitch frames) | binary+visual |
| 101, 102 | take a body / leave it (`RecordTakeCorpse`/`RecordLeaveCorpse`) | binary+visual |
| 118, 119, 178 | body lifted / on the shoulder / put down to lying (played by the carried one) | visual |
| 120, 121, 179 | body shoulder → hanging upright, hanging, back (purpose unknown) | visual |
| 122, 282 | search a body (takes the purse) | binary |
| 123 | punch / knock out (KO 150 with item 3, else 80) | binary+visual |
| 126, 248 | pick up an item standing / crouched | binary |
| 134–137 | hide in a bush (134 / 136 held poses, 135 in, 137 out) | binary+data |
| 138, 139 | fist blow / staff blow (post 149 / 148 to the target) | binary |
| 67–75 | sword strikes: slots 0, 1, 4, 3, 8, 7, 6, 5, 2 of the fighting profile (`FUN_004820e0`) | binary |
| 59, 60, 63, 64 | low sword strikes (case 0xb): strike 0xd (59, 63) / 0xc (60, 64) at a target in posture 7..11, 1 damage; nothing on a crouched (posture 10) victim. 63 / 64 when the striker stands 20+ higher | binary |
| 61, 62, 65, 66 | sword duck (case 0xc): no blow; the follow-up of a low strike (`FUN_0047d560`). 65 / 66 when 20+ higher | binary |
| 46 | knocked flat (pseudo-order 318); also a crouched PC hit by a type 2/4/6 strike (`FUN_00483d90`) | binary |
| 158–160 | kneel down / kneeling / stand up (engine: guard by a body) | visual |
| 25–27 / 28–30 / 31–33 | jump up / drop down / hop (`FUN_0049dbc0`, see `notes/movement.md` §5) | binary+visual |
| 34–39 / 19–24 | ladder / climbing wall: mount bottom, up, off top, mount top, down, off bottom (`FUN_00469770`, `FUN_0046a000`) | binary+visual |
| 7 | stairs walk (`FUN_0046a900`) | binary |

Little John lacks 118/119/178, so he cannot be carried. The earlier guess that 118 is "carried_body" from the
carrier's side was wrong: these are the victim's frames, drawn at the carrier's feet.

## Soldier weapon-ready stance [bin]
Soldier AI starts at human +0x6e8. The constructor zeroes three consecutive bytes at AI +0x344..346
(`0x424810..0x42481c`). They are actual weapon stance (+0xa2c), requested stance (+0xa2d) and
`SetAlwaysAttentive` (+0xa2e). These are separate from the numeric alert level (+0x658).

**Requests.** Soldier SetState (`0x434e20`) saves AlwaysAttentive at `0x434e33`. The tables at
`0x43542c`, `0x435454` and `0x43548c` pass the following requests to `0x4a5230`.

| Main | Raise | Use AlwaysAttentive (normally lower) | Exceptions |
|---|---|---|---|
| NONE / DEFAULT | | all | |
| WONDERING | watching 1d, money / brawl / loot 29..34, watching whistling 43 | all others | wasps and net reset both bytes |
| SEEKING / FLEEING | all others | ordinary report / instructions 5b..5f, 6c and Charly 85..88, f5 (short lower), 84 and footsteps pre-reaction f8 (normal lower) | STOP fc skips the call, preserving the request |
| ATTACKING | all others | | too proud bf, c0, c3 force lower even if attentive |
| MENACING | all | | |

Only a change posts an element. A raise posts 0x83, a normal lower 0x84, a short lower 0x85 if
the table entry for anim 233 is present (`0x4a529d`), else 0x84. `0x4a5320` stores the request.
Script #177 (`0x57914d` → `0x444440`) requests a raise immediately when enabled. Disabling it just
changes the default for subsequent state changes. The debug console command ROTER ALARM
(`0x45b0f8` → `0x45dd40`) requests a raise on all soldiers.

**Actual stance.** Element 0x83 queues order 141 when standing and unready, 0x84 queues 142
when standing. The element completion / skip paths also set or clear +0xa2c (`0x4a2644`,
`0x4a26a6`). Element 0x85 queues 233. Order 141 sets the byte at `0x4a390d`, orders 142 and 233
clear it at `0x4a3994`, on animation return 0 or 3. There is no independent stance timer. The
animation length comes from the facing's RHS frames. Stand 3 and ready idle 140 retry a missing
raise / lower (`0x4a309b`, `0x4a387a`). Order preparation (`0x46b210`) can also insert a raise
(third mask & 0x80, `0x4a5340`) or lower (first mask & 0x81 == 1, `0x4a53d0`). Loss of consciousness
(event 0xf), wasps (0x1a) and net (0x1d) immediately clear both bytes at `0x410b56/5c`,
`0x410bad/b3` and `0x410bf8/fe`.

The order masks come from vfunc +0x7c (`0x4a2e00` → `0x48d390` → `0x475430` → `0x46aea0`).
Sword entry (element 0x32) and bow (0x1d/1f) require a ready weapon. Kneeling (0x7a), wasps
(0x89) and beggar reactions (0x8f/90) require it put away. The side glances (0x87/88) use
the actual byte to choose 203/202 or 205/204 (`0x4a271a`, `0x4a276d`). Elements 0xa0, 0xa1
and 0xa9 test it for idle 140 (`0x4a27f7`).

**Orders.** Soldier dispatcher `0x4a3040`, jump tables `0x4a4344` and `0x4a43dc`.

| Order | 5 | 6 walk | 7 stairs | 8 | 9 | 10 run | 11 | 12 | 50 turn | 51 | 0x126 stairs |
|---|---|---|---|---|---|---|---|---|---|---|---|
| Ready anim | 144 | 143 | 151 | 146 | 149 | 10 | 147 | 148 | 150 | 145 | 7 / 151 |

Order 10 goes to `0x4a3705` and delegates to `0x48d510`. **150 is a turn**, reached by comparison
with 0x32 at `0x4a307d` (push 0x96 at `0x4a3819`). Its eight frames have zero stride [data].
11 slows a run to a walk (`0x46b875`, `0x4a3478`), 12 stops it (`0x46b660`). The ladder builder
also substitutes 227, 229, 230, 232 for 34, 36, 37, 39 (`0x46994c..0x469e70`). Ladder travel
keeps 35 and 38 (`0x4699eb`, `0x469a3e`, `0x469d81`, `0x469e0b`). Stair order 0x126 steps
twice per tick, using 151 with order +0x88 mask 0x04 set (`0x4a3acd`), otherwise 7 (`0x4a3b27`).

Engine [eng] — `ai/weapon.rs` tracks the request and commits the stance at animation completion.
A pending path waits through the draw / lower. Combat, script poses and other actions can take
over the sprite. Movement uses the ready strides and falls back to the ordinary sequence for
missing groups. Walking on stairs uses 151, running on stairs still uses 10. Bow and kneel
actions check stance on entry. The engine has no general three-mask order planner or debug console. Its AI
usually changes facing instantly and it stops on the destination before playing the stop pose.

## Open questions
- The ids once marked "unknown" are resolved in [anim-ids](anim-ids.md): 97-99 (hop with melee opponents), 120 / 121 / 179 (carried man of a carrier without skill 25), 184 (kick), 215 (script, covered pits), 228 / 231 (aliases of the ladder climbs 35 / 38). The order dispatchers: `FUN_00475bd0` (byte table 0x47881c, ids
  0x28..0x145), `FUN_00464b20` (below that), PC `0x496510` (byte table 0x49af28, ids from 0xe), soldier `0x4a3040` (byte
  table 0x4a43dc, ids from 0x33).
- Real patrol behaviour (pauses at waypoints, waypoint scripts, `path2`) and walk vs run choice per soldier.
- Skill ids behind the SCOT flag bits (profile.cpf PC numeric fields).
- When "Robin des villes" (RobinTown) is used instead of RobinHood (the team composition per campaign chapter).
- Footsteps: the `FUN_0045abf0` event carries `sprite+0xfc` as the ground material (9 for some action sounds,
  `0x4a83bc`) to `FUN_005ae380`; climbs and links write it from their record (`0x4921cf`, `0x46ce3d`). The write
  on ordinary ground is not found. Engine: `Materials::at` under the feet [data].
- Mode-4/5 idle randomness and when the game picks idle 0/1 vs 3 at runtime.
