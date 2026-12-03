# Hero actions and combat (workstream Q, round 5)

Order/action system of Game.exe, and what `engine/src/actions/` implements. Tags:
**[bin]** = read in the binary, **[data]** = read from the game files, **[vis]** = from looking at the frames,
**[inf]** = inferred or a stand-in value.

## 1. Orders = animation ids [bin]
- An order (`RHorder`) carries an action id at `+0x24`. That id is the `.rhs` `anim_id`: the sprite plays
  `table[id] + facing` (see `animation.md` §2).
- Return codes of the dispatchers: 0 = key-frame event, 1 = done, 3 = finished/other.
  Ghidra shows these as floats: 1.4e-45 = 1, 2.8e-45 = 2, 4.2e-45 = 3.
- Dispatchers (vtable slot 0x94):

| class | vtable | dispatcher | jump tables | falls back to |
|---|---|---|---|---|
| human (base) | 0x6779c8 | `FUN_00475bd0` | byte 0x4787f4 (ids 0x28..0x145) → dword 0x4786e8 (77 cases) | `FUN_00464b20` (ids < 0x28) |
| player character | 0x677df4 | 0x496510 | byte 0x49af1a (ids 0xe..0x147) → dword 0x49ae18 (68 cases) | `FUN_00475bd0` |
| soldier | ≈0x677fec | 0x4a3040 | — | `FUN_0048d510` |

- Accept-order (slot 0x80): human `FUN_00472070`, PC 0x494920, soldier 0x4a2590.
- Many PC and soldier functions are missing from Ghidra's function list. I decompiled them by address.
- Key frame [bin] (`FUN_005b7720`), from the group `unk`:
  - Normally the effect fires at (frame `unk`, tick 0).
  - `unk` = 0: (1, 0) if `dur[0]` = 0, else (0, 1).
  - `unk` ≥ n−1 with n > 2: (n−2, `dur[n−2]`).
  - One-frame groups with dur < 2 never fire.
  - Implemented as `actions::key_tick`.
- Script actions → order types (`RecordAction` 0x573450):

| script action | order type |
|---|---|
| 0 | 0xa1 |
| 1 | 0x1a |
| 2 | 0x1d |
| 3 | 0x22 |
| 4 | 0xb2 |
| 5 | 0x32 |
| 6 | 0x33 |
| 7 | 0x34 |
| 8..16 | 0x3b..0x43 (with an antagonist) |
| 17 | 0x87 |
| 18 | 0x88 |
| 19 | 0x20 |
| 20 | 0x4d |

## 2. Damage, health, knock-out [bin unless tagged]
- Sequence elements carry an order to *another* actor (the victim):
  - `FUN_00584d60(level, type, actor)` and `FUN_00585ea0(level, type, actor, source)`.
  - `type` is the victim's action id.
- Damage element, vtable 0x679d30:

| offset | field |
|---|---|
| +0x64 | source |
| +0x68 | u16 health damage |
| +0x6a | u16 KO damage |
| +0x6c | strong flag |

- Damage element constructors:

| constructor | arguments |
|---|---|
| `FUN_005861c0` | (1, 0x26, actor, hp, ko) |
| `FUN_00586100` | (1, 0x2b, actor, src, hp, ko) |
| `FUN_00586210` | (1, 0x2a, target, src, ko, type): flag = type == 3 |
| `FUN_00586270` | (1, 0x27, target, src, weapon, strength): sword |

- On accepting 0x26 the victim calls vtable+0xd8(ko, src) and vtable+0xbc(health, src).
- Human state `sprite+0x8c` comes from GetPosture 0x5762d0, SetPosture 0x5763e0, IsActorTied 0x579b10 and
  IsActorKO 0x579ac0:
  - 1 standing, 3 lying, 10 crouched, 0x12 tied.
  - The KO flag is at `+0x1ce`.
- Script `SetPosture(17)` = KO: mode 3 and vtable+0xdc(300, …), so **a knock-out lasts 300 ticks (12 s)**.
- Posture `+0x144` (`FUN_0046bcf0`): 1 standing, 10 crouched, 4–6 bow stance, 7–11 and 15 crouched variants.
- Hit reactions, by posture:

| posture | blow, alive (`FUN_004748f0`) | blow, killed | knock-down, KO (`FUN_00474ad0`) | knock-down, killed |
|---|---|---|---|---|
| standing | 40 | 41 | 44 | 41 |
| bow stance | 111 | 112 | 114 | 112 |
| crouched | 104 | 105 | 107 | 105 |
| lying / other | 42 | 43 | 46 | 43 |

  - The crouched knock-down can also play 102.
- `FUN_00483d90` queues pseudo-actions 315–318 (cases 0x45–0x48 → anims 44, 114, 107, 46) and the get-ups:
  - 49 (0x31) after 44;
  - 117 (0x75) after 114;
  - 110 (0x6e) after 107;
  - 103 (0x67) after 46.
- **[inf]** The thresholds behind vtable+0xd8 and +0x164 are not decoded. The engine model:
  - KO points accumulate, and the character drops when they reach its current health;
  - health ≤ 0 = dead;
  - a hit on a lying character extends the knock-out.
- Health values:
  - soldiers: profile.cpf section 4, the u16 right after the three strings (80..120) [data];
  - civilians: 50 [inf];
  - PCs: `+0x92` (Robin 100, Will 200) [inf: meaning].

## 3. Hero actions
| action | anims | effect | addresses / evidence |
|---|---|---|---|
| crouch / sneak | 13 down, 14 idle, 16 walk, 18 up | posture 10 | keyset1 C / S; noise code treats 0, 1, 3, 0xe as idle |
| punch (knock out) | 123 | key frame: `FUN_00586210` KO hit. **150** if the PC's slots `+0x48..+0x50` contain item 3 (`FUN_0049d4f0(3)`), else **80**; non-PC attackers **40** | case 0x2e at 0x477a59 [bin] |
| bow | 85 draw → 93 shoot (94 crouched) → 86 put away | key frame of 93/94: `FUN_0047bb60` spawns the arrow | cases 0x11, 0x12, 0x18, 0x19 [bin] |
| take a body | hero 101; victim 118 → 119 | carry | `RecordTakeCorpse` 0x574a70: move (walk 6 / run 10), then action 0x65 [bin] |
| leave a body | hero 102; victim 178 | drop | `RecordLeaveCorpse` 0x574db0: action 0x66 [bin]; 178 [vis] |
| tie up | hero 101 + 102 **[inf]** | state 0x12 | only the tied state is confirmed (IsActorTied) |
| search a body | 122 (crouched 282) | key frame takes the purse `+0x4f0` | [bin] |
| fist / staff blow | 138 / 139 | post 149 / 148 to the target | [bin] |
| pick up an item | 126 / 248 crouched | | [bin] |
| sword | 59–66 attacks, 67–75 parries | 0x27 element, −max/10 of `+0x1cc` per hit | [bin] / [inf] |
| jump / vault | 25–33 | PC case 3 sets z velocity 15 / 20 / 8 | [bin] / [inf] order |

Arrow [bin]:
- Object 0x168 bytes, constructor `FUN_004a6670`, vtable 0x678288, projectile type 5.
- Physics `FUN_004b44b0`: gravity −0.801 per tick if flag `+0x160` is set, else −7.209.
- Trajectory solver `FUN_004b4260`.
- Hit chance `FUN_004500c0(skill, dist)` from a table. On a miss the aim point is jittered by ±2.
- The hit callback `FUN_004a6450` posts value 0x1c (28), used here as the arrow damage [inf].
- A projectile that lands near an actor posts order 0x6c (108).
- Sprite: `Characters/ACCESSORIES_Arrow.rhs`, object "ACCESSOIRES Fleche", anim 95, 16 directions × 9 frames.
  - Frame 4 = level, by look [inf].

Player character records, profile.cpf section 3 (`FUN_00565490`). After the three str16:

| field | offset or size |
|---|---|
| u8 | +0x34 |
| hero | u8 +0x35 |
| u16 | +0x36, +0x38, +0x3a |
| class code | 4 bytes |
| u32 | +0x40, +0x44 |
| slot 1 | u32 +0x48, ammo u16 +0x54 |
| slot 2 | u32 +0x4c, ammo u16 +0x56 |
| slot 3 | u32 +0x50, ammo u16 +0x58 |
| skills | 4 × u32 +0x5c..+0x68 |
| u8 | +0x6c |
| bound | 4 f32 + u8 |
| point | 2 f32 |
| u16 | +0x8e |
| u32 | +0x94, +0x98 |
| u16 | +0x92 |
| u16 | +0x90 |

| PC | slots | ammo | skills |
|---|---|---|---|
| Robin | 1, 2, 4 | 12, 0, 6 | 23, 21, 22 |
| Little John | 20, 3, 10 | | 25, 24, 9 |
| Tuck | 19, 12, 14 | | 27, 28 |
| Stuteley | 17, 11, 18 | | 21, 28, 27 |
| Will | 5, 8, 7 | | 21, 22, 29 |
| Marian | 1, 16, 15 | | 23, 24 |
| MerryManA | 1, 6 | | 22, 27 |
| MerryManB | 11, 16 | | 21, 24, 28, 29 |
| MerryManC | 20, 13 | | 26, 9 |

- Skill 21 = climb: every climber has it.
- Item 1 = bow [inf].
- Item 3 = strong punch [bin].
- The rest of the item → action-name mapping is not decoded. The candidate names are Level.res TEXT [304..319]
  "Use bow … Whistle" and items [89..97].

Keyset1 (Level.res TEXT [151..178]):

| keys | function |
|---|---|
| C | Crouch down |
| S | Get up |
| G / H / J | Action 1 / 2 / 3 |
| LCTRL | move during action |
| A / SPACE / BACKSPACE | QuickAction save / start / clear |
| LSHIFT + click | go behind a house |
| LALT | field of vision |

## 4. Engine (`engine/src/actions/`)
- `mod.rs`:
  - `Actions` lives in `Scene::actions`.
  - `attach` runs at the end of `Scene::load`. It reads stats from profile.cpf, then appends a pool of 8 hidden arrow
    sprites, because the renderer sizes its per-sprite tables at creation.
  - `Scene::step` ends with `step_actions(tick)`.
- Hero orders: `order_crouch`, `order_action(h, Order::{Punch, Shoot, Tie, Carry}, target)`, `order_drop`,
  `order_context` and `slot_order`.
  - An action is a queue of steps: get up if crouched, approach to reach, then play anims with key-frame effects.
  - The hero walks there first, and re-paths if the target moves.
  - A new player move order cancels the action, as does a right click.
- NPCs:
  - `Npc { health, ko, state: Active | KnockedOut{until} | Dead, tied, carried_by }`.
  - A hit locks the NPC away from the AI (`Ai::set_locked`) and stops its mover. It is unlocked when it is back on
    its feet.
- **AI hooks:**
  - `Scene::on_npc_hit(target, source, Hit{health, ko})`;
  - `npc_state(i)`;
  - `npc_disabled(i)`;
  - `npc_at(p, tick)`;
  - `drain_action_events()`, which returns `ActionEvent::{Hit, KnockedOut, Died, WokeUp, Tied, PickedUp, Dropped,
    Noise{pos, kind, radius, source}, ArrowShot, ArrowLanded, Crouched, Cancelled}`.
- Stand-in numbers **[inf]**:

| quantity | value |
|---|---|
| punch reach | 30 ground px |
| body reach | 30 ground px |
| bow range | 520 |
| arrow speed | 24 px/tick |
| arrow arc | 6 % of the distance, at most 40 px |
| arrow hit radius | 22 |
| arrow aim | always hits; leads the target by its last-tick velocity |
| noise radius: punch | 150 |
| noise radius: bowstring | 60 |
| noise radius: arrow impact | 100 |
| noise radius: body drop | 80 |

  - Tied bodies never wake.
  - Carried bodies wake only after being put down.
- Controls in the viewer (`main.rs`):
  - C / S crouch and get up.
  - G / H / J arm slot 1..3. The bow (item 1) and the strong punch (item 3) are implemented; the next left click on a
    character carries it out.
  - Right click on a standing enemy = punch. On a body = pick it up; with Shift = tie it up. On the ground while
    carrying = put the body down. Otherwise = stop.
  - The pathfinder-graph toggle moved to Shift+G.
  - **[inf]** The original cursor modes are not decoded.
- `stats.rs` parses the PC and soldier numbers. `ids.rs` holds the anim ids.
- Tests (`actions/tests.rs`, on real data from H02_Not_EC):
  - the key-frame rule;
  - profile stats;
  - crouch, sneak and stand for Robin and Little John (13 → 14 → 16 → 14 → 18);
  - punches by both heroes: 123; the soldier plays 44 and holds; it wakes after 300 ticks with 49 → 3; Little John
    knocks out in one blow;
  - walk to the target, then punch;
  - Robin's arrow: 85 → 93 → 86; the arrow moves every tick; it hits; health drops by 28; the soldier plays 40;
    later shots kill him (41);
  - Little John has no bow;
  - carry and drop for both heroes: 101, 118 → 119, the body follows, 102, 178;
  - a tied soldier stays down;
  - with the AI on, a knocked-out soldier stays put.
- Screenshots: `engine/src/bin/rhactions.rs` writes `extracted/round5/01..09_*.png` (H04_Lei_VL): crouched Robin,
  arrow in flight, hit, Little John's punch, KO, lift, carry, drop, tie.

## 5. Open questions
- KO and health thresholds (vtable+0xd8, +0x164).
- Exact arrow speed and damage, and the hit-chance table `FUN_004500c0`.
- The tie-up order id and the hero animation for it. The tied victim anims may be soldier 140–151
  (hands bound?) [vis, unsure].
- Uses of 120/121/179 (body hanging upright).
- Item → action mapping for slots other than 1 and 3.
- The original right-click / cursor-mode logic.
- Noise kinds of `FUN_005c2ec0` (kinds 2, 4 and 0xd were seen) and their radii.
- Scripts and actions share `Ai::set_locked`. If a script locks an NPC that is then hit, the recovery unlocks it.
