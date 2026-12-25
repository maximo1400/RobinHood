# Hero actions and combat

Order/action system of Game.exe, and what `engine/src/actions/` implements. Tags:
**[bin]** = read in the binary, **[data]** = read from the game files, **[vis]** = from looking at the frames,
**[eng]** = engine policy or approximation.

## 1. Orders = animation ids [bin]
- An order (`RHorder`) carries an action id at `+0x24`. That id is the `.rhs` `anim_id`: the sprite plays
  `table[id] + facing` (see `animation.md` §2).
- Return codes of the dispatchers: 0 = key-frame event, 1 = done, 3 = finished/other.
  Ghidra shows these as floats: 1.4e-45 = 1, 2.8e-45 = 2, 4.2e-45 = 3.
- Dispatchers (vtable slot 0x94):
  Table bases below precede object vtable pointers by 8 bytes.

| class | vtable | dispatcher | jump tables | falls back to |
|---|---|---|---|---|
| human (base) | 0x6779c8 | `FUN_00475bd0` | byte 0x4787f4 (ids 0x28..0x145) → dword 0x4786e8 (77 cases) | `FUN_00464b20` (ids < 0x28) |
| player character | 0x677df4 | 0x496510 | byte 0x49af1a (ids 0xe..0x147) → dword 0x49ae18 (68 cases) | `FUN_00475bd0` |
| soldier | ≈0x677fec | 0x4a3040 | — | `FUN_0048d510` |

- The byte-table addresses above are id-indexed bases (`table + id`). The code indexes from the lowest id:
  human `[id − 0x28 + 0x47881c]`, PC `[id − 0xe + 0x49af28]` [bin].
- Accept-order (slot 0x80): human `FUN_00472070`, PC 0x494920, soldier 0x4a2590.
  - Their element-type switches: human `[type − 0x13 + 0x4746a0]` → dword 0x4745dc; PC `[type − 0xa + 0x495eac]` →
    dword 0x495e10 [bin].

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
- Script `SetPosture(17)` = KO: mode 3 and vtable+0xdc(300, …): it sets the KO meter to 300 (the maximum).
- **KO meter** [bin]:
  - Human base vtable `0x6779d0`. Derived vtables: `0x677824` (civilian, see Net), `0x677ff4` (soldier, written in ctor `0x4a1c50`/`0x4a1e13` **[bin]**),
    `0x677bf8` (abstract).
  - PC vtable `0x677dfc` [bin]. The PC order dispatcher
    `0x496510` is referenced only from `0x677e88` = `0x677dfc + 0x8c`, the dispatcher slot of the human base
    (`0x6779d0 + 0x8c` = `FUN_00475bd0`); `+0xd8` there is the shared `0x471e50`. In it: `+0xb4` = `0x49e850`,
    `+0xb8` = `0x49e8a0`, `+0xc0` = `0x49ff60` (returns the profile record u16 `+0x8e`), `+0xcc` = `0x49f500`
    (u16 `+0x14` of the object at `+0x600`), `+0xd4` = `0x49b930`, `+0xdc` = `0x49b9c0`, `+0xe0` = `0x49f520`,
    `+0x104` = `0x49bfd0`.
  - **[bin + data]:** the PC constructor (`0x48f2xx`, which writes vtable `0x677dfc` at
    `0x48f33b`) stores `[ebp+0x40]` (the section-3 profile record, fallback `DAT_006c0e84+0x14` records) at
    `+0x5fc` and the **band member object** `ebp` at `+0x600`.
    - `+0xc0` = `0x49ff60`: u16 `[+0x5fc]+0x8e` = the profile record field the serializer `FUN_00565490`
      reads right after the SBGeoPoint. **64 for every PC** in profile.cpf (Robin, RobinTown, Little John,
      Tuck, Stuteley, Will, Marian, MerryManA/B/C) — the same period as an ordinary soldier.
    - `+0xc4` = `0x49f6a0` writes u16 `[+0x600]+0x14`; `+0xcc` = `0x49f500` reads it. `+0xd4` = `0x49b930`
      calls the shared health setter `FUN_00482150` (which ends in `+0xc4`) and compares the result through
      `+0xcc`, so **`[+0x600]+0x14` is the hero's health**: the band member's `+0x14` (`notes/campaign.md`),
      set to **100** by the band-member constructors `0x55bc30` / `0x55bc90` and capped at 100 by healing.
    - So the PC KO scale is the hero's **current** health, not a constant. The soldier vtable `0x677ff4` has
      the same shape (`+0xc4` `0x48e620` / `+0xcc` `0x48e610` on `+0x4c8`, `+0xd4` `0x482150`), so a
      soldier's scale is also its current health (wired in `on_npc_hit` before subtracting health damage).
    - In case 0x26 of `FUN_00472070` the victim calls `+0xd8(ko)` (0x47329b) **before** `+0xbc(health)`
      (0x4732b8): the KO is scaled by the health before the blow.
  - The meter is a u16 at `+0x1c8`, clamped to 0..300.
    - `+0x1ce` is the KO flag.
    - `+0x1ca` is the recovery countdown.
  - `+0xdc` set meter, `FUN_00471c00` (`0x48d990` in the derived classes wraps it):
    - the character goes down when the meter rises above **69** (0x45);
    - it gets up when the meter falls below **30**;
    - **while tied (posture 0x12) or while the carrier pointer `+0x254` is non-null the meter is held at ≥ 30**, so a
      body cannot wake while carried or tied;
    - on going down, `+0x1ca` = vfunc `+0xc0()`.
  - `+0xd8` add KO, `FUN_00471e50` with `FUN_00471ed0`:
    - for a positive hit, meter += `ko × 100 / vfunc+0xcc()`;
    - a negative value is subtracted, floored at 0.
  - Per-tick decay, `FUN_00471b00`: while meter ≠ 0 and `+0xc0()` ≠ 0, a countdown runs. At 0 the meter drops by 1
    (`+0xd8(-1)`) and the countdown reloads with `+0xc0()`, so 1 point per `period + 1` ticks.

| class | `+0xc0` recovery period | `+0xcc` KO scale |
|---|---|---|
| PC (`0x677dfc`) | `0x49ff60` = profile `+0x8e` = **64** | `0x49f500` = current health (band member `+0x14`, starts at 100) |
| soldier (`0x677ff4`) | `0x4a5b90` = profile record `+0x7c` (via `+0xa1c`) | `0x48e610` = `+0x4c8` (set by `+0xc4`, `0x48e620`) |
| civilian (`0x677824`) | `0x470450` returns **500** | shared `0x48e610` / `0x48e620` getter/setter (health 100) |
| generic human (`0x677bf8`) | `0x642ba3` = `_purecall` (abstract; `push 0x19; call _amsg_exit`) | shared `0x48e610` / `0x48e620` |

- Soldier `+0xc4` setup (`0x4a20a4..0x4a20ad`) passes the u16 at profile record `+0x30` into `0x48e620`
  [bin]. In section 4, `+0x30` is the health u16 immediately after the three 16-byte strings, so soldier KO scale
  equals its section-4 health [bin + data].
- Soldier `+0x7c` is the recovery-period u16 (getter `0x4a5b90` reads `[+0xa1c]+0x7c`; `+0xa1c` is the section-4
  record, set at `0x4a207c` from `DAT_006c0e84+0x24`) [bin]. The section-4 serializer `FUN_0056a7d0` reads it
  after the SBGeoBound (17 bytes, `FUN_00607c70`) and SBGeoPoint (8 bytes, `FUN_005fc2a0`), followed by u32
  `+0x80` and u32 `+0x84`. Offset from the end of the three strings: 70 bytes [bin].

  - Values: **64** for records 0–51 and 63–67 (57 records total), 3 for records 52–58, 10 for records 59–62 (4 records) [data].
- Decay driver: `FUN_00471b00` is the first call of the human tick `FUN_0048a980` (vtable `+0x28` of civilian `0x677824`
  and generic human `0x677bf8`); the soldier tick `0x4a5890` (soldier vtable `0x677ff4+0x28`) ends by calling
  `FUN_0048a980` [bin]. `FUN_00471b00` itself staggers other work by `(id ^ frame) & 0x3f`, so it runs every 40 ms
  tick [bin]. `0x4936f0` (PC `Update` at PC vtable `0x677dfc + 0x28 = 0x677e24` **[bin]**) also calls it.
- On going down, the countdown `+0x1ca` is loaded with the period only if it is 0 (end of `FUN_00471c00`) [bin].
- **Durations** (40 ms ticks): one point per 65 ticks, wake below 30.
  - Robin's punch (KO 80) on a health-80 soldier: meter 100 → 71 × 65 = **4615 ticks ≈ 185 s**; on health 100: 80 →
    51 × 65 = 3315 ticks ≈ 133 s; on health 120: 66, does not go down [bin + data].
  - Strong punch (KO 150, item 3) on health 80: meter 187 → 158 × 65 = **10270 ticks ≈ 411 s** [bin + data].

- `.rdata` contains `0x485200` in the civilian, human, generic-human and soldier vtables at
  `0x677824+0xc8`, `0x6779d0+0xc8`, `0x677bf8+0xc8`, and `0x677ff4+0xc8` [bin]. The generic-human slot
  `0x677bf8+0xc0` is `_purecall` (`0x642ba3`, runtime error R6025); its constructor sets the KO scale (health) to
  100 [bin]. Civilians use their own vtable `0x677824` (set at `0x470099` in the only OILE constructor
  `FUN_0046ffe0`, called from `0x4c1d86`), whose `+0xc0` = `0x470450` returns **500** [bin], so a civilian loses
  one meter point per 501 ticks: a punch of 80 keeps it down 51 × 501 = 25551 ticks ≈ 17 min. Engine:
  `CIVILIAN_KO_PERIOD` (it used 25).

  - For PCs (period 64): a KO of 80 on a healthy hero gives meter 80 → (80−29) × 65 = **3315 ticks
    ≈ 133 s**; on a hero at 50 health the same blow gives 160 → 131 × 65 ≈ 341 s.

  - `+0x254` stores a carrier pointer: the setter writes the passed pointer and clears it on release, while the
    character follows the referenced sprite [bin]. It is not a boolean flag.
- **Waking / reviving a knocked-out character** [bin unless tagged]:
  - For civilian vtable `0x677824`,
    these vfuncs are used:
    - `+0x44` = `0x485e90`, set posture (`sprite+0x8c`);
    - `+0x48` = `0x470160`, is dead (`+0xcc() < 1`);
    - `+0xcc` = `0x48e610`, health getter (`+0x4c8`);
    - `+0xd4` = `0x482150`, health setter.
    - The "KO scale" above is therefore the character's health [bin].
  - **Order / anim 189 (0xbd), "wake a comrade"**: human dispatcher `FUN_00475bd0` case 189 (0x4779d2).
    - It plays 189 facing the target `order+0x30`.
    - At the key frame, unless the target is dead, it calls target `+0x44(3)` (posture lying), then target
      `+0xdc(0, 0, 0)` (**KO meter set to 0**), then `FUN_00464630(target)`, which queues order 0xa1 at `+0x138`.
    - For a PC target it also says bark 0x17 (`+0x104` = `0x49bfd0`).
    - The KO meter is not reduced through `+0xd8`; it is set to 0 outright.
    - Setting posture 3 first (`0x4779f8`) replaces a tied posture (0x12), so the `FUN_00471c00` hold-at-30 rule no longer
      applies: `0x477a02` (`+0xdc(0,0,0)`) and `0x477a0a` (`FUN_00464630`) free and wake a tied body **[bin]**. A carried body stays held by `+0x254`.
    - The woken character gets up through the meter < 30 rule (the usual get-up).
  - The order is built from **element 0x4b**: human accept `FUN_00472070` case 0x4b (0x47405f).
    - The waker (the element's receiver) gets order 0x32, turns to the element source (`+0x64`, the body), then
      queues order 189 with `+0x30` = the body.
  - **Who posts element 0x4b:**
    - **PC context action** `FUN_00483500`, a method of the clicked character. It applies when the clicked
      character is a PC (or `type & 0x1f == 0x14` on the same side, `+0x130`), its KO flag `+0x1ce` is set, and the
      acting PC has **skill 24** (`FUN_0049d560(0x18)`, which scans the skills at `+0x5c..+0x68`).
    - [bin] `0x4835a6..0x48366a` looks up the acting PC's group for 189 and his current facing.
      `0x5bdd30` returns the group point. The game adds the sprite origin, subtracts the feet, measures
      projected length (`0x5fc6a0` with scale 1), then truncates to an integer (`0x642b7c`). This is
      the third argument to `0x49ffe0`. In `0x4a0020` it becomes the distance check (`0x4a01c6`,
      same area at `0x4a01e5`) and the reach of element 0x15 (`0x4a027c`). The **fourth** argument,
      0x28, is the QuickAction icon (`0x4a00ec..0x4a00fc`).
    - [bin] PC cursor vfunc +0x1c (`0x490e39` → `0x4837f0`) returns CUR 0x5d at `0x483846` for KO + skill 24. Offset 0x17a at `0x4835d8` is 2 × animation 189 in the action lookup, not a cursor id.
    - Skill-24 holders: Little John, Marian, MerryManB [data]. Robin, Tuck, Stuteley, Will and MerryManA/C
      cannot revive.
    - Otherwise the same function offers take-body (element 0x65) to PCs with skill 25 or 26.
      `0x4836f4..0x4837a9` uses the same formula with group 185 (`+0x172`) and icon 0x27.
      [data] For Little John facing directions 0, 2 and 4 the resulting distances are 15, 24 and 32 for
      waking and 9, 15 and 20 for lifting.
    - **Soldier AI** `FUN_00424d50` posts element 0x4b to itself with the body as source (0x426dcd, 0x427704). So
      guards wake comrades with **anim 189**, not with kneel 158–160 [bin; the substate of each call site is not
      checked].
  - Anim 189 exists for 59 character files: every soldier type, LittleJohn, LadyMarian, MerryManB, MerryManBow and
    MerryManStaff [data]. Lengths (ticks / key): soldier 17 / 3, Little John 45 / 9, Marian 85 / 14 [data].
  - **Healing (order / anim 217, 0xd9)**: PC dispatcher 0x496510 case 217 (byte table `0x49af1a` indexed by the
    order id → case 0x2b, 0x497da2) [bin].
    - It plays 217 on another target, or **238** when the target is the PC itself (0x497e3d).
    - At the key frame (0x497e78..0x497f12), when the target's `type & 0xf == 0xc`: `FUN_00484360(0x4b)` **on the
      target** (`ecx = ebp`): `+0xcc()` + 75, set through `+0xd4` when < 101, else `+0xd4(100)` (**health + 75,
      capped at 100**); then target `+0xdc(0, 0, 0)` (KO meter 0, so a knocked-out target gets up) and target
      `+0x104(0x16, 0, 0xff)`. A `BOOM` target (`type & 0xf == 9`) gets element 0x9a instead (`0x497ed8`): `ActivatedByHeal`, engine `TargetEvent::Heal` **[bin]**.
    - Then, whatever the target, the healer's `+0xe0(0x10, 1, 1)` = `FUN_0049f520(item 16, 1, 1)`: **one charge of
      item 16 is used** (the slot's ammunition, mirrored at `+0x4ec+0xe50`); when `WORD [edi] == 0` (`0x49f57a`), `FUN_0049d890(slot)` clears the active item and,
      with the flag (`arg3 != 0`), `vfunc+0x104` posts order `0x18` (`0x49f59c..0x49f5a9`) — only when the item is spent **[bin]**.
    - The order is built from element 0x57 in PC accept case 87 (0x495592). That element is posted by UI code
      `FUN_004df550`: approach 0x2d = **45** px; the target is the character under the cursor (`FUN_004e04c0` →
      `FUN_004c7d80`, pick mode 10) or one passed by `FUN_004e17c0(target, 0x10)` (called from 0x5da16b:
      a left click on a hero's portrait while item 0x10, or the shield 6 / 7 → `0x4e0fb0`, is armed **[bin]**; engine:
      `SelectHero` in `main.rs`). Clicking the healer herself heals herself (238).
    - **Arming = item 16 in an action slot** [bin]: HUD event 0x15 (`FUN_005460c0`) reads the slot's item from
      profile `+0x48 + slot × 4` and posts event 0x16, which stores the item number in the HUD mode `+0xa2`
      (also refused when the per-slot flags `+0x508` / `+0x50b` of `FUN_0049d590(item)` are set). The map click
      handler `FUN_004ddfb0` switches on `+0xa2`: modes 2/3, 5, 8, 9, 10, 11 and **0x10** (→ `FUN_004df550`).
      So the "mode" is the item number, and the heal item is **16**.
    - Item 16 holders: **LadyMarian** (slot 2, 12 charges) and **MerryManB** (slot 2, 10 charges) [data]: exactly
      the two characters with anim 217. No skill is checked. Anim 238 is "eat": Tuck (item 14) and MerryManC
      (item 13) play it for their food [data].
    - Engine: `Order::Heal` (see section 6, Engine).
- Posture pair (`FUN_0046bcf0(sprite_posture, sub_posture)`, `ret 0x8` [bin]): `sprite+0x8c` = outer posture (`1` standing, `10` crouched, `3` lying, `12`/`13` dead, `20` beggar), `human+0x144` = sub-posture (`0..3, 12..14, 16, 17` unarmed, `4..6` bow stance, `7..11, 15` sword stance). Earlier rounds swapped `human+0x144 == 7..11` (sword stance) with `sprite+0x8c == 10` (crouched).
- Hit reactions, by posture (`FUN_004748f0`, `FUN_00474ad0`, `FUN_00474d60`, `FUN_00475bd0` cases 0–7 & 29–44) [bin + data]:

| posture | blow, alive | blow, killed | knock-down, KO | dead-hit / KO / dead-fall lie | get-up |
|---|---|---|---|---|---|
| standing unarmed (`sprite+0x8c == 1`, `+0x144` unarmed) | 40 | 41 | 44 (pseudo 315) | 47 / 48 / 45 | 49 |
| crouched (`sprite+0x8c == 10`, PCs only) | 42 (stays crouched `(10, 0)`) | 43 | 46 (pseudo 318) | — (ends lying 3 / dead 13) | 49 |
| sword stance (`sprite+0x8c == 1`, `+0x144` 7–11, 15) | 104 (heavy stagger 102) | 105 | 107 (pseudo 317) | 106 / 108 / 109 | 110 (+103 dazed when `ko_meter > 40`) |
| bow stance (`sprite+0x8c == 1`, `+0x144` 4–6, bowmen only) | 111 | 112 | 114 (pseudo 316) | 113 / 115 / 116 | 117 |

- `FUN_00483d90` queues pseudo-actions 315–318 (cases 0x45–0x48 → anims 44, 114, 107, 46) and get-ups: `49` after `44`/`46`, `117` after `114`, `110` after `107` (followed by `103` sword-dazed stagger with stars + `EVENT-ADVERSARY-WEAK` when `ko_meter > 40`, `0x4751d5` / `0x483f2a`) [bin].
- KO and death thresholds [bin] (decoded in §2; engine `KO_DOWN_THRESHOLD` / `KO_UP_THRESHOLD`):
  - KO points add `ko × 100 / current health` to the meter (`+0xd8` = `FUN_00471e50`), and the character goes
    down when the meter rises above 69 and gets up below 30 (`+0xdc` = `FUN_00471c00`);
  - health < 1 = dead (vfunc `+0x48` = `0x470160`);
  - a hit on a lying character adds to its meter, so it extends the knock-out.
- Health values:
  - soldiers: profile.cpf section 4, the u16 right after the three strings (80..120) [data];
  - civilians / generic humans: **100** (`0x486453`: `mov word ptr [esi+0x4c8], 0x64`) [bin];
  - PCs: **100**, held by the band member object (`+0x600` → `+0x14`, constructor `0x55bc30`) [bin].
    `+0x92` (Robin 100, Will 200) is the AI's forest visibility factor (`notes/ai.md`). The
    engine starts every PC at 100 (`HERO_HEALTH`); the HUD / defeat check use live action health.
- Soldier stats use each BORG actor's section-4 profile index (`type_idx`), not its `.rhs` stem:
  duplicate names such as `Crossbowman05`, `Knight02` and `Officer02` have distinct records. `SD[51]`
  (`Crossbowman05`) has sword index 27 although section 1 has 27 entries; the engine ignores that
  out-of-range fighting-profile index rather than indexing past the table.

## 3. Hero actions
| action | anims | effect | addresses / evidence |
|---|---|---|---|
| crouch / sneak | 13 down, 14 idle, 16 walk, 18 up | posture 10 | keyset1 C / S; noise code treats 0, 1, 3, 0xe as idle |
| punch (knock out) | 123 | key frame: `FUN_00586210` KO hit. **150** if the PC's slots `+0x48..+0x50` contain item 3 (`FUN_0049d4f0(3)`), else **80**; non-PC attackers **40** | case 0x2e at 0x477a59 [bin] |
| bow | 85 draw → 93 shoot, or 90 raise → 94 shoot an arc (**not** a crouched shot) → 86 put away | key frame of 93/94: `FUN_0047bb60` spawns the arrow | cases 0x11, 0x12, 0x18, 0x19 [bin] |
| take a body | hero 101; victim 118 → 119 | carry | `RecordTakeCorpse` 0x574a70: move (walk 6 / run 10), then action 0x65 [bin] |
| leave a body | hero 102; victim 178 | drop | `RecordLeaveCorpse` 0x574db0: action 0x66 [bin]; 178 [vis] |
| tie up | hero 240 (element 0x72) [bin] | posture 0x12, anim 219 | skill 27: Tuck, Stuteley, MerryManA |
| search a body | 122 (crouched 282) | key frame takes the purse `+0x4f0` | [bin] |
| pickpocket | 124 | standing steal from unaware NPC (RobinHood / RobinTown only); not in Game.exe | [eng] |
| fist / staff blow | 138 / 139 | post 149 / 148 to the target | [bin] |
| pick up an item | 126 / 248 crouched | | [bin] |
| sword | 67–75 strikes, 59–66 low strikes | 0x27 element resolved by the victim, see §6 | [bin] |
| jump / vault | 25–33 | up 25→26→27, down 28→29→30, hop 31→32→33 | [bin] `0x49df87..0x49e62b` (32 at `0x49e585`) |

Arrow [bin]:
- Object 0x168 bytes, constructor `FUN_004a6670`, vtable 0x678288, projectile type 5.
- Physics `FUN_004b44b0`: gravity −0.801 per tick if flag `+0x160` is set, else −7.209.
- Trajectory: `FUN_004b4260`.

- **Hit roll & miss scatter (`0x47be4e..0x47bf48`, in `FUN_0047bb60`)** [bin]: `chance =
  FUN_004500c0(shooter vfunc +0x128, ftol(3D dist))`; `rand() % 100 + 1 <= chance` hits (no change).
  Otherwise three `rand() % 5 − 2` (z, y, x for `0x5df4f0`) are scaled by `1.0 − 0.01 ·
  archery_level` (`[0x67749c] = 1.0`, `[0x677b6c] = 0.01`; level = experience `[+0x1c4]+0x10`) and
  added to the launch velocity returned by `FUN_004b4260` (`v = Δ · 0.5 / (steps + 1)`, applied every
  2 ticks), so the landing moves by `δ · ticks / 2`. PC vfunc `+0x128` = `0x48f9c0` (profile `+0x36`,
  static): Robin (skill 100, archery 100) never scatters. Engine: `Scene::arrow_scatter`; the vertical
  component affects 3D flight.
- **Experience objects (actor `+0x1c4`, vtable `0x6790bc`)** [bin]: `[combat, archery]` progress
  `+0x4/+0xc`, level `+0x8/+0x10`. PCs: `0x51d480` (section 3 `+0x38` / `+0x36`), and in a campaign
  `+0x1c4` *is* the band member (`0x55bc90` → `0x51d480`; also PC `+0x600`). Soldiers: `0x51d4b0`
  (section 4 `+0x3e` / `+0x3c`, `0x4a20d9`). Add = vfunc `+0xc8` (PC `0x49fc80`, others `0x485200`
  → `FUN_0051d4e0`); a PC level change scores `AddCampaignValue(2, 100)` (`0x49fcbb`). The levels do
  **not** feed vfunc `+0x124/+0x128` (static profile reads); their only readers are the arrow scatter
  (`0x47bee9`), the melee award (`0x47e89b`) and the HUD gauges (`0x51df00`).
- **In-mission XP** [bin]: arrow kill (`0x473995..0x4739af`, victim `vfunc +0x48` = `0x470160`:
  `health <= 0`) → shooter `+0xc8(1, 20)`; sword blow with damage (`0x5c1dd0 > 0`) leaving the victim
  at `health <= 0` (`0x47e875..0x47e8d1`) → attacker `+0xc8(0, 20 + max(0, victim − attacker combat
  level))`. Engine: `Actions::add_experience`, `stats::Experience`.
- **Arrow hit callback (`0x4a68e0`, vtable `0x678288` `+0x78`)** [bin]: calls `ranged_profile->0x4502e0(is_arc)` (`profile.cpf` section 2, `FUN_00569f40` `0x56a0b4`: 4 × 81-byte records; file offset `+0x26` -> memory `[+0x02]` direct damage, file `+0x4f` -> memory `[+0x2a]` arc damage) and posts element `0x28` (`0x586160` -> `FUN_00472070` case `0x28` at `0x473976`). Direct damage: Robin `100` (record 0), Marian / MerryManA / MerryManBow `75` (record 1), enemy Archer `10` (record 2), enemy Crossbowman `20` (record 3). (`FUN_004a6450` / `0x1c` — that is the **apple** hit callback posting `EVENT-APPLE`!)
- A projectile that lands near an actor posts order 0x6c (108).
- Sprite: `Characters/ACCESSORIES_Arrow.rhs`, object "ACCESSOIRES Fleche", anim 95, 16 directions × 9 frames.
  - [bin] Level flight selects frame 4. At `0x4a6da5..0x4a6dd7` the index is `4 + trunc(degrees / 15 + 0.5)` (doubles `0x678320`, `0x6774b8`), as in `arrow_pose`.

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
- Item 1 = bow **[bin]** (bow shoot `0x4968e9..0x496900` queries `vfunc+0xe4(1)` arrow count).
- Item 16 = heal (Marian, MerryManB) [bin + data]; the HUD mode `+0xa2` is the armed slot's item number.
- Item 3 = strong punch [bin].
- Level.res TEXT [304..319] (“Use bow … Whistle”) and [89..97] name the items. See §7.

Keyset1 (Level.res TEXT [151..178]):

| keys | function |
|---|---|
| C | Crouch down |
| S | Get up |
| G / H / J | Action 1 / 2 / 3 |
| LCTRL | move during action |
| A / SPACE / BACKSPACE | QuickAction plan (next slot) / launch everyone's first / clear everyone's **[bin]**, see QuickActions below |
| LSHIFT + left-click near house door | move selected heroes through closest door within 96 px **[eng]**. Game.exe uses the picked sector (`0x4debf0`, `0x4cc6a0`, `0x519b67` tests bit 12 and reads `+0x58`) [bin] |
| LALT | field of vision |

## 4. Engine (`engine/src/actions/`)
- Reserve 8 hidden arrow sprites before the renderer sizes its tables. Actions step after movement.
- Search (Robin/Marian, 122 or crouched 282) transfers property 1 to the purse from KO, tied or dead bodies. Search precedes carry while money remains. Shift ties.
- Pickpocket (RobinHood/RobinTown, 124) takes money from standing unaware NPCs (main < SEEKING) **[eng]**: Game.exe has no such order. Its click handler offers the search (element 0x55, anim 122) only on KO'd or dead people with money (`0x48c028..0x48c16b`), and 124 is queued only by element 0x5a (`0x4958ed`), the purse throw (`0x4df9dd`, `0x4dfaa2`). So there is no original distance; the engine uses `BODY_REACH`. Default on civilians, Shift+right-click on others. Tuck and Will lack punch 123 and use Sword against unaware hostiles.
- New moves and right clicks cancel actions.

### QuickActions [bin]
  - **Storage [bin]:** every PC has **3 slots**: `+0x514[3]` order sequence (`RHSequence`, element count `+0x10`), `+0x520[3]` optional prefix sequence, `+0x52c[3]` simple-action type (1 → `FUN_0046b9e0`, 2 → `FUN_0046bab0`, 3 → item/action on target `+0x544[3]` with param `+0x550[3]`), `+0x538[3]` portrait icon, `+0x50e[3]` (u16, only ever set to 0 and saved). Setters: `0x490cd0` (store a sequence, freeing the old one), `0x490d50` (type 1/2), `0x490da0` (type 3, called from the armed-action code `0x4cce00..0x4cd83a`), `0x490c80` (clear). `FUN_004d2300(pc, slot)` = slot filled. Saved with the PC (`0x493da0`, error ids `0x910..0x942`).
  - **Plan mode [bin]:** "Save QuickAction" key → `FUN_00513ff0`: not planning → slot = `FUN_00514470` (first slot no *selected* PC uses; 0 if all three are used) and msg 5 (`0x5130c0`: `HUD +0x59 = 1`, global `0x6c12b6 = 1` changes the cursor, the slot button is highlighted `0x5d8f20`); already planning → msg 9 with `(slot + 1) % 3`. Msg 6 (`0x513150`) leaves plan mode. Orders given while planning go into the planned slot (setter replaces the slot's sequence). **One order per plan** — every plan-mode order handler (`0x4d7880` moves, item handlers `0x4df070..0x4e1630`, context `0x48be40`, crouch/get up `0x4d21b0`, character click `0x4ccad0`) stores through PC vfunc `+0x170` (= `0x490cd0`, vtable slot `0x677f6c`) and then posts HUD msg 6 (`FUN_00549250(6, pc)` → `0x513150`: `HUD +0x59 = 0`), so plan mode ends after the planning click. Engine: `QuickActions::settle` (once per frame, from the frame loop after input) ends plan mode after a click stored orders (a group move / crouch fills every selected hero's slot first).
  - **Launch `FUN_004904c0(slot)` [bin]:** each stored order is checked first; any failure → msg 2 and the slot is **kept**. The check calls the order owner's (the PC, type `& 0xf == 0xc`) vfunc `+0x108` = **`0x49c680`** (PC vtable `0x677dfc`) with the distance flag 0, i.e. the PC's element-accept predicate on the *current* state, per element: moves 0x14/0x16/0x17/0x4d/0x4e only need `FUN_00493ae0` (able to act); 0x15 also its target alive (`+0x12`); target orders check the target alive / posture (0x6d: target posture 0xc/0xd/0xe, i.e. down, and not held by another PC `+0x5e0`), item counts (vfunc `+0xe4(item)`), throw reach `FUN_004a16c0`, etc. **Every** order of the sequence is checked against the state at launch (so `[Punch g, Tie g]` with `g` standing is refused). Element 0x15 with a second target (`+0x1a`) also checks `FUN_00490450`. **`+0x268` counts melee opponents** (`0x47c600`, `0x4852d7`). With opponents, the prefix permits only 0x51 (`0x49057b`), the main sequence only moves 0x14/0x15 (`0x490664..0x490688`). Element 0x66 requires a body (`+0x5cc != 0`, `0x49c81a`). Simple crouch/get-up bypass the sequence loop (`0x4d228b` → `0x4908b9/c2` → `0x46bab0/0x46b9e0`). Otherwise the whole sequence is posted to the PC (`0x58a3d0`) and the slot is **emptied** (one-shot). Each hero runs his own sequence, so heroes act in parallel.
  - **Message handler `0x4dc2c0` (jump table `0x4dcd2c` / index `0x4dcd84`) [bin]:** msg 1 = launch slot (`[+8]`) of one PC (`[+0x10]`) or, without one, of every PC in `engine+0x48dc`; msg 3 = clear one slot (one PC / all); msg 4 = clear all three slots (one PC / all); msg 0xa = show the slot's planned path (`0x5c77f0`, hover). Msgs 1/3/4 first post msg 6 (end plan mode).
  - **Keys [bin]** (`0x517b10`, on key release): Save (slot 22) is the hot key of the plan button (`0x510771` → HUD `+0x2056`). Start (slot 23) = msg 1 without PC, slot 0: everyone's first (`0x518041`). Clear (slot 24) = msg 4 without PC: every slot of everyone (`0x518086`). `FUN_00519c70` (double tap 250 ms) reads a **gamepad** (`0x5fb770` = `GetDeviceState` of a `DIJOYSTATE`): button 7 released plans; with button 5 held one tap launches the current hero's first, two taps everyone's. The engine mirrors it on an SDL3 gamepad **[eng]**: Y plans, LT held + Y launches (one tap the lead hero's first, two taps everyone's); see `notes/hud-menus.md` §9.
  - **UI [bin]:** horn `BTTN 0x17` (`HUD +0x23a4`, tooltip `[287]`): visible only when some PC has slot 0 filled (`0x5140e3`), left click msg 1 (all, slot 0), right click msg 3 (all, slot 0), hover msg 0xa. Portrait (`RHWidgetPortrait`) has three slot buttons `+0x97c/+0xa80/+0xb84` (stride `0x104`, tooltip `[286]` "Launch a QuickAction"), shown when filled (`0x5d90c0`) with the slot icon: `+0x538[slot]` is a **titbit id** (see below); `0x5c7fb0(id)` returns the titbit's sub-type = icon frame of `DEFAULT.RES PICC 0x10`, `0x5c8780(id)` whether it has a drop-shadow entry (type 0x11) [bin]. `[285]` "Plan a QuickAction" is a HUD widget built at `0x50c46c` (see [HUD](hud-menus.md) for art and placement). A clover save clears the PC's three slots (`0x49facc..0x49fb2a`, msg 3 × 3).
  - [eng] Plan with Z (Original A) or BTTN 0x01 [285] at (W − 60, 13). Shift+Space launches, Space pauses. The three pips under each health bar launch, clear on right-click or select a slot during planning.
  - Validate without distances (0x49c680). Require an upright visible hero, valid target and posture, charges and purse funds. Dry-run context. [bin] Check opponents separately from carrying and require a body for Drop (above). A failed step [eng: playback policy] or direct order aborts only that hero. Wait through disguise 246/247, listen 251–253 and leg-up transitions (deferred walk).
  - Save slots, planning and running sequences in SessionState::quick_actions (v13+). QuickCommand tags 0–3 move/action/context/scroll, 4 ActionAt (ground/self), 5 ShootTarget, 6 Bonus, 7 Drop, 8 Crouch, 9 MoveInto, 10 Door, 11 Interact, 12 Mount, 13 Protect (v50). [eng] The viewer can plan a plain Sword from a drag outside melee. Combat gestures post directly (`0x4de2d0`, `0x4e1e7a`) [bin].
  - **Markers, hover preview, slot icons, simple actions** (`engine/src/actions/quick.rs`, `ui/hud.rs`):
    - **Markers [bin]:** a planned order posts a **titbit of type 3** (`FUN_005c2ec0(pos, layer, 3, actor, subtype, pc, shadow, -1)`, depth `y + 1000.1`); its id is stored in `+0x538[slot]` and removed by `0x5c3440` when the slot is cleared / launched. Entry layout (0x38 bytes, `+8..`): `+8` type, `+0xc` sub-type, `+0x10/+0x12` frame / tick, `+0x14` actor, `+0x18` owner PC, `+0x1c` layer, `+0x20..+0x28` x/y/z, `+0x2c` depth, `+0x30` shown flag (0 at creation), `+0x34` id. Draw `FUN_005c3fc0` case 3: sprite group 6 (`PICC 0x10`), frame = sub-type; with an actor: centred, bottom 50 px above his feet (`FUN_005fc3c0(w/2, h + 0x32)`; riders / type-9 actors use their mount point); without: centred on the point (y − z). Shown when the owner PC is in the selection (`FUN_004b8f80(owner, 1) != -1`), or when `+0x30` is set — then only while the manager counter `+0xa4 ≥ 5` (blink). `shadow` adds a type-0x11 copy shifted 3 px (`0x5c5a6f`).
    - **Preview (msg 0xa) [bin]:** `0x4dc2c0` case 10 → `0x5c77f0(pc, slot, 1)` for one PC or every PC: sets `+0x30` of the slot's titbit(s). Posted by hovering the horn (slot 0, every PC) and the portrait slot buttons. `0x5c794b` sets the flag. The map update `0x4d15b4` → `0x4debe0` → `0x5c7970` clears it at `0x5c7a9d`. The counter cycles 15 down to 0 (`0x5c3b5d`, `0x5c72a4..0x5c72bb`). A hovered marker blinks even for a selected hero, visible for 11 ticks and hidden for 5 (`0x5c562e`, `0x5c5709`). Implemented in `QuickActions::markers`.
    - **Icons (`PICC 0x10` frames) [bin, sub-type per handler]:** walk 0 / run 1 (`0x4d7880`; a cross-layer destination adds the shadow copy when running), get up 4, crouch 5 (`0x4d21b0`), ale 8 (`0x4e0030`), catapult 10 (`0x4dfb50`), KO punch 0xc (items 2/3 `0x4e0550`), bow 0xe (item 1 `0x4df070`), shield 0x15 (`0x4e0fb0`, on the protected character), spy 0x18 (`0x4e0bf0`), strangle 0x19 (`0x4df330`), net 0x1a (`0x4dfe70`), wasps 0x1d (`0x4dfcf0`), purse 0x1e (`0x4df950`), tie 0x20 (`0x48be40` element 0x72), eat 0x21 (`0x4e14a0`), beggar 0x22 (`0x4e09d0`), apple 0x25 (`0x4df7b0`), whistle 0x2c (`0x4e1630`), heal 0x2d (`0x4df550`), character click 0x31 (NPC) / 0x35 (PC) (`0x4ccad0`), leg-up 0x34 (`0x4e0d80`). Context element 0x55 → 0x33 and 0x45 → 0xb (`0x48be40`), revive 0x28 (`0x483656`), carry 0x27 (`0x4837a7`), scroll / bonus 0x27 (`0x4b28d0`, `0x4b1d17`), mount 0 (`0x4910f3`). `BOOM` targets choose the first matching flag (`0x4bb78c` → `0x4bb0a0`) for both shots and interactions. In order, skill 0x17 gives 0x33, lever 0x30, search 0x2f, take 0x27, named handle 0x24, arrow 0xe, kick 0x1f (named) or 0x36, stone 10, apple 0x25, heal 0x2d, default 3. [eng] Synthetic Sword, Drop and Pickpocket use 0xd, 0x27 and 0x26. Portrait slot buttons draw the icon fitted into an 18×15 button on the health plate **[eng: layout]**.
    - **Simple actions `+0x52c[3]` [bin]:** setter `0x490d50(type, slot, titbit)` (clears the sequence through vfunc `+0x170(0, 0, slot, -1)`); `0x490da0(param, slot, titbit, target, 1)` also sets `+0x544` target, `+0x550` param. Type 1 = crouch (`FUN_0046b9e0`: current action vfunc `+0x20`, or element 0x4d), type 2 = get up (`FUN_0046bab0`: vfunc `+0x1c`, or element 0x4e) — both from msg 0x25 (`0x4d21b0`, flag `[+8]` = crouch) for every selected PC, then msg 6. Crouching stores type 1 even with a body (`0x4d221b..0x4d224f`). At execution, 0x4d requests outer mask 1 (`0x46b01e`), so carrying (posture 11) forces drop 0x66 before crouching (`0x496327`). Type 3 = a click on a character while planning (`0x4ccad0` / `0x4cd600`, hit-test mode 0x10), replayed at launch through the character's click vfunc `+0x20(pos, 1)` (param 8: tried with 1 first); refused → msg 2, slot kept. Launch `0x4904c0` runs types 1–3 at once without the sequence check, then clears `+0x52c/+0x544/+0x550`. Engine: `QuickCommand::simple_type` (`Crouch` = 1 / 2, `Context` = 3); the engine still replays them through the per-hero queue **[eng]**. No save change (icons and markers are derived from the stored commands).
- A hit stops the NPC and locks AI until recovery. Heroes scale KO by current health before applying damage (period 64).

### Combat distances and noise

| quantity | value | source |
|---|---|---|
| punch reach (approach / exec) | ground length of the anim point, Robin about 35, Little John 32 (`Scene::action_reach`, also tie, search, heal, strangle) / 40 ground px | `.rhs` anim 123 key-frame offset (`FUN_004e0550`) [bin + data] / `40² = 1600` (`FUN_0047ac90` `0x47aeb6`) [bin] |
| lift / wake approach | facing-specific animation point | `0x483726` / `0x4835d8` [bin] |
| bow range | 400 (Robin / Archer / Crossbowman), 250 (Marian / MerryManA / MerryManBow) | `profile.cpf` section 2 `FUN_004500a0` (`y_stretch = 1.33`, downhill `tan(0.3)` in `FUN_0047b8a0`) [bin + data] |
| arrow flight & arc | direct: `1 + floor(d * 0.003)` steps (`4` ticks `<333.33`, `12` ticks `333..666`), `h = 0.001`; arc: `h = max(1, 0.1*d)`, `g = 0.9`, `2n+1` segs × 4 ticks | `FUN_0047bb60` (`0x47bd02` / `0x47bd5d`) + `FUN_004b4260` + `0x4b52b2` [bin] |
| arrow hit radius | 15 px | `FUN_004b7b30` (`0x4b7e25`, `[0x6774e4] = 15.0f`) [bin] |
| arrow aim | leads target; `FUN_004500c0` hit roll, miss scatter `(rand()%5−2)·(1−0.01·archery)` per velocity axis | `0x47be4e..0x47bf48` [bin]; `Scene::arrow_scatter` |
| strike slack | 0 px | `FUN_00481ef0` (`0x482033..0x482072`) checks exact `[reach_min, reach_max]` [bin] |
| noise radius: hit cry | 70 | `FUN_0048cc20` type 7 (`vfunc +0x164` = `0x48ec70` at `0x48ed82`), called by every NPC hit reaction (`0x47490e`, `0x474aee`, `0x474de7`, `0x483dbb`) [bin]; engine `NoiseKind::Cry` from `on_npc_hit` / `knock_flat`. The punch itself posts no noise (`NoiseKind::Punch` only carries the SFX, type none) |
| noise radius: bowstring | — | [bin] No `0x48cca0` call. [eng] Legacy save tag only. See [hearing](ai.md#hearing). |
| noise radius: arrow impact | 50 | `FUN_0048cc20` type 2 (`0x4b82c7`, projectile type 5) [bin] |
| noise radius: body drop | 70 | `FUN_0048cc20` type 1 (net `0x4b0a75`) / type 7 (cry) [bin] |
| noise radius: PC sword action | 200 | Orders 59..79 at `0x47f364` → `0x47f101` use continuous PC noise. A hit can also produce a separate cry [bin]. |

  - Tied bodies never wake.
  - Carried bodies wake only after being put down.
- Controls in the viewer (`main.rs`):
  - C / S crouch and get up.
  - G / H / J arm slot 1..3. The bow (item 1) and the strong punch (item 3) are implemented. The first selected hero
    with something in that slot arms it (`Scene::armed_hero`), so Robin's bow works with Little John also selected; the
    same key again puts it away. The next left **or right** click on a character carries it out; a click anywhere else
    disarms (a right click then does its usual move).
  - **Bow range at `BOOM` targets [bin]** (`FUN_0047b760`, called by the bow click `0x4df070` before posting
    element 0x23): for a non-human target (`type & 7 != 4`) the range check `FUN_0047b8a0(pos, &arc, flag)` gets
    `flag` = the SPOK forest byte `[level+0x4aa8]`; `flag` doubles the profile range (`fVar7 + fVar7`, also on
    the downhill branch) and skips the line-of-sight test `FUN_004eff80`. Humans always use `flag = 0`. So in
    forest levels (Debut / Croisement*) Robin shoots cages / nets / bullseyes from 800 px, in town from 400.
    Engine: `Scene::shoot_range_at` at order and launch. Forest shots ignore obstacles. Town shots can hit walls.
  - **Range metric and out-of-range clicks at `BOOM` targets [bin]**: `FUN_0047b8a0` builds the vector
    shooter → target point (`[target+0x50]+0x10`) as `(dx, dy · [0x677b68])` with `[0x677b68] = 1.33` (the
    throw factor, not `1 / ISO_Y = 1.743`), squares it (`FUN_005fc6d0(1.0)` = `x² + y²`) and is in range while
    `|v|² < range²`; downhill (`shooter z > target z`) the range grows by `tan(0.3) · Δz` before doubling
    (`[0x677b60] = 0.3`). Out of range returns 2. The bow cursor `FUN_004dd410` (case 1) then shows `CUR 0x113`
    (pixel-identical to the red target `0x35`) and the bow click `FUN_004df070` posts **nothing** (element
    0x23 only when `FUN_0047b760` returns 0): no walk into range. Plan mode (`param_2 != 0`) stores the shot
    without the range test.

    Element 0x23 checks the range itself [bin]: the accept (`0x472a87`, a refusal queues nothing) and the first tick of the draw
    (`0x475f7e`, vfunc `+0x108`, a refusal ends the order), so a QuickAction shot gone out of range ends silently. [eng] Playback, cursor and launch reject distant BOOM targets. For humans the engine walks into range by choice, though `FUN_004df070` refuses the shot.

  - A shot at a character out of range walks into range first (`approach` with reach 0.9 × bow range) **[eng]**;
    a `BOOM` target out of range is refused (R43, see above). The ranged approach tries
    other stand-off points around the target (0.6 / 0.85 × reach, turned up to ±1.6 rad) before the target itself,
    so enemies on wall walks can be shot from the ground. Coming into range on a climb or jump that cannot stop
    midway waits for its end instead of cancelling, and a target that moves off the known paths keeps the current
    walk instead of cancelling it.
    Since R43 the walk-up decision uses the bow metric too (`!Scene::target_in_bow_range`, `bow_dist` with
    `dy · 1.33`, was `ground_dist > range` with `dy / ISO_Y`), in `order_action(Shoot)` and the `Effect::Shoot`
    re-check, reach `Scene::shoot_walk_reach` = 0.9 × `shoot_range_at`; as `bow_dist ≤ ground_dist` the stop is
    in bow range on level ground (a height difference is taken off the reach). A shot at a character slightly above / below now fires from where the hero stands instead
    of a short walk **[eng]**.
  - **Walk-to-range indication [eng]**: with the bow armed (Robin, Marian, Merry Men A — every `Order::Shoot`
    user; the apple and catapult are refused out of range, `in_throw_range`, and never walk; no other ranged item
    walks), the cursor over a character out of bow range is `CursorKind::TargetWalk`: the green target `CUR 0x34`
    with the walk sandal `CUR 0x3a` drawn at 0.75 scale over its lower-left corner (`CursorKind::badge`,
    `UiTextures::draw_cursor_badge`; composite of existing art, no new files). In range: the plain green `Target`;
    `BOOM` targets keep Game.exe's red `TargetRed` out of range. While hovering, `main.rs::draw_shoot_walk_preview`
    draws, from `game::shoot_walk_preview` → `Scene::shoot_walk_stop`: the shooter's bow range on the target's floor as a dashed
    (2 px) amber ellipse (`Scene::bow_circle`: y radius = range / 1.33, the `bow_dist` metric; from a wall 160 px high
    its middle lies 160 px down the screen, and the range grows by 0.31 px per px of height, `0x47b8a0`), a dashed amber
    line (dark shadow) from the feet to the estimated stop, a ring at the stop (`Camera::marker_scale`, 2 px when
    zoomed out) and a thin green line from the stop to the target. The stop is the straight-line estimate at
    `shoot_walk_reach` from the target; the real walk follows the nav path (and may pick a stand-off point around
    the target). QuickAction planning shares the cursor (same `context_cursor`) but draws no preview, since the
    planned shot starts wherever the earlier planned steps end.

  - Right click on a standing enemy = punch. On a body = pick it up; with Shift = tie it up. On the ground while
    carrying = put the body down. Otherwise = stop.
  - The pathfinder-graph toggle moved to Shift+G.
  - [bin] HUD `+0xa2` indexes the cursor table `0x4ddf50` (`0x4dd453..0x4dd52a`), mode 0 calls `0x4cc100`. See Armed item cursor below.

## 5. Details

- The plain cursor (`0x48af40` case 3) offers the tie-up neither on riders nor on bosses in full armour, nor when
  `FUN_0048efa0` holds (a man of the player's side in a forest level: side `+0x130` = 0, `[level+0x4aa8]`, no rider) [bin], although the click function `0x48be40` would accept them; the engine refuses them too.
- A pickup of a net broken off between its start and the end (`FUN_00479970`, `0x48d799`, `0x49d4b5`) is completed at once
  [bin]; `FUN_00479970` is slot `+0x4c` of every human, and an abort (`0x585320`, status 6) runs down the chain, so a comrade broken off
  while tugging (elements 0x55 before 0x54, `0x427ac6`) has the net off as well [bin] (`break_off_acts`). By the same chain a PC called off on the walk
  to a net would have it from afar; the engine does not copy that [eng].
- Script and combat locks are independent. Recovery releases only the combat lock.
- A spent arrow (`FUN_004a6b80`, flag `+0x161`) **[bin]** flies on along a new trajectory with arc gravity (`+0x160 = 0`,
  -7.21) and hits nothing more: turned aside by a man, back at 30 x 10 px a half step; from a shield (`FUN_004a6a70`),
  aside (heading + 4) at 30 x 30, 20 down. It turns by -2/16 a frame with random pitch frames 3-5 (`0x4a6d0a`).
- An arrow at rest is drawn once more, then taken off the map (`0x4a6cc0..0x4a6cf7`): none stay stuck. Only an arrow that comes
  down makes the landing noise (vfunc `+0x80` = `0x4b8230`), not one that hits a man, target or shield [bin].
- Arrows have no impact sound: `0x4a6ff0` gives 0x1fe only with `+0x166` set and `+0x161` clear, and every writer sets both [bin].
- No leg-up timing is a constant any more: each phase lasts as long as its `.rhs` group. Still a choice: what a rider does when the path has a door (`legup.rs`).

## 6. Sword fighting

### Fighting profiles = `profile.cpf` section 1 [bin + data]
- 27 records of 348 bytes, serialized field by field by `FUN_00568e00` (RHProfileManager, list at manager `+0x34`).
  A character's sword object (`+0x25c`, class `RHSword`, vtable 0x679e48) points at one; it is serialized as an
  index (`FUN_0056d190`).
- Who uses which:
  - PCs: profile u32 `+0x40` (Robin 1, RobinTown 2, Little John 3, Will 4, Tuck 5, Marian 6, Stuteley 7, merry
    men 8–10).
  - Soldier types: the u32 at byte 36 after their three strings (halberd 12, archer 13, lancer 14, sword 15,
    officer 16, knight 17, rider 18, VIPs 19, crossbow 20, "Mechant" variants 21–27).
  - **The number is 1-based [bin]**. `FUN_0048fa30` (PC set-up) calls
    `FUN_0047ab00(pc+0x40 − 1, pc+0x44 − 1)`; `FUN_004a1e90` (soldier set-up) calls
    `FUN_0047ab00(type+0x48 − 1, type+0x4c − 1)`. `FUN_0047ab00` builds the sword with `FUN_005c1b20(n)`, which takes
    element `n` of the manager's `+0x34` vector. The second argument is the ranged profile at `+0x258`
    (`FUN_00450040`); it is skipped when it is −1, so 0 = none (Robin's bow 1 → record 0, Little John 0 → none).
  - So Robin → record 0 (KO-heavy: KO 20..100, damage on slots 2 and 5..8), RobinTown → 1 (damage only), Little
    John → 2, Will → 3 (type-6 sweeps). For soldiers: halberd 12 → 11, sword 15 → 14, bosses 19 → 18, and so on.
    The Mechant crossbowman's 27 → 26, the last record [bin + data].
  - The all-zero records 12 / 19 / 21 / 26 belong to the archer (13), crossbowman (20), trainer (13) and Mechant
    archer / crossbowman (22 / 27). These ranged troops have no melee damage [data].
  - Before this fix the engine read the number as 0-based. Every character got the next record, so 370 of 1,670
    melee guards (all `Guard A0x`, `Soldier B05`, the bosses) landed on a zero record and could not hurt anyone.
    With the fix, 5 remain, all in data: four `Archer05` actors the AI treats as melee, and one officer whose actor
    has no matched sword.
- Record layout (memory offsets):

| offset | field | read by |
|---|---|---|
| +0x00, +0x04 | default reach window (25, 70 typical) | `FUN_005c1e80` / `FUN_005c1ea0` for slot ≥ 10 |
| +0x02 | 50 typical: distance at which the walk to an opponent ends [bin] | `0x4a4fbe` |
| +0x06 | 150 typical: farthest distance to engage an opponent [bin] | `FUN_0047c600` |
| +0x08 | parry % against an attacker 20+ higher | `FUN_005c1b70` |
| +0x0a / +0x10 / +0x0e / +0x0c | parry % by relative-direction sector 0,1,15 / 2..5 / 6..10 / 11..14 | `FUN_005c1b70` |
| +0x12 | KO resistance % | `FUN_0047e7d0` |
| +0x14 | catapult stone dodge % (`rand() % 100 < +0x14` → `EVENT-APPLE`; 100 for `SDKN` foot knights & `SDRD` riders, 10 for halberdiers/lancers/officers/bosses, 0 for swordsmen/archers/crossbowmen) [bin + data] | `0x4baa30` (`0x4baa86`) |
| +0x16 (u8) | unknown | |
| +0x17 (u8) | bears a shield (1 on the four records that have one) [bin + data] | `FUN_00447070` |
| +0x18, +0x1a | height and width of a raised shield | `0x4a5a50` |
| +0x1c + 0x20·i | strike i (10): see below | |

- Strike i (memory): `+0x1c` i32 (2 in every record, so without effect), `+0x20` i32 type (`FUN_005c1d50`), `+0x24` i32 side
  (`FUN_005c1d70`), `+0x28` u16 KO (`FUN_005c1db0`), `+0x2a` u16 damage (`FUN_005c1dd0`), `+0x2c`/`+0x2e` u16 reach
  min/max, `+0x30` u16 arc in degrees (`FUN_005c1ed0`), `+0x32` degrees past the facing (type 1, `FUN_005c1f10`),
  `+0x34` degrees a tick (`FUN_005c1f50`), `+0x36` width of a thrust (`FUN_005c1f90`), `+0x38` never read, `+0x3a` fatigue (`FUN_005c1fb0`) [bin].
  - The file order per strike is: i32 ?, ko, damage, min, max, type, side, arc, then the 5 × u16.
- Examples (record index = profile number − 1):
  - Robin (1 → record 0): KO 20/30/100/50/50/60/60/60/60, damage only on slot 2 (100) and slots 5–8 (20–30).
  - RobinTown (2 → record 1): damage 20/50/100/40/40/40/40/30/30, no KO.
  - Halberd guard A (12 → record 11): damage 5–20, slot 9 KO 20, parry 10 %.
  - Sword soldier (15 → record 14): damage 5–20, parry 10/10/70/10.
  - Officer (16 → record 15): damage 5–50, KO 20 on slots 5–8, parry 30 % front and back, KO resistance 10.
  - Bosses Guisbourne / Longchamp / Scatlock / sheriff (19 → record 18): damage 5–20, parry 25 %, KO resistance 50.

### Strikes [bin]
- Actions 67..75 → strike slots 0, 1, 4, 3, 8, 7, 6, 5, 2 (`FUN_004820e0`, case 0xd of `FUN_00475bd0`).
  - Dispatch by strike type: 0 `FUN_00481ef0`, 1 `FUN_004801d0`, 2 `FUN_004808f0`, 3..6 `FUN_00480e90`.
  - Distance is the plain 3D length attacker → victim (`0x482003..0x48202f`, no iso stretch), window `[+0x2c, +0x2e]`.
  - Victims (`FUN_00483070`): any active human but himself, not KO'd / dead / netted / posture 0x16, no full armour unless the
    attacker is Robin or no PC, free line between the arrow aim points. **No side test: friends and civilians are hit too.**
  - Type 0 hits only the opponent. Type 2: along the facing inside the window, aside ≤ `+0x36`/2, |dz| ≤ 40, all at once.
  - Swept types take the raw direction to the victim, nearest of 16 (`0x5fcc50(1.0)`), and a cursor that starts at the facing and
    turns `+0x34` degrees per tick (side 1 = down, else up). Whoever lies between the start (`+0x30` degrees back) and
    the cursor is hit on that tick. End: type 1 `+0x32` degrees on; 3 / 5 half a turn from the start; 4 / 6 a full turn.
  - Types 3 / 4 (`0x481050`) hold the key frame and turn the sprite with the cursor, then finish the anim facing the
    last direction. Types 5 / 6 move the cursor on the key tick only, so they reach one step past the facing.
  - An unfinished sweep ends with the anim.
  - Chooser `FUN_00485590` / `FUN_00482fd0`: the same geometry with the current facing. A victim on his own side rules
    the slot out unless he is a drunk soldier. Value `FUN_00482240`: damage after parry + KO after resistance, but the KO part
    is replaced by the damage part when that is > 0 (`0x482355`); 30 more per victim.
  - Engine: `actions/swing.rs`. Types 0 and 2 hit on the key tick; the swept ones only set up the arc then and hit (3 / 4: turn)
    from the next tick on (`0x480506`, `0x47f723`, `0x47fdfd`) [bin]. [eng] Blows the
    engine picks for a hero (auto-continue, auto-counter) spare friends and bystanders; a gesture does not.
- Actions 59..66 are the **low strikes and ducks** [bin].
  - They are dispatched through the byte table at 0x47881c (index = order id − 0x28): 59, 60, 63, 64 → case 0xb;
    61, 62, 65, 66 → case 0xc; 67..75 → case 0xd.
  - Case 0xb (low strike): at the key frame, if the target's posture `+0x144` is 7..11, it posts element 0x27 with
    strike 0xc (60, 64) or 0xd (59, 63).
  - Case 0xc (duck): no blow; the mover only faces the opponent.
  - Both end with `FUN_0046bcf0(1)`: **posture 1, standing**. `FUN_0046bcf0(posture)` takes one argument (vfunc
    `+0x44(posture)` then `+0x144 = posture`); the "7" Ghidra shows as a second argument is a stale stack value.

  - They are requested by **elements** in `FUN_00472070` (the higher id when the mover's z is ≥ the target's
    z + 20) [bin]:

| element | order | kind |
|---|---|---|
| 0x37 | 60 / 64 | low strike 0xc |
| 0x38 | 59 / 63 | low strike 0xd |
| 0x39 | 62 / 66 | duck |
| 0x3a | 61 / 65 | duck |

  - **Elements 0x3b..0x43 are the normal strikes**: element `0x3b + slot` queues the strike order of that slot
    (0x3b → 67, 0x3c → 68, 0x3d → 75, 0x3e → 70, 0x3f → 69, 0x40 → 74, 0x41 → 73, 0x42 → 72, 0x43 → 71), with
    `+0x30` = the element's source (the opponent) [bin].
  - **Strike chooser `FUN_00485240(reply)`** returns one of these element types 0x3b..0x43, i.e. a **normal
    strike slot 0..8** [bin]:
    - with `reply` = 0, it gives up when `rand()%100 ≥ max(skill +0x124, 50)`;
    - it reads the opponent's current order (`FUN_004820e0` → slot) and the remaining ticks of its animation
      (`FUN_005b8420`); a slot qualifies only if its strike animation (`FUN_005b84b0`) + 2 ticks is shorter, i.e. a
      counter that lands first (any slot qualifies when the opponent is not striking);
    - it gates each slot by skill (vfunc +0x124) against the min table 0x6779b0 (0, 40, 95, 20, 20, 70, 70, 80, 80)
      and, for 0..6, drunkenness ≤ the cap at `0x6779bc` (80, 50, 0, 20, 20, 0, 0). Vfunc `+0x158`
      (`0x4701a0`) reads the class byte `+0x4c0`. Any drunkenness bypasses skill for 7/8 (`0x485365..0x4853d8`) [bin].
    - `0x485590` sums positive parry-weighted damage + KO (`0x482240`) plus 30 per effective hit on
      `0x482fd0`'s victim list. A friend vetoes the strike except for a drunk soldier (`0x485615..0x485717`).
      Slots 0..4 require one effective hit, 5..8 at least two, even when drunk (`0x4854c6..0x4854df`).
    - [bin] After the initial roll, decay all nine `+0x240` counters by 10, floor 0 (`0x485332`). Score =
      sum − counter × **3.0** (`0x485496..0x4854b2`, float `0x677480`), except drunk 7/8 use sum + 500.
      Only a strict improvement over the best (initially 0) wins. Add 50 to that counter (`0x485511`).
    - with `reply` = 1 and no slot, it returns 0x34 (element 52) when the opponent's blow is still long enough.
    - It never looks at the opponent's posture.
  - Callers [bin]:
    - AI event 0x19 (an opponent's sword strike), in substates 0xa0/0xa1/0xac/0xad of `FUN_0042c9c0`, calls
      `FUN_00442190` → `FUN_00485240(1)`, sets substate 0xa1 = `SUBSTATE-ATTACKING-SWORDFIGHT-SPECIAL-STRIKE` and
      posts the element (0xa2 = `SUBSTATE-ATTACKING-SWORDFIGHT-PARADE` for 52: jump table entry `0x41e79b` loads string `0x6a8858` [bin]). The name comes from jump table
      0x41f148 in `FUN_0041c130`, index = substate − 1 [bin].
    - The soldier's swordfight decision `FUN_0043db20` (called from `FUN_00424d50`) ends: if the opponent's
      posture `+0x144` is 7..11 and its current order is not a hit reaction (102, 104..110), `FUN_00485240(0)`,
      substate 0xa1, element posted at priority 2.
    - The sword-stance tick `FUN_0047dc00` (case 10 of `FUN_00475bd0` = order 54), see below.
  - `FUN_0044d400` remembers the last three special moves met: 1 always, the 2nd and 3rd only with skill ≥ 50 / 80.
  - After the blow, fatigue `+0x1cc -= vfunc300()/10`.
- Element 0x27 (`FUN_00586270`): `+0x64` attacker, `+0x70` attacker's sword, `+0x74` strike slot.

### Attack turn in the sword stance, `FUN_0047dc00` [bin]
- Runs every tick of order 54 (case 10 of `FUN_00475bd0`) unless vfunc +0x150 or `FUN_0047d560` (a pending duck
  `+0x28c` = 0xc / 0xd / 0xe → element 0x39 / 0x3a / 0x35) acts first.
- No opponent → element 0x33. Opponent on another layer more than 40 z away, or beyond twice the reach `+4`, or not
  in line of sight → both drop the fight (`FUN_0047d270`, `FUN_0047cd40`).
- `+0x1cc` (stamina-like) ≥ 100 → element 0x44.
- Turn taking: if the opponent is not fighting this fighter back, 90 % of ticks do nothing. Otherwise, without the
  turn flag `+0x288` the fighter only moves (`FUN_0047e1e0`, spacing); with it, unless `+0x289`, a roll
  `rand()%100 ≤ +0x28a` or the opponent being out of reach (`FUN_0047f420`) hands the turn over (`+0x288` cleared
  here, set with `+0x289` on the opponent).
- Out of reach (`+4`) → `FUN_0047e1e0` (step in).
- A soldier (`type & 0xf == 0xc`) not in the list at `DAT_006c0a88+0x49fc` posts the `FUN_00485240(0)` strike.
- Then, unless `FUN_0047ec10` chooses a step (element 0x14), it posts **0x38 or 0x37 (50/50): a low strike 59 or
  60** at the opponent and remembers the duck (`FUN_0047d520`: 0xd → 0x3a, 0xc → 0x39) for the next tick.
- The target's posture does not change any of these choices.
- **Steps** (`FUN_0047e1e0`, orders 55..58 forward / back / left / right): nearer than `dist[0]` he steps back, beyond his reach forward,
  both with the face to the enemy; a walk with AI flag `0x800` moves the same way (`FUN_0047c130`).
- **Engine**: `actions/stance.rs` (`Scene::step_stances`, `Stance` per fighter: turn, sure, duck, the act under way), for everybody in a
  sword fight, heroes too. The low strike at a standing man does nothing: he ducks (61 / 62, 65 / 66 from 20 px higher) and the
  blades clash (`ActionEvent::Clash`). A blow, an order, a parry or a hit ends it at once.
- **No room** (`0x47e660..0x47e712`): when the way back is blocked he steps to the nearest free spot (the push-out search of `legup::PushOut`);
  two on the same spot part in a random direction. Across a low jump each keeps to his own end line ([ai](ai.md)).
- **Giving ground** (`FUN_0047ec10`, `0x47ee82..0x47ef0c`) **[bin]**: a hero the player has not selected takes one step back instead
  of a low strike when `rand()%100 * against > with * 100`: `against` is the skill of each man before him and in reach plus 1
  for each farther off, `with` the skill of all who fight his first opponent. With the way back blocked he strikes. Only
  unselected heroes keep their distance either (`0x47e221..0x47e252`). Engine: `Scene::gives_ground`, `Actions::selected`.

### Crouched victims [bin]
- The crouch order 13 (`FUN_00464b20` case 0xd) sets posture 10 (`+0x144`, and sprite `+0x8c` through vfunc
  `+0x44` = `FUN_00485e90` → `FUN_00462940` → `FUN_00462970`, which also keeps the previous posture at sprite
  `+0x90`). The PC dispatcher 0x496510 handles only orders ≥ 14, so crouching has **no combat check** in the order
  code. The crouch command `FUN_004d21b0` → `FUN_0046b9e0` and the validators
  of orders 0x51 / 0x52 have no test for a fight, so nothing found refuses it [bin]; what the running element
  does with it is only a change of gait: vfunc `+0x98` (`0x46e2e0`) picks a walk's start, gait and stop anims anew for the mode and
  posture [bin].
- `FUN_0047e7d0` on posture 10: strikes 0xc / 0xd → code 0, others → code 4; nothing is dealt. The blow reaction
  vfunc `+0xb8` (PC `0x474d60`) returns at once for code 4 at posture 10 / 11.
- **But case 0x27 of `FUN_00472070` calls vfunc `+0xb4` before it looks at the code**, for strike types 2, 4, 6 or
  slot 9. For a PC, `+0xb4` (vtable `0x677dfc+0xb4`) = `FUN_0049e850`: sprite posture 0xb → `FUN_0049bb20(0xc,
  1)`, posture 0xe..0x10 → `FUN_0049e8f0` (fall 0x2c first, or 0x12d for the rider, and element 0x2d to the partner; see leg-up), any other → `FUN_00483d90`, the knock-down [bin]. Civilian `0x677824+0xb4` also holds `FUN_00483d90`.
  - sprite posture 10 (also 0x14, 0x16) → pseudo-order **318** (case 0x48) → `FUN_00484050(…, 46)`: anim **46**,
    pushed back along the blow; it ends in posture 3 (lying), or 13 if dead.
  - **No get-up is queued for this case** [bin]: the partner order is 0x11b = 283, queued only
    with code & 2 (and never for a crouched victim, who takes no KO points), and order 283 is a no-op: the PC
    dispatcher's byte table `0x49af1a` maps it to its default case 0x43 (→ `FUN_00475bd0`), whose table
    `0x47881c` (index order − 0x28) maps it to its default 0x4c. The hero lies (posture 3) until the next order.
  - **Standing** (sprite posture 1, 6, 8, 0xb, 0xe, 0xf, 0x13, 0x15, 0x17, 0x18 with `+0x144` 0..3, 0xc..0xe,
    0x10, 0x11) → 315 = anim **44**, then **get-up 49 only when the victim is not dead (`+0x48`), its KO flag
    `+0x1ce` is clear and the code has bit 2** (KO points landed: `FUN_0047e7d0` returns bit 1 for health
    damage, bit 2 for KO points). Otherwise nothing is queued: a knocked-out victim keeps its KO lie (the
    meter rule gets it up), and a victim that took no KO points (both rolls failed, or a 0-KO sweep) lies until
    its next order [bin]. Bow stance → 316 = 114 (+117); posture 7..11, 0xf → 317 = 107 (+110, then 103 when the
    KO meter `+0x1c8` > 40). Dead (`+0xf4` and `+0x48`) → order 41. Other sprite postures (lying…) → nothing,
    the posture is only re-set (0xc dead, 3 with the KO flag); 4 / 5 → `FUN_004752d0`.
  - **NPC victims too** [bin]: `+0xb4` is `FUN_00483d90` itself in the soldier (`0x677ff4+0xb4`, at `0x6780a8`),
    generic-human (`0x677bf8+0xb4`) and human-base (`0x6779d0+0xb4`) vtables. None uses `FUN_00474890` here. Its callers remain unchecked.

- Once lying (posture 3) the hero is hit normally (code ≠ 4), and `FUN_00474d60` plays no blow reaction for a
  lying sprite.
- Every melee soldier profile has type 4 sweeps in slots 7 / 8 (anims 72 / 71; type 6 for riders, record 17 / 1-based 18, and Will, record 3; bosses, record 18 / 1-based 19, have type 4),
  and knights (records 16 / 25, 1-based 17 / 26) a type 2 thrust in slot 0 [data]. Since the chooser ignores the crouch, **a guard fighting a
  crouched hero eventually sweeps him flat and then hurts him**. That is what prevents melee immunity [bin + data].

### Resolution by the victim, `FUN_0047e7d0` (case 0x27 of `FUN_00472070`) [bin]
1. Victim posture 0xb → code 4 (nothing). Posture 10 (crouched): strikes 0xc / 0xd connect but return **code 0
   before any roll: no damage, no KO** (0x47e959 → 0x47e987). Every other strike → 4. In case 0x27 of
   `FUN_00472070`, code 0 only plays the clash sound `FUN_005a8220` (posture 10), and `FUN_005c1d50` gives type 0
   for slots ≥ 10, so there is no vfunc +0xb4 effect either [bin].
   The blow itself never hurts a crouched hero, but a type 2/4/6 strike knocks him flat first (vfunc `+0xb4`, see
   "Crouched victims"). Low strikes deal their 1 damage only to a target in posture 7–9 (9 = falling during a
   knock-down, `FUN_00484050`) [bin].
2. Victim without a sword (`[esi+0x25c] == NULL`, `0x47e806..0x47e80e → 0x47e947`) → returns code `3` directly **[bin]**; the engine applies damage and KO directly.
3. Parry `FUN_005c1b70(victim, attacker, side)`:
   - attacker ≥ 20 higher → `+0x08`;
   - else the direction between the two positions (`FUN_005fcc50`), ±4 for a swing from the left/right, minus the
     victim's facing picks `+0x0a/+0x10/+0x0e/+0x0c`.
   - **Health damage only if parry < `rand()%99+1`** → vfunc `+0xbc(damage, attacker)`.
4. Damage `FUN_005c1dd0` (`0x5c1dd7..0x5c1e11`): `strike.damage × (1 + 0.01 × vfunc+0x124())` only for regular
   soldiers (`type & 0x1f == 0x14` with profile tier `[+0x58] == 0`: Guard A/B, Soldier A; officers = 1, knights/bosses/merrymen = 2);
   PCs, officers and knights use `1.0`; `1` for `0xc`/`0xd` [bin]. PC type is `0x0c`, soldier `0x14`.
5. **KO points only if `+0x12` < a second roll** → vfunc `+0xd8(ko, attacker)`.
6. Afterwards, in case 0x27 of `FUN_00472070`:
   - strike types 2/4/6 or slot 9 call vfunc `+0xb4` (PC: `FUN_00483d90`, knock-down) whatever the code; other
     strikes with a non-zero code call `+0xb8` (PC: `FUN_00474d60`, blow reaction) [bin];
   - with `rand()%100 < attacker+0x124 × 0.2` a PC attacker posts element 0x46.

### Engine (`actions/sword.rs`, `actions/mod.rs`)

- Low strikes: `LOW_STRIKE_ANIMS` maps 59/63 → 0xd and 60/64 → 0xc, and `anim_of_strike(0xd / 0xc)` = 59 / 60.
  - `Scene::strike` posts a low strike only at a crouched target (case-0xb posture gate) [bin].
  - `sword::resolve` returns `low_blocked` (code 0, nothing dealt) for such a target [bin].
  - `Scene::strikes_against(i, target)` offers the usable strikes, plus the low strikes against a crouched target
    (the chooser ignores the crouch; each stance turn adds a low strike) [bin]. `Ai::pick_strike` applies the gates and scores above [bin].
  - `sword::knocks_down(profile, slot)` (types 2/4/6, slot 9) [bin]. In `Scene::strike`:
    - on a crouched hero: `Scene::knock_flat(…, get_up = false)` without the blow: the hero leaves the crouch
      (`Crouched { crouched: false }` event), plays 46 (44 if missing) and **lies** [bin];
    - on any standing hero or NPC, after the blow's damage / KO (`on_hit`) and unless it is now down:
      `knock_flat(…, get_up = ko > 0)`: anim 44, then 49 when KO points landed [bin], else a hero lies [bin];
    - [bin] `0x46470b..0x46471d` copies sprite posture `+0x8c` and stance `+0x144` to element `+0x3c/+0x40`.
      `0x46478e` → `0x46b210` checks the new element's masks. For a lying actor (3), outer mask bit 1
      without 0x800 forces element 0x47 and sets the pending posture to 1 (`0x46b359`). Walk and run qualify
      (`0x46af11`, `0x46af29`). Under `0x473f21` the stance selects 117 for 4..6, 110 for 7..11 or 15,
      otherwise 49 (`0x473fa4`), including ordinary falls 44 and 46. This applies to NPCs and heroes.
    - [eng] `start_steps` prepends recovery. `Hero::resume` keeps a walk through the fall and rise.
      The viewer also accepts stand as a shortcut (0x4e itself asks for mask 2, `0x46b036`).
      NPCs recover automatically and stay AI-locked through the rise even without KO points.
    - `Scene::hero_floored` (falling, lying or getting up) and `Scene::hero_lying` (waiting for an order);
      blows on a floored hero play no hit animation (`FUN_00474d60` on a lying sprite) [bin]. The floor state
      (`Hero::flat`, `get_up`, `rising`, `resume`) is saved (save version 4).
    - **A blow pauses a walk, it does not cancel it** [bin]. Element arbitration `FUN_004646e0`
      (called for each new element) compares the current element (`+0x130`) with the new one through
      `FUN_0046ad00(current, new)` on their classes `+0x5c` (`FUN_00471f20` / `FUN_0046abd0` via the PC
      vfunc `+0x94` = `0x494850`): damage elements 0x26..0x2c and 0x44 are class **5**; moves (0x1a, 0x14
      without flag 2, …) class **8**. Current 8 / new 5 → **code 2**: the new element becomes current and the
      old one is chained after it (`FUN_005857c0` with `ecx` = old at 0x464845; its orders are dropped and its
      status set to 4), so the move element is re-run after the hit / knock-down. Code 3 (e.g. new class 2
      or 3 on a class-8 move) would abort the old element with status 6. `FUN_005d51b0` always returns 1.
      The engine keeps the rest of the path in `Hero::resume` on a hit reaction 40 (`on_hero_hit`) and on a
      knock-down (`knock_flat`, then the get-up, then the walk); a new move order drops it
      (`Scene::drop_paused_walk`). [eng] Only standalone walks are saved this way. The engine cancels a busy action approach.
  - **Healing**: `Order::Heal`, armed by the slot holding item 16 (`ITEM_HEAL`; `slot_order` → G/H/J,
    `armed_hero`) [bin]. `can_order` needs item 16 with charges (`Hero::heal_charges`), anim 217 (238 on
    oneself), a living hero target, no carried body. The healer stands up if crouched, walks up to the length of
    her 217 group point (`0x4df6ca`; the 45 beside it is a marker icon) (not for herself) and plays 217 / 238 facing the target. Key frame (`Scene::heal`): health + 75 capped at
    100, KO meter 0 (a knocked-out target is woken through `wake_character`), one charge used, event
    `Healed { target, by, amount }` [bin]. Only heroes are healed **[bin]** (`0x4df588 → 0x4e04c0 → 0x4c7d80` at `0x4c7d9a` iterates only the PC vector `[engine+0x48fc]`). In the viewer the armed click on a hero (the healer included) fires it (`main.rs`), and
    [bin] `context_cursor` uses `Item(Heal, ok)`, CUR 0x69 / 0x6a (`0x4ddb50..0x4ddb86`, picker mode 10). The engine keeps the item at 0 charges and refuses ("no charges").
  - Crouching stays allowed during a fight (no check found in the order code) [bin].
- Heroes:
  - `Order::Sword` walks to 0.8 × the strike's reach and plays the strike.

  - `order_context` picks the sword for an alerted soldier, the punch for an unaware one.
  - Heroes use hit 40, death 41, KO 44 and get-up 49. Downed heroes cannot walk or act. See §2 for timing.

- NPC actions for the AI (a hit interrupts them; effects never fire on the start tick):
  - `npc_strike` (67..75);
  - `npc_shoot` (85, 87 unless the bow is up; 90 for an arc; 93 / 94 with the arrow; 87), `npc_raise_bow` (85, 87), `npc_stow_bow` (88, 86),
    waiting with the bow drawn: 89. A light hit (111) keeps it up (`0x431cc8`, `0x472a7c`, `0x475970`) [bin];
  - `npc_kneel(i, body, wake)`: with `wake`, sprites that have anim 189 play it, firing the wake at its key frame
    [bin]; others kneel 158 → 159 → 160 with the wake at 159 **[eng]** (the original only logs a missing anim,
    `0x5b87d3`; every soldier file has 189). The AI calls it only with `wake`: a dead body gets no animation [bin].
  - The wake (`NpcEffect::Wake`, hero `Effect::Revive`, shared `wake_character`) sets the target's KO meter to 0
    and unties it (not when carried; never for the dead), then emits `Awakened { target, by }`. The KO timer then
    plays the get-up (49) and emits `WokeUp`.
- Hero revive: `Order::Revive`.
  - `order_context` on a hero target (a knocked-out teammate) picks it.
  - It needs skill 24 and anim 189. `body_approach_reach` reads the facing-specific point above [bin].
    The hero approaches, stands if crouched and plays 189 facing the body. [eng] Missing group and net
    rescues use the fallback of 40. The shared path planner handles the walk after the projected range check.
  - In the viewer, a right click on a downed teammate orders the first other selected hero (`main.rs`).
  - [bin] `Revive` (CUR 0x5d, `0x483846`) for a revivable teammate. [eng] A rescue from a net keeps Interact. When revive is unavailable the viewer uses Cancel, while `0x48384a` also tries carry (CUR 0x5b/0x5c).

### Knockdown and automatic attacks
- Every knock-down blow (types 2 / 4 / 6, slot 9) floors, whatever came of it, a parried one or one on the raised guard too
  (`0x473311..0x47332e` before the code is looked at, `FUN_00483d90`), heroes and soldiers alike [bin]. Unhurt, a hero lies until the next order.
- Moves during a fall wait for recovery. Heroes retain FALL_KO/HIT_DEAD. GET_UP grants 35 ticks of knockdown immunity, cancelled by crouching.
- [eng] An idle, standing, empty-handed hero turns to parry a hostile melee attacker and counters with Sword or Punch within 120 px (`AUTO_COUNTER_RANGE`). Player orders cancel. The original has no such counter: a hero already in the sword stance strikes on his turn only when not selected (`0x47df57`, see "After a blow that missed").
- [data] `profile.cpf` §2 direct damage (`0x4502e0`, file `+0x26`): Robin 100, Marian/MerryManBow 75, Archer 10, Crossbowman 20. Soldier melee skill `+0x3e` (`0x4a1cc0`).
- Context attacks require hostile guards. Only the taker collects bonuses (see [world objects](world-objects.md) §6a).
- [eng] Auto-continue (an Options setting, no original counterpart) defaults on. Manual Sword/Punch keeps its type over counters. Repeat every 12 ticks (~0.48 s) after completion within 70 ground px. Stop on player input, target down or out of range, or any reaction beyond a light standing HIT.

### Recovery and mounted opponents
- NPC knock-down grace: after an NPC finishes its get-up (49), `knock_flat` cannot floor it again for
  `KNOCK_GRACE_TICKS` (35, the hero value; transient `Actions::npc_knock_grace`). This stops repeated
  knock-down strikes (auto-continue melee, staffs) from keeping a guard in a fall/get-up loop.
- `Scene::hero_melee_target(h)`: the NPC a hero is melee-locked onto (used by AI turn taking).
- Knight02 (Emb01, SDRD) uses sword profile 17: parry 50 on every side and KO resist 60, so most blows are
  parried. The data gives this, not an engine bug; whether the original lets riders be unhorsed is not
  traced.

### Melee fatigue (`+0x1cc`, element `0x44`, order `0x65`) and turn-taking (`+0x28a`) [bin + data]
- **Melee fatigue (`human +0x1cc`, u16, init `0` at `0x4716af`)** [bin]:
  - **Rise (`FUN_00475bd0` case `0xd`, `0x476f71..0x476f7d`)**: finishing a normal sword strike (slots `0..=8`, anims `67..=75`) adds `RHSword::fatigue_cost(slot)` (`FUN_005c1fb0`: reads `strike +0x3a` = `Strike::extra[4]` for `slot < 10`, else `1`). Shipped `profile.cpf` values [data]: heroes (records 0..10) `[5, 10, 50, 10, 10, 25, 25, 50, 50]`; soldiers (records 11..26) `[5, 10, 20, 10, 10, 15, 15, 20, 20]`.
  - **Endurance (`vfunc +0x12c`)** [bin + data]: PC `0x48f9d0` reads section 3 `u16 +0x3a` (Will 100, LittleJohn 70, Robin 50, Marian 30, Stuteley/MerryMen 20, Tuck 10); soldier `0x4a1cf0` reads section 4 `u16 +0x40` (Guard A00..04 = 10..50, Officer B00..04 = 60..100, Knight03 = 95, Longchamp = 100); generic human `0x470180` returns `0`.
  - **Decay**:
    - Low strikes (`FUN_00475bd0` case `0xb`, `0x476bb5..0x476c1f`) and ducks (case `0xc`, `0x476e7f..0x476eed`) subtract `endurance / 10` on completion.
    - Out-of-combat stationary tick (`FUN_00471b00`, `0x471b63..0x471bf2`): every 64 ticks (`((id & 0x1f) ^ tick) & 0x3f == 0`), when `[+0x268] == 0` and position is unchanged, subtracts `endurance / 10`.
  - **Exhaustion (`+0x1cc >= 100` → element `0x44` → order `0x65` / anim `101`, `FUN_00481d40`)** [bin]:
    - `FUN_0047dc00` (`0x47dd80`) posts element `0x44` when `+0x1cc >= 100`.
    - `FUN_00472070` case `0x44` (`0x473ede..0x473f1c`) queues order `0x65` (`101`), handled by `FUN_00475bd0` case 28 (`0x477683`) → `FUN_00481d40`. (Note: PC take-corpse element `0x65` at `0x494f71` queues order `0xb9` = `185`, not `101`.)
    - On entry (`0x481d48..0x481e30`): spawns titbit type 2 (`0x5c2ec0`), hands the melee turn over (`+0x288 = 0`, opponent `+0x288/+0x289 = 1`), and sends `EVENT-ADVERSARY-WEAK` (`0x38`) to opposing soldiers.
    - Each tick (`0x481e59..0x481ed6`): subtracts `5` (`FATIGUE_PANT_DECAY`, floored at `0`), holding the animation until `+0x1cc == 0`; on completion sends `EVENT-AFTER-COMBAT-INJURY` (`0x39`) to self (if soldier).
  - **Engine**: implemented in `actions/sword.rs` (`FATIGUE_LIMIT`, `FATIGUE_PANT_DECAY`, `FATIGUE_EXHAUSTED_ANIM`, `SwordProfile::fatigue_cost`) and `actions/mod.rs` (`Scene::melee_skill`, `endurance`, `melee_fatigue`, `is_exhausted`, `on_strike_finished`, `enter_exhausted`, `step_fatigue`) for both heroes and soldiers; `auto_continue_melee` pauses cleanly while panting and resumes once recovered.
- **PC melee skill (`vfunc +0x124 = 0x48f9b0`, section 3 `u16 +0x38`)** [bin + data]: LittleJohn 30, Robin/Will/Marian/MerryManB 20, Tuck/Stuteley/MerryManA/C 1. Parsed in `parse_profile_combat_extras` and used with soldier `+0x3e` in `sword::turn_handover_chance` (`FUN_0047ebc0`).
- **Cleanup**: removed obsolete `Scene::apply_bonus_item`, `Scene::try_refill_hero`, and `apply_bonus_item_refills_and_caps_with_party_fallback` (superseded by `actions/items.rs`).

### Exhaustion visuals and reaction, beggar thanks, NPC idle [bin + impl]
- **Exhaustion titbit** [bin + data]:
  - `FUN_00481d40` spawns titbit type 2 (`0x5c2ec0`). `FUN_005c3fc0` case 2 (`0x5c44d9`) selects sprite group 1,
    which `FUN_005c2570` fills from `DEFAULT.RES` `PICC 0x0d` (a 10-frame ring of small stars).
  - Engine: `render::exhausted_titbit_targets` (fighters in `Actions::exhausted` who are standing and visible)
    and `EXHAUSTED_TITBIT_PICC`. `render::HeadMarks` draws both titbit types, at the
    same head anchor as the KO stars. [bin] Both cases call `0x478e50` (`0x5c44ec` and `0x5c47de`),
    using the animation point (`0x478f5d`). [eng] The renderer shares its projected head position.
- **Opponent reaction**: `ActionEvent::Exhausted` plus `Stimuli::exhausted` → `EVENT-ADVERSARY-WEAK` (0x38) in
  the AI (`notes/ai.md`) [bin].
- **Save**: the melee fatigue, panting deadlines, knock grace and difficulty are now saved; they were cleared on
  load before [impl].
- **Beggar thanks** [bin + obs]:
  - `Scene::beggar_paid` (the scroll reveal, `FUN_00471090`) queues the beggar's orders `0x108..0x10a` (anims 264, 265,
    266, `0x471357..0x4713d5`) through `Scene::npc_beggar_thanks`; he does not turn [bin].
  - `FUN_00471090` reveals all hints first (`0x4710fe..0x471117`, calling `0x471060` + `0x549f50`) and then posts AI message `0x63`/`0x65` (playing `265`) (`0x47111e..0x471174`) **[bin]** — matching the engine's reveal-then-play-265 ordering.
- **NPC idle after a queued action** [eng]: `advance_npc` returns to anim 3 (standing), or to anim 0 when the
  sprite has no anim 3. The H12 beggars sit and have only anim 0.
- **Difficulty**: see `notes/ai.md` (`0x438710`) [bin].

### Combat reactions, constants and turn rate

**P2-6 — Posture-aware hit, KO, death and get-up reactions (`FUN_00475bd0` cases 0–7 & 29–44)** [bin + data]:
- `FUN_0046bcf0(sprite_posture, sub_posture)` sets both `sprite+0x8c` and `human+0x144`; `FUN_0046bd10` sets `human+0x144` only.
- Outer `sprite+0x8c == 10` (crouched, PCs only): light hit **42** (ends `(10, 0)`, staying crouched), killed **43**, KO/fall **46** (pseudo 318), get-up **49** (`FUN_00474d60` `0x474e8c`).
- Standing (`sprite+0x8c == 1`) + `human+0x144` sword stance (`7..11, 15`): light hit **104** (case 31, ends `(1, 7)`), heavy non-KO stagger **102** (case 29), killed **105** (case 32), lies **106/108/109** (cases 33/35/36), KO/fall **107** (case 34, pseudo 317), get-up **110** (case 37), sword dazed stagger **103** (case 30, queued after `110` when `ko_meter > 40`, `0x4751d5` / `0x483f2a`, spawns stars + `EVENT-ADVERSARY-WEAK`).
- Standing + `human+0x144` bow stance (`4..6`, bowmen only): light hit **111** (case 38, ends `(1, 4)`), killed **112** (case 39), lies **113/115/116** (cases 40/42/43), KO/fall **114** (case 41, pseudo 316), get-up **117** (case 44).
- Engine (`actions/ids.rs`, `actions/sword.rs::HitPosture`, `actions/mod.rs`): `on_hero_hit`, `on_npc_hit`, `knock_flat`, `get_up_anim`, `npc_floored` and KO wake-up pick posture-specific animations with `.rhs` fallback to standing 40/41/44/49; crouched light hits keep the hero crouched.

**P2-9 — Decoded combat numbers** [bin + data]:
- `profile.cpf` section 2 (`FUN_00569f40`, `FUN_00450040..0x4504e5`, parsed by `stats::RangedProfile`): 4 × 81-byte records — Robin direct 250/100 + arc 400/100; Marian/MerryManA/MerryManBow direct 250/75 no arc; Archer direct 250/10 + arc 400/10; Crossbowman direct 400/20 no arc. `FUN_004500c0` 6×3 accuracy table decoded in `RangedProfile::hit_chance`. PC `+0x36/+0x38/+0x3a` = ranged_skill / melee_skill / endurance (`0x48f9c0`/`0x48f9b0`/`0x48f9d0`).
- Arrow flight (`FUN_0047bb60` + `FUN_004b4260` + `0x4b52b2`, `stats::arrow_flight`): direct `1 + floor(d * 0.003)` steps (1 seg = 4 ticks `<333.33`, 3 segs = 12 ticks `333..666`), `h = 0.001`; arc `h = max(1, 0.1 * d)`, `g = 0.9`, `2n+1` segs × 4 ticks (20 ticks at 250..400 px). Arrow hit radius = **15.0** (`FUN_004b7b30` `0x4b7e25`, `[0x6774e4]`).
- Melee damage scaling (`FUN_005c1dd0`): `1 + 0.01 * melee_skill` applies only to tier-0 regular soldiers (`type & 0x1f == 0x14`, section 4 `+0x58 == 0`), not PCs or officers/knights.
- Strike reach slack = **0.0** (`FUN_00481ef0` `0x482033..0x482072`); `Order::Sword` prefers a usable strike already within `reach_max` (`FUN_00485240`).
- Punch: approach to the anim 123 group point (`FUN_004e0550`, `Scene::action_reach`), exec **40.0** px (`FUN_0047ac90` `0x47aeb6`, `1600.0`), Hard-mode PC punch KO **×1.5** (`0x477ba6`, `sword::punch_ko_for_difficulty`).
- Tie-up uses the group point (`0x48c281`) and **40.0** execution range (`0x49c7f3`/`0x47b56a`). Civilian default health = **100** (`0x486453`).
- Noise table (`FUN_0048cc20` jump table `0x48cc64`): type 0 = 300 (projectile impact `0x4b87c4`), 1 = 70 (net), 2 = 50 (arrow impact `0x4b82c7`), 4 = 500, 5/6 = 200 (4/5/6 = startled animals by kind `+0x1d0`, `0x46f290`; soldiers ignore them), 7 = 70 (hit/KO/death cry `0x48ed82`), 8 = 200 (net wriggle `0x478238`), 9 = 200 (purse), 10 = 400 (whistle), 11/12 = 400/500 (script `MakeNoise`). WP-8: that is every emitter in Game.exe [bin]; the engine's wriggle now uses 200 (`NET_WRIGGLE_NOISE`).

**P3-10 — Turn rate (`0x55f0f0`, `0x55f140`, `0x55f210`, `FUN_005b86b0`)** [bin]:
- Normal walking (`0x55f0f0`, `orders::step_turn`): 1/16 step per tick toward wanted facing; `diff = (wanted - cur) & 15`, `< 8` → `+1`, `>= 8` → `-1` (exact 180° turns CCW).
- Fast turn (`0x55f140`, element `0x1c`, `orders::step_turn_fast`): up to 2/16 per tick. Inertial turn (`0x55f210`, `[sprite+0x102] != 0`, `orders::step_turn_inertial`): ramps signed momentum `i8` at `+0xd9` toward ±2 before stepping ±1/tick.
- `FUN_00464b20` calls `0x55f0f0` **before** `FUN_005b86b0` checks `dir != wanted` (`0x5b8aa5`), so only turns still misaligned after the 1/16 step get the `×0.6` (`[0x679e40]`) / min `0.7` (`[0x677db8]`) stride penalty (`orders::Mover::step`).

### Walking up to a moving enemy

**The walk [bin]** (element 0x15 with a target actor, `FUN_00588530(prio, 0x15, hero, gait, target, stop, flags)`)
- Punch `FUN_004e0550` (element 0x56) and strangle `FUN_004df330` (0x73) through `FUN_004a0020` with the key-frame offset of
  the blow as stop distance (about 30) and flags 0x40040; sword click `0x4a4c30..0x4a518a` with the second word of the sword
  record (`FUN_005c1b50(1)`, +0x02, 50 typical) and no flags, then element 0x32 (swordfight, 0x21 = opponent). Gait 6 walk,
  10 run, 0x10 crouched. Already near enough: the blow at once.
- Start `FUN_00467a50`: stop = max(stop, 4), countdown `+0x14c` = 25.
- Every tick `FUN_0046dae0`: same area and d² < 1.1025 stop² on the screen (1.05 x stop, no y stretch) → the walk ends and
  the blow starts. Else he aims again only when the 25 ticks are over **and** the target is more than 10 px (larger of dx, dy)
  from the place aimed at, or when the path has ended.
- Aim `FUN_0046bea0`: the path goes to where the target is **now**, no lead. On the way (posture walk / run): target walks →
  half the path's stop, stride x1.2; both run → path stop 1 px, stride x1.2; he walks, target runs → half the stop, stride x1.
- Flag 0x40000 (punch, strangle), an NPC that moves, 3D distance < 2 x stop (3 x when both run) at such an aim → the target
  gets EVENT-STOP (`notes/ai.md`) and stands. **That** is why a patrolling guard can be punched.
- Key frame `FUN_0047ac90`: d² <= 1600. A miss does nothing and ends the order.
- Sword: no stop event. Element 0x32 engages the opponent (`FUN_0047c600`: within +0x06, height <= 40 or the same area, free
  line, not a running rider), who gets ENTER-SWORDFIGHT, stops and fights.

**Engine**: `Scene::pursue` handles moving targets.
`Approaching::aimed_tick` is saved (v36). **[eng]**: a standing target is approached as before (`approach_to`); EVENT-STOP to a man a script
moves: `notes/ai.md`; the sword keeps its stop of 0.8 x the
strike's reach; only a *walking* guard is drawn into the fight on arrival, a standing one by the blow itself.
From standing and within about 45 px of a man walking away the first blow falls short (he is 20 px on by the key frame), as
the rule has it; the engine's second try then counts as made on the move, so he gets the stop event **[eng]**. Bowmen drawn
into the fight stay in it while the hero is within 70 px, also those without a strike **[eng]**.

### After a blow that missed

- **Punch, strangle** (`FUN_0047ac90`) **[bin]**: nobody within 40 px at the key frame: nothing happens and the order is over. The
  hero stands there until the next order, the guard goes on with what he does.
- **Sword** **[bin]**: the opponents stay opponents (`FUN_0047cb00`, up to twice the reach) and the turn goes to the other man.
  The stance tick `FUN_0047dc00` strikes for a hero only when he is **not selected** (list `+0x49fc` / `+0x4a00`, `0x47df57`); a selected
  one waits for the player. A soldier strikes again when his turn comes. The engine's guards do (`Ai::chase`).
- [eng] Auto-continue controls both `Scene::retry_attack` and repeated blows. Off, a miss ends the order. Selection never gates counters or repeats.

### Crouched approaches

- **Crouched orders** (`FUN_004e0550` → `FUN_004a0020`) **[bin]**: the walk to a victim is order `0x10` (sneak) in
  posture 10, else 6 (walk), or 10 when the run flag is set. He gets up at the target, before the blow
  (`0x4128cd`). Strangle (`0x4df330`), revive and heal (`0x4e0770`) and the orders on bodies (`0x49ffe0`) use the
  same helper. Engine: in `order_action` the get-up follows the approach; sword and bow stand up first.

## 7. Hero items

### How often each item appears [data]
Counted over the heroes' `profile.cpf` action slots in every mission:
- Robin (46 missions): items 1 (bow), 2 (knock out), 4 (purse ×6).
- Will (41): items 5 (catapult ×12), 8 (strangle), 7 (shield).
- Little John (41): items 20 (whistle, 0 charges), 3 (knock out), 10 (leg-up).
- Tuck (40): items 19 (wasps ×6), 12 (beer ×6), 14 (leg of lamb ×6).
- Stuteley (35): items 17 (net ×6), 11 (apple ×6), 18 (beggar).
- Marian (8): items 1, 16, 15 (spy).
- MerryManA (7): items 1, 6.

### Click → element → order [bin]
- The map mouse-up handler `FUN_004de290` switches on the HUD mode `+0xa2`, which is the armed item number. The handlers are:

  | mode | handler | mode | handler |
  |---|---|---|---|
  | 1 | `FUN_004df070` | 11 | `FUN_004df7b0` |
  | 2/3 | `FUN_004e0550` (element 0x56, approach 12) | 12 | `FUN_004e0030` |
  | 4 | `FUN_004df950` | 13/14 | `FUN_004e14a0` |
  | 5 | `FUN_004dfb50` | 15 | `FUN_004e0bf0` |
  | 6/7 | `FUN_004e0fb0` | 16 | `FUN_004df550` |
  | 8 | `FUN_004df330` | 17 | `FUN_004dfe70` |
  | 9 | `FUN_004e0770` | 18 | `FUN_004e09d0` |
  | 10 | `FUN_004e0d80` | 19 | `FUN_004dfcf0` |
  | | | 20 | `FUN_004e1630` |

- The PC accept function 0x494920 maps elements to orders (anim ids):
  - 0x58 → 218 apple
  - 0x59 → 220 catapult
  - 0x5a → 124 purse (ground point 0x1e)
  - 0x5b → 243 wasps (point 0x20)
  - 0x5c → 168 net (point 0x1f)
  - 0x68 → 241 beer, or 323 when crouched
  - 0x69 → 238 eat
  - 0x73 → 244 strangle (also posts EVENT-STOP 0x46 to a soldier in main state 2..3)
  - 0x75 → 254 whistle
- The hero animation sets have these anims [data]: Robin 124; Will 220, 244; John 254; Tuck 238, 241, 243; Stuteley 168, 218.

### Dispatcher cases (PC dispatcher 0x496510) [bin]
| case | order | key frame | effect |
|---|---|---|---|
| 0x10 | 124 | `FUN_0049f080` | purse projectile: class 0x678800, type 7, solver 15.0/0.2. Uses item 4. `FUN_00450b60(1,-50)` (money −50). |
| 0x2c | 218 | `FUN_0049ece0` | apple: class 0x6781f8, type 4, 15.0/0.8. Uses item 11. |
| 0x2d | 220 | `FUN_0049eeb0` | stone: class 0x67890c, type 6, 0.001/0.1, flag 1. Uses item 5. |
| 0x1c | 168 | `FUN_0049f380` | net: class 0x6785dc, type 9, 30.0/0.6. Uses item 17. |
| 0x33 | 243 | `FUN_0049f210` | wasp nest: class 0x678aa0, type 0xb, 50.0/0.5. Uses item 19. |
| 0x2e | 238 | — | item 14 gives +0x50 health; item 13 gives +0x28; capped at 100. |
| 0x31 | 241/323 | object `FUN_004a5fe0` | beer set down: `FUN_0048c5b0(obj,2)`. Uses item 12. |
| 0x3b | 254 | `FUN_0048cca0(10, pos)` | whistle: hearing noise type 10 (radius 400). |

All projectiles share the trajectory solver `FUN_004b4260`.

### Impacts [bin]
- **Apple** (vfunc +0x78 = 0x4a6450): on a soldier it calls `FUN_004a5810(1)` (a 1500-tick timer at `+0xa3c`), then posts `FUN_004a64a0(0x1c, thrower pos +0x118)`, which is EVENT-APPLE. It does no damage.
- **Stone** (0x4baa30): if `vfunc 0xf8` (`0x4a5690`, armoured VIP boss) or `rand() % 100 < swordprofile u16 +0x14` (`0x4baa86`), jumps to `0x4baaf4` and sends `EVENT-APPLE` (`0x1c`, thrower pos) with no damage; otherwise element 0x29 (health 10, KO 100) [bin].
- **Purse** landing (`FUN_004b9220`): hearing noise type 9 (radius 200), then coin objects scattered by `FUN_004a7e90` (count −5 each).
- **Net** landing (0x4b09f0): hearing noise type 1; capture `FUN_004b0e50` checks `vfunc 0xf8` (armoured) / `vfunc 0xf4` (rider) on soldiers in range and plays anim 224 (`NET_TORN`) without trapping anyone if any match [bin].
- **Wasps** landing (`FUN_004be0e0`): spawns 20 wasps (`FUN_004bc540`).
- Event names: 0x1a EVENT-WASP, 0x1d EVENT-NET, 0x1c EVENT-APPLE, 0x37 EVENT-STONE (the soldier case goes to `FUN_004457c0`).
- **A net crumples** (`FUN_004b1730`, called at `0x4b0e6d`, every difficulty) [bin] and catches nobody when it comes to rest off the walk
  areas, on a slope with normal z ≤ 0.87, or when in one of 8 directions 40 px out there is a wall at 20 px height or no ground within 40 px
  below. Engine: `Scene::net_crumples`.
- **Throw arc** (`FUN_004d9770`, drawn at `0x4d12d7` by `FUN_004b6a80`) [bin]: aiming a thrown item shows its path with bounces, a 2 px dot every
  7 px, green (0,231,191). On Easy only, a net that would crumple turns it pink (255,100,150) (`0x4d9c1d`, `+0x471b`). Engine:
  `Scene::throw_preview`, `draw_throw_arc`.

### Item orders
- Items 2/3 punch. Apple and stone target characters. Approach and release on the key frame, leading moving targets. Purse targets ground. Eating and whistling target self. Either mouse button fires an armed order.
- See `FUN_004b4260` below for flight.

  - stone: `vfunc 0xf8` (armoured) or `rand() % 100 < swordprofile +0x14` (`stone_dodge`) → `Heard{Apple, to: target, pos: thrower}` (no damage, no apple mark); else `Hit{10, 100}` [bin];
  - apple: `Heard{Apple, to: target, pos: thrower}`;
  - purse: noise radius 200 at landing. See Purse below for coins and cost.
  - whistle: `Heard{Whistle, 400}` at John's feet; no charge is used, because the data gives 0;
  - meat / food: item 14 (+80 health, Tuck) and item 13 (+40 health, MerryManC), both mapped to `Order::EatMeat` and capped at 100.
- Each throw spends one `Hero::ammo[slot]` charge.

### Net, wasps, ale, strangle, missile sprites, purse coins

**Trajectory solver `FUN_004b4260(out, delta, height, gravity, steps, target)` + `FUN_004b44b0` / `0x4b82e0`** [bin]:
- With `steps == 0`: steps = 2n, where n is the smallest value with Σ_{k=1..n} k·g·16.02 ≥ height.
- Horizontal velocity = delta·0.5 / (steps + 1); vz = dz·0.5 / (steps + 1) + steps·g·8.01. The flight time does not depend on the distance.
- `FUN_004b44b0` (`0x4b52b2`) stamps `[node + 0xc] = 4` ticks per trajectory node, interpolated by `0x4b82e0`, so each segment takes **4 game ticks**. Catapult stone (`0x49eeb0` at `0x49efbd`) pushes `steps = 1`, hitting `cmp si, 1` (`0x4b42c4`) → 1 segment × 4 = 4 ticks.
- Engine (`items::flight`): flight ticks = segments × 4, arc peak = height [bin].

  | missile | height / gravity | solver steps | segments × 4 | ticks (s) |
  |---|---|---|---|---|
  | apple | 15 / 0.8 | 0 → 4 | 5 × 4 | 20 (0.80 s) |
  | purse | 15 / 0.2 | 0 → 6 | 7 × 4 | 28 (1.12 s) |
  | net | 30 / 0.6 | 0 → 6 | 7 × 4 | 28 (1.12 s) |
  | nest | 50 / 0.5 | 0 → 8 | 9 × 4 | 36 (1.44 s) |
  | stone | 0.001 / 0.1 | 1 (fixed) | 1 × 4 | 4 (0.16 s) |
  | coin | 3.0 / 0.1 | 0 → 4 | 5 × 4 | 20 (0.80 s) |

- **Throw range (`FUN_004e04c0` / `FUN_004a16c0`)** [bin]: the click handlers `FUN_004df7b0` (apple), `FUN_004df950` (purse), `FUN_004dfb50` (stone), `FUN_004dfcf0` (wasps), and `FUN_004dfe70` (net) post the element at once (no approach), gating on `BYTE [edi+0x471a]` set by hover cursor checks (`0x4dd91d..0x4dddd6`); `FUN_004e04c0` (`0x4e04c0..0x4e053e`) is the cursor target picker wrapper around `FUN_004c7d80`. The real maximum throw range check is **`FUN_004a16c0(proj_type, &pos, target)`** (`0x4a16c0..0x4a18b3`, also called from PC order checks `0x49cb1c..0x49ce85`):
  - Jump table `0x4a1894` (types 4..11): catapult stone (`6`) = **`230.6`** (`0x4366999a` at `0x4a172d`); apple (`4`), purse (`7`), net (`9`), and wasps' nest (`11`) = **`345.9`** (`0x43acf333` at `0x4a1737`).
  - `dy` is stretched by **`1.33`** (`[0x677b68]` at `0x4a17a4` / `0x4a182f`).
  - Let `dz = hero_z - target_z`: downhill (`dz > 0`) uses radius `r = max_range + dz · tan(0.1)` (`0x3dcccccd` at `0x4a17b2`) and checks `dx² + (dy · 1.33)² < r²`; level/uphill (`dz <= 0`) checks `dx² + (dy · 1.33)² + dz² < max_range²`.
  - Engine (`Scene::in_throw_range` in `actions/mod.rs`: `THROW_RANGE = 345.9`, `CATAPULT_RANGE = 230.6`, `THROW_Y_STRETCH = 1.33`, `THROW_DOWNHILL_SLOPE = 0.1`): enforced in `order_action` (`ThrowApple | Catapult`), `order_at` (`ThrowPurse | ThrowNet | ThrowWasps`), and key-frame launch (`Effect::Throw`), returning `Err("out of range")` past the limit [bin].
- **Missile sprites** [data]: `game/DATA/Characters/ACCESSORIES_{Apple,Stone,MoneyBag,Net,Wasp,WaspSting,Coin,Ale}.rhs`.
  - 195 standing (16 directions, 1 frame); 196 in flight (16 directions × 10 frames, set when thrown, `0xc4`); 197 lying (`0xc5`).
  - Net only: 221 falling over the victims (44 ticks), 222 holding them (loop, 79 ticks), 223, 224 torn / failed, 225, 226. Its 195 is the empty net.
  - `ACCESSORIES_Wasp` is the nest (landed = 197). `ACCESSORIES_WaspSting` anim 190 is one wasp.
  - Engine: pool sprites (`Items::pool`) are created at load for the items the heroes carry, sized to cover all carried charges (`charges × COINS_PER_PURSE` coins, full `ale`/`net`/`nest`/`wasp` counts). They are hidden while free; unrendered `usize::MAX` placed items are never inserted. Arrow pool eviction filters `Missile::Arrow` only so bows never evict in-flight item missiles.

**Net** (item 17, order 168, `FUN_0049f380`) [bin]:
- Class vtable 0x6785dc, update 0x4b0a90, capture `FUN_004b0e50`, landing 0x4b09f0 (noise type 1).
- Capture: when the net is within 60 of the ground and falling, every active human whose 3D distance (y × 1.7434) is under 40 is caught.
  - `FUN_004b0e50` (`0x4b0f6a..0x4b0fc4`) dispatches by `type & 0x1f`:
    - `0x14` (Soldier): `vfunc 0xf8` (`0x4a5690`: `(profile[+0x5c] >> 3) & 1`, armoured bosses `Guisbourne`/`Longchamp`/`Scatlock`/`sherif`) → speech `0x74` + tear net; `vfunc 0xf4` (`0x4a5680`: `(profile[+0x5c] >> 1) & 1`, mounted `Knight01..03` riders) → tear net.
    - `0x04` (Civilian, vtable `0x677824`): calls **`FUN_00470ce0`** (`[ecx+0x708] -> [eax+0x30] == 5`, VIP civilian in `profile.cpf` section 6; cf. `0x470ca0` `== 4` beggar, `0x470cc0` `== 3` child); if true (`0x4b0fa1`) → speech `0x74` + tear net (`0x4b1064`).
    - `0x0c` (PC/Hero): calls `FUN_0049d4f0(0x11)` (`has_item(17 = ITEM_NET)`, i.e. Stuteley); if true (`0x4b0fbe`) → tears the net (`0x4b1081`) and catches nobody. Non-Stuteley heroes fall through to `0x4b0fc4` (element `0x2c`, posture `0x11`, anim `133`).
    - If **any** character in range triggers a tear (`0x4b1064` / `0x4b1081` / `0x4b11b0`), the net plays anim `0xe0` (224, `NET_TORN`, `[net+0x1c4] = 1`), clears the catch list, and traps nobody [bin].
  - Each victim gets element 0x2c: the human handler `FUN_00472070` case 0x2c sets posture 0x11 and queues order 0x144 (324). Soldiers also get AI message 0x1d EVENT-NET.
  - Order 324 is case 0x4a of `FUN_00475bd0`: anim 133 looped. Each pass has a `rand() % 31` chance of the order-0x85 wriggle (random turn, speech 0x1a / 0x5b, noise type 8).
- Victims stay caught until a comrade frees them (`notes/ai.md`).
- Engine:
  - The catch is resolved at the landing tick (`FUN_004b0e50` uses 3D distance `< 40`; so does the engine). If any active character in range is an armoured/mounted soldier (`armoured || rider`), a VIP civilian (`Npc::vip_civilian`, `profile.cpf` section-6 kind `== 5` via `stats::Profiles::civilian_is_vip`), or a visible hero holding `ITEM_NET` (Stuteley), the net plays anim 224 (`NET_TORN`) and catches nobody [bin]. Otherwise caught guards, civilians, and non-Stuteley heroes (`Hero::netted`) struggle in `NETTED` (133) until freed.
  - Victims: `freeze`, `Npc::netted = Some(net sprite)`, anim 133 looped, combat lock held, AI (2, 0x3a). Hits on a victim play their reaction, then 133 again.
  - Wriggle: on each pass of 133, 1 in 31: a random facing and a noise of radius **200** (`FUN_0048cc20` type 8 at `0x48cc41`, `items::NET_WRIGGLE_NOISE = 200.0`) **[bin]**.
  - The net plays 221, then 222 while it holds someone. Freed → 223, gone after 8 ticks. Empty, or all its victims knocked out → 195, and it stays.
  - Landing noise: `NoiseKind::BodyDrop`, radius **70** (`FUN_0048cc20` type 1 at `0x48cc33`) **[bin]**.

**Wasps** (item 19, order 243, `FUN_0049f210`) [bin]:
- Nest landing `FUN_004be0e0` spawns 20 wasps (`FUN_004bc540`, vtable 0x678a0c, update 0x4bcec0).
- Retarget every `rand() % 3 + 7` ticks (`FUN_004bcad0` / `FUN_004bcba0`): the nearest conscious enemy soldier (type 0x14) not already targeted (`+0x4f4`), within 50 px, or 150 if apple-marked (`+0xa3c`); marked soldiers are preferred. A target beyond 70 px (210 if marked) is dropped.
- An armoured soldier (`vfunc 0xf8` = `0x4a5690`, profile `+0x5c` bit 3) is immune (`0x4bccfd..0x4bcd1f`, plays speech 0x76) [bin].
- Within 10 px the wasp lands and waits `rand() % 60 + 1` ticks; then, if the target is conscious, it posts element 0x89 and dies.
- Soldier accept `0x4a2590` case `0x89` (`0x4a29d1..0x4a2a8a`): posts AI message `0x1a` (`EVENT-WASP`); queues `N` copies of order `0xa6` (166, flailing), `N = profile u16 +0x42` (doubled if apple-marked `[+0xa3c] != 0`). No damage. When element `0x89` completes, `0x4a5774` → `FUN_0048d790` (`0x48d8bd..0x48d8db`) clears `[+0x4f4]` and posts AI message `0x1b` (`EVENT-WASP-AWAY`) [bin].
- Soldier profile section 4 (`FUN_0056a7d0`, `0x56a975..0x56ab91`) [bin + data]: immediately after the 4-byte class code `+0x44`: `u16 +0x42` (`wasp_stings`: Guard A/B = 3, Soldier A/Archer/Crossbow/Trainer = 5, Officer = 7, Soldier B/VIPs = 10, Knights = 15, MerryMan = 1), `u8 +0x5c` (`flags`: bit 1 = rider `vfunc 0xf4`, bit 2 = `vfunc 0xf0`, bit 3 = armoured `vfunc 0xf8`), `u16 +0x54`, `u16 +0x52`, `u16 +0x50` (`ale_drunk`: Guard A = 75..55, Guard B = 100..80, Crossbow = 50..30, Officer = 25..5, Trainer = 100, others = 0).
- Engine: `formats/profile.rs` parses `+0x42`, `+0x50`, `+0x5c`; wasps target enemy soldiers only (`Role::Guard`), skip `armoured` soldiers, play `N = wasp_stings` (×2 if apple-marked) loops of anim 166 under combat lock in `(WONDERING, sub::WASP_IN_ARMOUR 0x24)` (blind, ignoring other events), and call `Ai::on_wasp_away` (`EVENT-WASP-AWAY` → `(WONDERING, WONDERING_LOOKING_1, 30 ticks)`) when flailing ends.
- **Wasp flight (WP-8) [bin]:** update `0x4bcec0` (vtable `0x678a0c` slot 10) counts down `+0x164`; at 0 it runs the
  target keep/drop `FUN_004bcad0` and the steering `FUN_004bc660`, then reloads `rand() % 3 + 7` (the constructor
  `FUN_004bc540` leaves it 0, so a new wasp steers at once). Every tick the heading `+0x16c` is added to the position.
  Steering, up to 10 tries: a random `rand() % 11 − 6` vector; if the wasp is within 20 of the nest's height
  (`|Δz| < 0x14`) its z is made positive; scaled to 5 (`[0x67748c]`); without a target and more than 50
  (`[0x677484]`) from the nest, `(nest − wasp) × 0.08` (`[0x678a9c]`) is added; with a target the heading is the
  vector to `FUN_00478c20(target, 0)`; rescaled to 5, then a probe of 7 steps (`[0x677b40]`) through
  `FUN_004eff80`; after 10 blocked tries the wasp dies (`0x4bcaa2`). Within 10 (3D) of the target point it lands
  where it is (`+0x168 = 1`) and waits `rand() % 60 + 1`, then stings if the target is conscious and dies.
  **There is no lifetime**: wasps without a target hover around the nest until they sting. The nest
  (`0x4be1a0`, vtable `0x678aa0`) keeps the live count `+0x15c` (20, −1 per death `FUN_004be290`) and loops sound
  `0x1fb` while it is non-zero. Engine (`items::step_wasps` / `wasp_heading`, save v19 `Wasp::vel`): all of the
  above in ground metric, with the obstacle probe; the aim point follows the posture (45 standing) [bin].
- The apple mark is stored in `Npc::apple_until` = hit tick + 1500 [bin].

**Ale** (item 12, order 241, or 323 when crouched; played as 248) [bin]:
- Case 0x31 of 0x496510: order 0x143 plays as 0xf8 (248). Object `FUN_004a5fe0` (vtable 0x678184, type 3, anim 195) is placed and registered with `FUN_0048c5b0(obj, 2)`. One ale is used.
- Drinking (`0x4a3040` case `0xa5`, `0x4a4152..0x4a417e`): adds profile `u16 +0x50` to soldier `+0x4c0` capped at 100; drunkenness never decays in `Game.exe` [bin]. Effects of `+0x4c0` (sight cone wobble/shrinkage `0x4877ed..0x487973`, ranged skill scaling `0x4a5ba0`, melee strike restrictions `0x485240`/`0x485590`): see `notes/ai.md`.
- Placement (WP-8, **[bin + data]**): `0x49a214` → `FUN_00462730(hero, 1)` puts the ale at `FUN_00462920` of the hero
  = `FUN_005bb520`: the in-memory group `+0x08` of the hero's current animation group (`FUN_005bdd30(sprite+0x184)`,
  100-byte groups) = the `.rhs` group `point`, relative to the canvas anchor; it also copies the hero's layer, area and
  facing. The 241 / 248 group points form a ring ~20 px ahead (Tuck (±20, ±9), Little John / Marian (±25, ±12)).
- Engine: the ale is set at the current group's `point − anchor` (fallback 25 px ahead **[eng]**), crouched → 248 when the anim exists; drinking adds `Npc::ale_drunk` (profile `+0x50`) capped at 100 [bin]. Guards' reaction, cone wobble, and combat penalties: `notes/ai.md`.

**Strangle** (item 8, order 244, `FUN_004df330`) [bin]:
- Element 0x73, approach `FUN_004a0020` to the length of the hero's own 244 group point (`0x4df49f`; 24..30 ground px), from any side:
  the 25 (0x19) beside it is a marker icon.
- The soldier gets EVENT-STOP 0x46: accept → speech 6, order 0x60 (96). AI `FUN_0042e450` case 0x46 stops the soldier unless main is 0 or certain main-4 substates.
- PC case 0x34: at the end of the anim, `FUN_005861c0(1, 0x26, victim, victim+0xcc(), 0)`: health damage equal to the victim's whole health (lethal). Also `FUN_0049b490(0xa4)` and speech 0x1f / 0x55.
- Engine: `Scene::action_reach`. At the start of 244 the victim is frozen in anim 96 for the length of 244. At the end, if the victim is within 40 px (`0x47aeb6`) and conscious, `Hit{health: its health}`. No charge is used. `EVENT-STOP` (`0x42ed93..0x42edc5` **[bin]**) ignores `main == 0` and the 7 melee substates of `main == 4` (table `0x42ef24`); the engine does the same (`Ai`, `event_stop_stops_an_attacker_until_he_fights`).

**Purse** (item 4, order 124, `FUN_0049f080`) [bin]:
- `FUN_00450b60(1, -50)` takes 50 from the campaign purse. Purse value `+0x168` = 5.
- Landing `FUN_004b9220`: noise type 9; then 5 coins (`FUN_004a7e90`, type 8, vtable 0x678410), each toward a random 16th direction, `(rand() & 0x1f) + 10` px away, thrown with the solver (3.0, 0.1). Purse value −5 per coin. At `0x4b970f` it clears `BYTE [esi+0x12] = 0`, removing the bag sprite on landing **[bin]**.
- Engine: `Actions::purse −= 50` and `stolen.push((usize::MAX, −50))`, synced to the script purse. The bag sprite is removed on landing **[bin]**. Coins lie (anim 197) until collected. A willing guard uses anim 122, credits +10 at the key frame and checks remembered coins (see [guard reactions](ai.md#ale-coins-net-and-wasps)).

**Save**: version 6. New: `Npc::{netted, apple_until, drunk}`, `Items` (pool, nets, wasps, nests, ales, coins), missile tags 4–6, effect tags 14–15, NPC effect tags 4–5, armed-order tags 14–17.

**Armed item cursor** (`context_cursor`, `CursorKind::cur_id`) [bin]
- `0x4ddf50` modes 2/3 use CUR 0x5e/0x5f (`0x4dd843`), 4 uses 0x64/0x65, 17 uses 0xad/0xae and 19 uses 0xaf/0xb0. Ale (12) uses 0xab/0xac.
- Modes 13/14 (food), 20 (whistle) and entry to 10/15/18 (leg-up, listen, disguise) use CUR 0x16 (`0x4ddeff`). Once in stance the latter three can delegate to plain picking (`0x4ddc76`, `0x4ddee1`, `0x4ddeb8`). Mount uses 0x63 (`0x490ede`).
- Shield modes 6/7 (`0x4ddca9`) use 0xf5/0x62 over a character and 0x10d/0x10c elsewhere. After choosing a protégé they use 0xf7/0xf6 (`0x4ddd15`).

### Rescue, gestures and recorded orders

- `NET_RADIUS` catches visible upright heroes except Stuteley. Capture cancels actions, crouch and melee lock. NETTED (133) loops, blocking movement, crouch and items. Saves retain hero and NPC victims. Any active non-carrying teammate can Interact → Revive (WAKE_COMRADE, else TAKE_BODY/CROUCH_DOWN).
- **Combat gestures [bin].** `0x4de2d0` calls `0x4e1a40` before planning. The loop
  (`0x4e1a8d..0x4e1edf`) applies the stroke to each selected fighter with an opponent (`0x4e1aa1`).
  `0x4e1ad3` → `0x4135b0` supplies that fighter’s projected facing. `0x547600` looks at
  the first and last samples and, for more than two samples, the geometry of the stroke.
  - `0x547819..0x547924` records the first extrema of x+y and x−y. Intersecting segments (`0x6107e0`)
    with the two diagonals traced in sequence give class 4 (`0x5483b0`). For a sweep the endpoints
    span less than 90° at the bounding-box centre and the order of the extrema selects 9 or 10 (`0x547f00`).
  - `0x548050` tests for a perpendicular excursion over 30% of the chord on just one side (7 or 8).
    `0x548280` checks forward and reverse strokes within 45° (3 and 2), `0x548120` checks lateral
    strokes (5 or 6). Unclassified strokes under 10 px on both axes count as clicks, larger ones
    are consumed (`0x547d28..0x547d60`, `0x4e1b0d`).
  - Classes 2..10 map directly to elements 0x3b..0x43 and slots 0..8 (`0x4e19c0`, `0x4e1f30`).
    Classes 2..6 approach the first opponent at 0.9 × reach (`0x4e1cbc`, `0x4e1d25`). Classes
    7..10 strike immediately (`0x4e1e0c`). Dispatch bypasses QuickAction storage (`0x4e1e7a`).
  - [eng] The viewer samples the right drag at 3 px intervals up to 64 points and draws a golden trail.
    It prefers the current lock when reconstructing opponent order.
  - Without an opponent (`+0x268` == 0, `0x4e1aa9`) no fighter takes the stroke, `0x4e1a40` returns 0 and the button-up runs
    as usual (`0x4de2dd`): box selection or a click, never a blow. The engine's right drag then pans or forms a line.
- RecordAction #59: 0 get up, 1 face, 2 crouch, 3 stand, 4 shoot, 5 draw/strike, 6–7 end combat/guard, 8–16 strike slots, 17 draw bow, 18 stow, 19 remark, 20 kneel.

### "Protect with the shield" (Will item 7, MerryManA item 6)

Decoded [bin] unless marked:
- **Click.** HUD modes 6 / 7 → `FUN_004e0fb0`. It queues element `0x6a` on the PC with the clicked point (param
  `0x1a`), the facing short `0x1b` and the protected character (param `0x1c` = `+0x4d94`, picked by
  `FUN_004c7e10(…, 0xc, …)` = a PC). With a protégé it first queues the escort element `0x15`
  (`FUN_00588530(1, 0x15, pc, 10, protégé, 50.0f, 0)`). The HUD button pressed while shielded (`0x4de976`, posture
  0xc / 0xd / 0xe) queues element `0x6b` = lower (and stops a shield walk first).
- **PC accept 0x494920 case 0x6a.** The point goes to `+0x5d4..+0x5dc`. `FUN_004a0cc0` links the protégé
  (bearer `+0x5e0` = protégé, protégé `+0x5e4` = bearer; with 0 it unlinks and clears the point). Unless the posture
  `+0x144` is already 0xc or 0xe, it queues order **0xaa = 170 (raise)**. When already shielded and a protégé is
  set, it queues the escort element 0x15 (mode 6; distance 50 without a point; distance 0 with flag 0x20000 when a
  point is set).
- **Human accept `FUN_00472070`** (all humans; shield soldiers use it too):

  | element | order | notes |
  |---|---|---|
  | 0x6a | 170 raise | not when posture is 0xc |
  | 0xb0 | 171 hold | sets posture 0xc |
  | 0x6b | 173 lower | |
  | 0x6c | 172 struck | |
  | 0x6d | 319 | take cover behind the shield |

- **PC dispatcher 0x496510:**
  - Case 170 (0x499ac5) turns to the point (`FUN_0049b3f0`, 0.5736 squash) when no protégé is set, then plays 170.
    When it ends with a protégé, it queues escort 0x15.
  - Case 173 (0x499c8d) plays 173, then calls `FUN_004a0cc0(0)` and goes back to posture 0.
  - Case 171 (0x499d4f) holds facing the point → posture 0xc.
  - Case 305 (0x499cc3) is the move while shielded: posture 0xe while walking, 0xc on arrival. Its anim comes from
    `FUN_0049f6c0`. The facing is the point, or else `self − protégé` (the bearer faces away from the protégé). The
    angle between the walk and the facing picks:
    - 174 (0xae) below 45° or from 315°;
    - 176 (0xb0) below 135°;
    - 175 (0xaf) below 225°;
    - 177 (0xb1) otherwise.

    **[bin]**: with `M = target − feet` and `F = shield point − pos`, the angle is
    `atan2(M×F, M·F)` (`M×F = M.x·F.y − M.y·F.x`, no squash) taken into `[0, 2π)`, so 176 walks to the
    bearer's left and 177 to his right (`shield::walk_anim`).
  - Case 319 (0x499e57) — WP-5 **[bin]**: element 0x6d (PC accept `0x4959d2`) is accepted only when the source
    (the bearer) is in posture 0xc / 0xd / 0xe and `+0x5e0 == 0`, else refused (vfunc `+0xc(6, 1)`); unless the
    element's `+0x3c` is 0xa (posture copied at `0x46470b`), order 0xd (crouch down) is queued first [bin]. On its first tick
    319 links the protégé (`FUN_004a0cc0`); when more than **25 px** from the bearer and the bearer is reachable
    (`FUN_004f9260`) it queues element 0x15 (mode 0x10, distance 0, flag 0x400) and 0x6d again. The bearer gets no
    escort. Only `0x49a054`, the case itself, posts 0x6d by a constant (`0x43464c` and `0x58506d` push it as an AI state and a
    log line) [bin]; so no direct UI path is known.
    Engine: `Scene::order_take_cover` / `can_take_cover`; the protégé stops [`COVER_GAP`] 20 px from the bearer on
    the side he comes from, arriving within 4 px [bin/eng, see below]; `ShieldState::cover` (save v17) skips the escort.
    WP-8 trail **[bin, partial]**: element 0x15 is built by `FUN_00588530` (vtable `0x679d88`: `+0x94` distance,
    `+0x84` **target character pointer** (not a mode), `+0x8c`, `+0x88` flags) and run by `FUN_00467a50`;
    with flags `4 | 0x400` the target pointer is not passed to the path request (`0x46812f` / `0x4681b5`), so
    the walk goes to the stored point `+0x6c` with distance 0.
    **WP-8 resolved [bin]:** the constructor call at `0x499fe2` is `FUN_00588530(1, 0x15, protégé, 0x10, bearer, 0,
    0x400)`. `FUN_00467a50` case 0x15 sets the follow distance `+0x160 = max(+0x8c, 4.0)`, `+0x14c = 25`, and calls
    `FUN_0046bea0(bearer, 0x10)`; with flag 0x400 that takes the walker's footprint (`FUN_00462920`) and asks
    `FUN_004f5e50` for the free spot nearest the **bearer's own position** (`bearer +0x24`, his layer), then paths there.
    There is no "behind" offset: the protégé ends up against the bearer on the side he approached from, and 319
    re-checks the 25 px link distance. Engine: `COVER_GAP` 20 px (no footprint search) [eng], `COVER_ARRIVE` 4 [bin].
- **Anims** [data]: 170 raise (4 frames, sfx 114), 171 hold (1 frame), 172 struck (sfx 203), 173 lower (sfx 123),
  174–177 shield walk (Will / MerryManA). 170–173 also exist for Soldier A00–A05, Blip00, Trainer and the
  MerryManBow / MerryManStaff figures. **Anims 128–132 are not the shield.** Robin has them too, and element 0x5f maps
  to order 0x80 = 128 (mounting Little John's hands, see the leg-up).
- **Shield-walk speed** (`0x46de1d`, posture 0xe): 1.0 below 25, 1.5 below 100, 2.0 otherwise. The value is written to
  mover `+0x98`. The distance is to the followed protégé (`+0x150`) **[bin]** (`ShieldWalk::speed`); with no protégé
  the mover retains its initial 1.0 (`0x58843e`, `0x5885b6`) [bin].
- **Blocking**:
  - Each projectile flight step (`FUN_004b82e0`) first calls `FUN_004b8890` unless vfunc +0x8c says the projectile is
    spent (for arrows that is `+0x161`; other projectiles always return 0).
  - `FUN_004b8890` walks every human in posture 0xc / 0xd / 0xe. It blocks when the flight segment meets the
    bearer's shape `+0x294` (`FUN_004f0230`) **and** `dot(facing × (1, 1/0.5736), velocity) < 0`, i.e. the
    projectile comes at the front half.
  - **The shape `+0x294` (WP-8, [bin])** is an oriented box (object built by `0x5a3450` in the human constructor
    `FUN_00471630` at `0x47172c`) set by `FUN_005a4680(origin, dir, size)`: centred 20 px ahead of `origin` along
    the facing (y × 0.5736), `size.x` wide across the facing, `size.y` deep along it, from `origin.z` up `size.z`.
    - PCs `0x49fcd0`: origin = feet + 10 × facing. With item 7 (`FUN_0049d4f0(7)`, Will) size (40, 5, 50) from
      z + 10; otherwise (MerryManA's item 6) (30, 5, 40) from z + 20.
    - Soldiers `0x4a5a50`: origin = feet + 20 × facing; width = fighting-profile u16 `+0x1a`, depth 5, height =
      `+0x18` (`RHSword +0x25c` → record `+4`), from z + 10 when height ≥ 40 else z + 50 − height. Section-1 data:
      `+0x18/+0x1a` = 40 / 50 on records 4 (Will), 15 (sword soldier, Soldier A) and 24, 30 / 40 on record 8
      (merry men); 0 elsewhere (the Trainer's record 13 → zero width, blocks nothing). Byte `+0x17` is 1 exactly on
      these four records [data]. Soldiers who raise a shield (`FUN_00447070` tests the byte, `0x4470d0`), over
      the 39 missions [data]: all 451 `Soldier A` (`A00`..`A04` record 15, `A05` record 24) and nobody else. The camp's Trainer (one man,
      record 13, byte 0) carries one and has the frames 170..173, but never raises it.
    - Engine (`Scene::shield_wall`, `shield_block`): the 3D segment flown in the tick vs. that box, height band included.
      Lobbed apples and high bow shots pass over it.
  - On a block:
    - the projectile's vfunc +0x84 runs. Arrows (`FUN_004a6a70`) glance off aside (`FUN_004a6b80(bearer, 1)`, see §5). For apple,
      stone, purse, net and nest it is a no-op: they fly on, but cannot hit the bearer that step.
    - the impact sound plays (`FUN_004b8860`).
    - the bearer gets element 0x6c (order 172), unless order 172 is already current.
  - The test is on the flight path, so **anyone standing behind the bearer is covered**.
  - `FUN_004b7b30`: a PC's projectile never hits a shielding PC.
  - **Melee is not blocked**: element 0x6c is posted only by the projectile code.
- **How it ends**:
  - the button again (element 0x6b → 173);
  - an incompatible order queues 0x6b through the stance mask (`0x475a48`, see Shield transitions below),
  - KO or death (the engine drops the state).
- **AI**: the soldier handler `FUN_00424d50` (case = substate − 4) drives the attack substates
  0xb7 PROTECTING-WITH-SHIELD, 0xb8 ADVANCING-WITH-SHIELD, 0xb9 BOW-RUNNING-BEHIND-SHIELD-BEARER, 0xbb PHALANX, 0xbc
  RUNNING-TO-PHALANX; the decision is `FUN_00447070` (raise), `FUN_004477c0` (line slot), `FUN_00447e50` (line
  logic), `FUN_00449940` (break), `FUN_00449170` (cover count) and, for archers, `FUN_004303e0` code 0xe
  (`FUN_004474e0`, `FUN_00447640`) [bin]. Full write-up and engine mapping: `notes/ai.md` "Soldier shields and the phalanx" and
  `engine/src/ai/phalanx.rs`.

Engine (`actions/shield.rs`):
- [bin] Shield mode starts in PC selection (`0x4dd35d`). A click on a PC records the protected actor
  in `+0x4d94` (`0x4e0fe3..0x4e101b`). A miss keeps the picker active. A portrait supplies the PC
  directly (`0x4e1861`). The next click sets the aim point (`0x4e1026..0x4e1043`) and posts the order.
  The escort spot is 50 px from the protected actor toward that point in projected coordinates
  (`0x46c381..0x46c47c`, `0x5fc7c0`). Re-aiming a raised shield skips 170.
- The original saves the protected PC (`0x4c5fe1`). Mission v50 saves the pending pair in
  `SessionState::shield_aim` and both target and point in `QuickCommand::Protect`. The marker
  follows the protected actor (`0x4e122e`). [eng] Selecting the bearer aims without following
  himself. Older saves start at PC selection and retain their existing one-click `ActionAt` orders.
- `Shields` holds the state (bearer → dir, point, protégé, end of the block reaction) and is saved after the items
  state in `Actions::serialize_state`.
- `start_steps` lowers the shield before any other action (173 queued first).
- The idle stance is 171. Escort movement keeps the shield up and uses 174–177 at the speed factor above
  (`shield::step_mover`, called from `Scene::step`). Doors, ladders and jumps use the plain walk.
- WP-5: the block check runs on **every flight step** of every projectile (`Scene::shield_flight_step`, hooked at the
  top of the projectile loop in `step_actions`): `FUN_004b82e0` tests the segment from the last position to the new
  one (`+0x2c` → `+0x10`) through `FUN_004b8890` before the hit test, for every human (`type & 7 == 4`) in posture
  0xc / 0xd / 0xe [bin]. An arrow glances off; apples, stones, purses, nets and nests fly on (vfunc `+0x84`
  no-op) but the bearer still plays 172 [bin]. The collision uses the oriented box above. A thrown
  missile that strikes a shield hits nobody in that step (`FlightBlock::Deflected`): `FUN_004b82e0` returns before the
  hit tests; the next step may hit the bearer [bin].

### "Give someone a leg-up" (Little John item 10)
Engine: `engine/src/actions/legup.rs` (+ `legup/tests.rs`), jump sequence in `climb.rs`, link caps in `nav.rs`.
Tags: [bin] from Game.exe, [data] from game files, [eng] engine choice.

**Element → order (PC accept 0x494920)** [bin]:

| element | order | who |
|---|---|---|
| 0x5d | 180 | Little John takes the stance (from `FUN_004e0d80`, HUD mode 10) |
| 0x5e | 181; in posture 0xf with a rider: 200 then 181; in 0xf without one: 249 | Little John leaves it |
| 0x5f | 128 (target `+0x64` = Little John) if `FUN_0049ff70` (headroom 50..90 px above him, `FUN_004eff80`) passes, else 0x5e to Little John | the rider |
| 0x60 | 129 | the rider gets off |
| 0x65 / 0x66 / 0x6e | 185 / 188 / 184 | Little John (body carry, see below) |
| 0xa0 sub 11 / 14 / 15 | 186 / 182 / 199 | Little John's idles |

**PC dispatcher cases** [bin] (`0x496510`; Little John's `+0x5cc` = rider or carried body, rider `+0x254` = Little John):
- 180 (case 32, 0x497f1f): play 180, then posture 0xe and HUD event 0x16 (`FUN_005492a0(0x16, pc, 10)`).
- 181 (case 33): play 181, posture 1, HUD event 0x17. 182 (case 34): loop 182, posture 0xe.
- 199 (case 40, 0x498067): loop 199, posture 0xf; the rider faces Little John's dir − 8.
- 200 (case 41, 0x49865f): Little John plays 200 and drives the rider's sprite with 129 (`+0x1dc`, frame copied); at frame 3 the rider is put on `FUN_004f5e50`'s point (else Little John's feet), posture 1, detached; `+0x5cc` = 0.
- 128 (rider, case 19, 0x498141): Little John `+0x5cc` = rider; the rider faces him, is put on his feet position (`+0x24` copy), posture 0x10, Little John 0xf; the rider plays 128 while Little John's sprite is driven with **183**.
  On the first tick Little John's wanted direction (`+0xda`) becomes the one towards the rider (`0x498181..0x4981cb`); his
  sprite is frozen until 199 turns him one sixteenth per tick (`0x4980af`). The rider turns the same way to Little John's
  dir − 8 while he climbs (`0x4982a0`). Engine: `Actions::legup_turns` (v51).
- 129 (rider, case 20): rider plays 129, Little John driven with **200**; frame 3: rider posture 1, Little John 0xe, rider placed as in 200.
- 130 (rider, case 21): idle on the hands facing Little John dir − 8; posture 0x10 at the end.
- 131 (rider, case 22, 0x496c4a): detaches, sends Little John element 0x5e (→ 249), faces the jump target (`FUN_00587340(0x17)`), plays 131; at frame 3 the rider's height `+= 40` (`0x6774c8`).
- 132 (rider, case 23): the hop take-off from the hands.
- 249 (case 55, 0x4990cd): play 249, posture 1, HUD event 0x17.
- 201 (case 42, 0x4966ea) — WP-5 **[bin]**: `FUN_00468f40` (move-order picker, by the mover's posture `+0x3c`)
  turns any move of a PC in posture 0xf into 0xc9 = 201 (and `+0x88 |= 0x10`); posture 0xb (carrying) → 0xbb = 187,
  posture 10 → 0x10 (sneak). Case 0x2a: Little John walks with 201 (`FUN_005b86b0`), the rider is kept on his
  position (`FUN_00464530`) facing his dir − 8 and drawn with 130; each tick `FUN_0049ff70` re-checks the headroom
  and, without it, the rider gets element 0x26 with no damage (`FUN_005861c0(1, 0x26, rider, 0, 0)`) and the walk
  ends; on arrival posture 0xf again. Every part of a route is an element of its own and checks the posture when it starts
  (`0x46b045`: link kinds 0 / 4 / 5 door and stairs → mask 0x3041, posture 0xf allowed; kinds 1, 2, 3, 7 → upright
  only, so `0x4962fb` inserts 0x5e). He carries the rider through doors and up stairs, and sets him down at the foot of
  a ladder, wall or jump [bin]. Engine: `Scene::legup_walk` / `legup_route`, `legup_reach_link`, `step_base_walk`, gait override `legup::step_gait` (hook in `Scene::step`).
- 185–188, 184 are **not** the leg-up — WP-5 **[bin]**: PC accept element 0x65 → order 0xb9 = 185 (`0x494f99`),
  0x66 → 188 (`0x494fe6`). Case 0x24 (185, `0x4988da`): first tick links the body (`+0x5cc`), turns it to the
  carrier's dir − 4 and copies his frame; the body is drawn with **118 when the carrier has skill 25**
  (`FUN_0049d560(0x19)`), else **120** (the earlier note had this inverted); end → posture 0xb. 186 (case 0x25)
  119 / 121; 187 (case 0x26) walk, 119 / 121; 188 (case 0x27) 178 / 179, then `FUN_0049bb20(0xc, …)`. Skills
  [data]: only Little John (25) and MerryManC (26) have skill 25/26 — and they are the only owners of anims
  185–188. 184 = element 0x6e (from `FUN_004e0770`, mode 9). Engine: `legup::CarryAnims`, `Scene::carry_anims`
  (Little John / MerryManC lift at tick 0 with 185, hold 186, walk 187 even when running, put down 188).
- **Applied (`d3aca31`) [bin]**: since `0x490f10` / `FUN_00483500` offer take-body only to skill 25 / 26, Robin, Will,
  Tuck, Stuteley, Marian and MerryManA/B cannot carry bodies; `Scene::can_order(Carry)` requires skill 25 or 26
  (QuickActions and the context cursor follow it). Scripted carries (`RecordTakeCorpse` #63) bypass it. Mission
  check (review R33 M5) **[obs]**: no shipped script tests a carried or hidden body; the SCOT start flag for skill
  0x19 makes H02, H04, H10 and Tac21 require a carrier in the team (`IsTeamValid`, `26 → 25` equivalence, so
  Little John or MerryManC); `AreAllEnemiesInsideHS` (#231, H03, Str03; `0x571ef0`) only asks that every active
  soldier in the zone be dead / KO / tied, not moved.

**Who climbs** [bin]: Little John's context action `0x490f10` (a PC clicked on him): if he is in posture 0xe and the clicking PC has skill 0x16, that PC gets element 0x15 (walk to within 8.0 px of him), 0x1b (turn to him) and 0x5f. Anims 128–132 exist only for Robin, RobinTown, Will and MerryManA [data], the jumpers.

**Jump from the hands** [bin] (`FUN_0049dbc0`, posture 0x10): threshold 100 instead of 60. Up (Δh ≥ 100): 131, 26 (to 60 below the landing), 27, 18. Otherwise a hop: 132, 32 along the arc, 33. Δh < 100 in the up branch from the hands is unreachable code there (it would be 129 then 25).

**Leg-up ledges** [bin + data]: `FUN_0051e800` flags a PPPP jump end (`+0x39`) lying more than 40 above the other when either zone flag (`+0x9c`) is set; `0x51b870` lets a skill-0x16 PC onto a flagged end only from posture 0x10. In the shipped data [data]: Croisement02 (Emb05/07/09, S03, Tac02/06/19/21) link 0, a ledge 54 higher with no other way up; Nottingham PPPP jump 7 (S01, H02/07/09/12), 129 higher, with another way up via the wall when the gates are open. See [movement](movement.md) for the gate and jump checks. Nottingham also has a 138-unit ledge and Derby has two 110-unit ledges (S04/H03/Str02).

**Engine** [eng unless noted]:
- `Order::LegUp` (tag 21, `on_self`: armed by the slot, fired by any map click) → `Scene::order_legup`: stance 180 → 182 loop; again → 181. `slot_order`: item 10 → `Order::LegUp`.
- Click on Little John in the stance with a jumper selected (`Scene::legup_rider_for`, interact cursor in `game::context_cursor_with_modifier`, `main.rs` left click) → `Scene::order_legup_mount`: walk to within 8 px (sneaking when crouched, `0x490f61`), turn to him (0x1b), stand up (0x5f wants mask 1, `0x496147`), then 128 / 183 (synced, both 20 ticks [data]) → 130 / 199.
- A move order to the rider on the hands: path planned with `Caps::legup`; if it starts with a jump whose take-off is within 40 px (`LAUNCH_REACH`) and is not a drop, he jumps from the hands (`ClimbState::from_hands` → `climb::prepare`: 131 / 26 / 27 or 132 / 32 / 33, take-off 40 higher) and Little John plays 249. Otherwise 129 / 200 first, then he walks.
- A move order to Little John holding a rider: he walks with the rider (201, see above) as far as the first ladder, wall or jump; there the rider gets off, then 181, then he goes on [bin]. A second slot click: rider off, 181.
- A blow, KO, net or another order on either hero ends the leg-up on the spot (the rider stays on Little John's feet position).
- State: `ClimbState::legup` / `from_hands`, saved (save version 12).
- **Headroom [bin]**: `FUN_0049ff70` = `FUN_004eff80((x, y, z + 90), (x, y, z + 50), 1)` from Little John's
  position. On a vertical segment `FUN_004f0230` can only block by crossing a prism's bottom or top plane at a ground
  point inside its footprint (a segment wholly between the planes passes). Engine: `Prism::blocks_vertical`,
  `Scene::legup_headroom`; without headroom the rider stays and Little John drops the stance (181).

- **Get-off point [bin]**: `FUN_004f5e50(box, pos, layer)` runs up to 50 passes.
  Walls are the flag-2 edges (`FUN_004e99e0`) of bit-1 sectors that meet the box (`FUN_004ed070`) or cross the
  segment from the box centre to `pos` (`FUN_004ed370`). For each wall with `n·(pos−a) > 0`, every box corner with
  `d = n·(a−c) > −0.1` pushes the box by `(d + 1)·n`. The result is the box centre, or nothing after 50 passes.
  Caller `0x498560`: the box is Little John's mover box (`+0x94`) at his feet, `pos` the rider's feet; on success the
  rider **walks** there (`+0x80`, `+0x71` = 1). Engine: `legup::get_off_spot`, `rider_off` (placed on Little John's
  feet, then `order_move_into`); the box size (`nav.size`) and the wall-normal orientation are **[eng]**.
- HUD events 0x16 / 0x17: see the stance item mode under "Imitate a beggar" below (item 10 is one of the three).

### "Imitate a beggar" (Stuteley item 18) and "Spy" (Marian item 15)

**Item handlers** [bin]: `FUN_004e09d0` (item 18) queues element **0x61** on a PC not in posture 0x14 (cursor class
0x22 when armed); in posture 0x14 the click goes to `FUN_004ccad0` / `FUN_004cd600` / `FUN_0046bb80` (generic
click handling). `FUN_004e0bf0` (item 15) queues element **0x63** = 99 (cursor class 0x18).

**PC accept 0x494920** [bin]:
- 0x61 → `FUN_0046bcb0(8)` then **order 246** (0xf6). 0x62 → **order 247** (0xf7).
- 99 → `+0x14c` = **25**, then orders **251, 252, 253** queued together. 100 → order 253 alone.

**PC dispatcher 0x496510** [bin] (case index byte table at `0x49af1a + order`: 246 → 0x35, 247 → 0x36,
249 → 0x37, 251 → 0x38, 252 → 0x39, 253 → 0x3a):
- 246: play 246; at the end `FUN_0046bcf0(0x14)` (posture **0x14**, `+0x144` = 0x14), `FUN_00464630` (element 0xa1),
  HUD event 0x16 for item 0x12, `FUN_004a06e0(1)` (byte `+0xfc` = 1 on **coins** within 100 px: projectiles
  (`type & 3 == 3`) of vtable `0x678410`, whose constructor `0x4a7e90` sets `+0xb0 = 8`, spawned by the purse landing
  `0x4b9452` and by alms `0x48eab1`; `0x489b30`, the sight value of such an object, returns 0 when `+0xfc` is set, so
  guards ignore a beggar's coins) [bin] and `FUN_0048c620` (each soldier with intel ≥ 30 in states 0x49..0x51 gets
  `FUN_0048c700(pc, 5)`: the PC joins its beggar list).
- 247: play 247; at the end posture 1, HUD event 0x17 for item 0x12, `FUN_004a06e0(0)`.
- 251: play 251; at the end posture 1 / movement state 0x11, HUD event 0x16 for item 0xf.
- 252: while `+0x14c` counts down (set to 25 on the order's first tick, byte `+0x148` [bin]) loop 252. At 0: for every world
  object (`+0x48dc`): blipped (`+8`) civilians (`type & 0xf == 4`) or soldiers (`type & 3 == 3`) within 750 (`FUN_004a05f0`:
  `dx² + (1.7434·dy)² + dz² < 562500`, no line of sight) get vfunc +0x34 (UnBlip); targets (`type & 0xf == 9`) in range
  get `FUN_004bc3d0`: if flag 0x200 is set (and `DAT_006c0691`), clear it and fire `ActivatedByListenable`
  (`FUN_00403ed0`). Then the order ends (253 follows).
- 253: play 253; at the end posture 1, HUD event 0x17 for item 0xf.

**Cancel** [bin]: `FUN_004dce20` (item mode cancel, by PC `+0x500` = active item mode): mode 0x12 in posture 0x14 →
element 0x62; mode 0xf with `+0x144 == 0x11` → element 100; mode 10 in posture 0xe/0xf → 0x5e (leg-up); mode 1 in
`+0x144` 4/5 → 0x20.

**AI side** [bin]:
- `FUN_00485990` ("is a beggar"): civilian kind 4, or a PC in posture 0x14. Used only by `FUN_0043a220` (seek search
  registers beggars) and `FUN_00488870` (prunes seen-list 5). Intel ≥ 30 searchers look at a disguised PC for **100**
  ticks (`0x4280cb`; 50 for real beggars). `0x428143..0x4281f3` separates a civilian (state 0x51) from a PC.
  A bow user (`0x42c9a0`) posts 0x62 to remove the disguise (`0x428241`), enters (4, 0xb0) and fires
  (`0x445180`). A melee guard enters (4, 0xa0) via `0x42821b` → `0x42bb7c` → `0x42ff55`.
- `FUN_00488f60` kind 0 (enemy observer, PC target): when the value is > 0 and the PC's current order is 0xf6 / 0xf7,
  the observer's byte `+0x7e4[class offset]` is set ("saw the change"). Its only other reader found is `FUN_0048e670`.
- Bounded negative [obs]: `FUN_00488f60`, `FUN_00489680` (sight test; it skips postures 0x15..0x17, not 0x14),
  `FUN_00488b80`, `FUN_0048f110`, `FUN_00432f80` and the VIEW branch of `FUN_0042e450` have no posture-0x14 test; a
  byte search for `cmp [reg+0x8c], 0x14` finds only `FUN_00485990`, `FUN_004dce20` and two UI functions.

- **Where the disguise works [bin]**: in `FUN_00488f60` kind 0, after the PC's value is computed and
  only when it is > 0 and the observer's byte `+0x7e4` is clear (`0x48912f..0x48917c`), the PC's current order
  (`+0x134 → +0x24`) decides: **0xf2 (242) → value 0**; 0xf6..0xf7 (246 / 247) → `+0x7e4` = 1. The byte is never
  cleared (its only other reader is the alms test `FUN_0048e670`). Order 242 is posture 0x14's idle: element 0xa1 at
  the end of 246 → idle element 0xa0 with sub = posture (0x14 → `0x494ab7` queues order 242; Little John's 0xe /
  0xf idles 182 / 199 follow the same rule). Dispatcher case 50 (`0x49ab05`) loops anim 242 (Stuteley's one-frame
  begging pose [data]) and calls `FUN_004a0670` each tick.
- **Alms (`FUN_004a0670` → `FUN_0048e670` / `FUN_0048e870`) [bin]**: the first actor of list `+0x495c` that passes
  `FUN_0048e670` gives: not yet given (`+0x652`), main state DEFAULT (1), not a soldier (`type & 0x1f != 0x14`,
  i.e. civilian), purse `+0x4f0` ≥ 200 (loaded from `OILE` `wealth` at `0x4705f3`, or set by scripts via
  `SetProperty(_, 1, val)` at `0x5723ba`), walking (`pos != dest`), has not seen the change (`+0x7e4`), same walk
  area, `(passer.pos + 20 * forward(passer.dir)) - beggar.pos` within Chebyshev distance ≤ 70 (`0x5fc700(1.0)`) and
  direction within ±1 of `beggar.dir`. He pays 10 (`+0x4f0 −= 10`, `+0x652` = 1) and tosses a coin (`+0xb0 == 8`,
  solver height 1.0 / gravity 0.1) with `+0xfc` = 1 halfway to the beggar (falling back to `passer.pos + 5 * forward`
  if unwalkable). A PC picking up any ground coin (`+0xb0 == 8`, `0x497a07`) receives +10 gold (`0x450b60(1, 10)`).
  `FUN_004a06e0(flag)` sets/clears `+0xfc` on all coins within Chebyshev distance `< 100.0` (`0x67755c`) when entering
  (end of 246) or leaving (end of 247) posture 0x14; `0x489b30` gives `+0xfc != 0` coins sight value 0 so guards
  ignore them.

**Data** [data]: Stuteley's `.rhs` has 246 (16 ticks) and 247 (12 ticks) and no disguised walk/idle; Marian has 251
(11), 252 (one frame), 253 (11). Stuteley carries item 18 in 35 missions, Marian item 15 in H09 and Sherwood. **No
shipped mission has a target with flag 0x200** (`ActivatedByListenable` appears in one script). Across the 39
shipped missions, 10 of 427 `OILE` civilians have nonzero `wealth` (5 with 25, 5 tax collectors with 1500–4500).

**Engine** (`engine/src/actions/disguise.rs`, `engine/src/actions/items.rs`, `engine/src/world/bonuses.rs`, `engine/src/formats/actors.rs`):
- `Order::Disguise` (tag 22) / `Order::Spy` (tag 23), both `on_self`; `slot_order`: item 18 / item 15.
- Disguise: 246 → idle 242 (`Scene::is_disguised` = posture 0x14) → right-click the active slot for 247 [bin].
- Guards and civilians skip a disguised hero in their sight meters unless they saw him change
  (`ai::perception::disguise_hides`, `note_disguise_change`; `Disguises::witnesses`) [bin].
- Civilian money (`OILE` `wealth` → `Actor::wealth` → `Npc::money` / `Entity::money`, synced back via
  `Actions::npc_money_deltas`), beggar alms (`Scene::step_beggar_alms`, `Disguises::alms_given`, `launch_alms_coin`),
  coin `+0xfc` (`Placed::beggar_ignored`, `Scene::set_beggar_coins`, filtered in `Scene::seen_items`), and hero
  10-gold pickup of dropped coins (`BonusSystem::spawn_coin_drop` / `remove_coin_drop`, pooled `ALMS_COIN_POOL` coins
  for `ITEM_BEGGAR` **[eng]**) are implemented and saved [bin].
- Disguised heroes join the intel ≥ 30 beggar inspection (`Ai::scan_visible_beggars`), 100-tick look
  (`IDENTIFY_DISGUISED_TICKS`) and weapon-specific combat above [bin]. Inspection alone does not write
  the witness byte (`0x48912f`).
- [bin] For orders requiring upright posture, including moving and crouching, `0x496377..0x496386`
  forces 0x62 → 247 (`0x49507d`) from posture 0x14 unless the mask allows it. For listening (stance 0x11),
  `0x46b558` → `0x46b708` forces 253 when standing with inner mask bit 1 and without 0x4000.
  Damage 0x26..0x2c bypasses the queue (`0x47565c`). `0x483d90` uses fall 46 from disguise.
- Spy: 251 → 252 for 25 ticks → scan → 253 [bin]. The scan fires `TargetEvent::Listen` (`TargetSystem::on_listen`,
  one-shot, clears 0x200) → `ActivatedByListenable`, and `ScriptRuntime::spy_unblips` unblips civilians/soldiers
  within 750 [bin]. A move during listening plays 253 then walks (`0x46b708`) [bin].
- **Stance item mode (HUD events 0x16 / 0x17) [bin]**: the PC dispatcher posts `FUN_005492a0(0x16, pc, item)` when
  246 (item 18, `0x49aa07`), 251 (item 15, `0x49ab5c`) and 180 (item 10, `0x497f64`) end, and 0x17 when 247
  (`0x49aab6`), 253 (`0x49abed`), 181 (`0x497ff0`) and 249 (`0x499118`) end; for a PC that is not selected
  (`0x49b580`/`0x49b590`) the end of 247 / 253 / 249 calls `FUN_0049d680(0)` instead. HUD handler `0x5460c0` (msg
  category 2, index bytes `0x546f88`): **0x16** (`0x54622f`) refuses an item whose per-slot flags `+0x508` /
  `+0x50b` are set; a PC that is not selected only gets its own mode `+0x500 = item` (`FUN_0049d680`, also lights
  its portrait slot `0x5d9700`); a selected one with others selected first gets msg 0x12 (mode 0) and 0xd (select
  only him, `0x4dc331` → `0x4dbf20`), then the HUD mode `+0xa2 = item`, and the map controller (`0x4dc2c0` case
  0x16 → `FUN_004dcfd0`) sets `+0x500 = item` on every selected PC, first cancelling (`FUN_004dce20`) a PC whose mode
  differs unless planning (HUD `+0x20`). **0x17** (`0x5463f8`) clears `+0xa2` when it equals the item; the
  controller then runs the cancel on the PC (a no-op once the stance has ended) and clears `+0x500`.
  The cancel `FUN_004dce20` (by `+0x500`, index bytes `0x4dcfb0`; skipped with melee opponents `+0x268`): mode 1 with
  `+0x144` 4/5 → element 0x20; 10 in posture 0xe/0xf → 0x5e; 15 with `+0x144 == 0x11` → 100; 18 in posture 0x14 →
  0x62; then `+0x500 = 0`. Selecting (`0x4dbf20`): with more than one PC selected afterwards, every selected PC's
  mode is cancelled and msg 0x16(0, 0) disarms (`0x4dc0d1..0x4dc12d`); with exactly one, `0x16(pc, pc+0x500)`
  re-arms his own mode (`0x4dc131`). While in the stance the item handlers (`FUN_004e09d0` posture 0x14,
  `FUN_004e0d80` postures 0xe / 0xf) pass clicks to the generic handlers (`FUN_004ccad0`, `FUN_004cd600`,
  `FUN_0046bb80`). So the mode is exactly "in the stance": 246's end to 247's end, 251's end to 253's end, 180's
  end to 181 / 249's end.
- **`FUN_0048c620` [bin]**: at the end of 246 every soldier (`+0x4d2c`) with intel ≥ 30 whose state
  (`+0x4b0` in the class block) is `0x49..=0x51` gets `FUN_0048c700(pc, 5)` (list 5, the beggar sight list whose
  meter is sight-gated by `FUN_00488f60`), at once instead of at his next registration.
- **`+0x148` [bin]** is the "first tick of the current order" byte: set when a new order starts (`0x464390`,
  `0x4645fd`, constructor `0x4630e6`), cleared at the end of the human tick (`0x46443f`); read through
  `0x49b4e0`. Case 252 (`0x49ac34`) resets `+0x14c = 25` on its first tick, so the listen lasts 25 ticks from
  252's start whatever 99's accept stored. The engine counts `LISTEN_TICKS` from the `Listen` phase: the same.
- Engine: `Scene::item_stance` (disguise `Held` / `Off`, spy `Listen` / `Up`, leg-up base after `Raise`) is the
  derived mode, not saved; `Hud::sync_action_slots` shows that slot armed. `Session::sync_item_stances` (each
  frame): a hero entering a stance while selected with others is left selected alone; a new selection of more than
  one hero cancels the stances of the selected (`Scene::cancel_item_stance` = `FUN_004dce20`: 247 / 253 / the
  leg-up's 181 or rider off); arming another item on a selected hero in a stance cancels his (not while planning).
  Map clicks during a stance are ordinary clicks (the slot is not `Session::armed`).
- **Stance slot controls [bin].** `0x48fa30` constructs mode 0x16 with the item and a separate
  0x16 with item 0 (`0x48fb1d`). `0x48fd73..0x48fda3` and `0x5d7d74..0x5d7da4` install
  the item message at button `+0xd4`, null at `+0xd8` and the zero-mode message at `+0xdc`.
  The button's active flag is `+0xcc` (`0x5d9700`). Repeated left press goes to `0x5daa89` via
  `0x5dad0b` and finds the null message. The hotkey sends the same item (`0x5461f2`), skipping
  cancellation at `0x4dd0fb`. Right press (flag 2, `0x5f4680`) clears the active button and sends
  mode 0 (`0x5dad62..0x5dad82` → `0x5dab08`), invoking `0x4dce20` outside planning.
  Messages 0x23 / 0x24 occupy `+0xe0/+0xe4` and select element 0x67 parameters 1 / 5 (`0x4dc8a9`).
- `Ai::register_new_disguises` (`FUN_0048c620`) queues a disguise held since the previous tick on
  searching intel ≥ 30 soldiers in sub-states `0x49..=0x51` that see him, before their 4-tick beggar scan.
- Saved: `Actions::disguise` (including `alms_given`), `Placed::beggar_ignored`, `Projectile::beggar_ignored`,
  `Actions::npc_money_deltas`, and dynamic coin drop bonuses in `world.bonuses`.

### 8b. Bush hiding, orders 134–137

- **Dispatcher** [bin]: PC dispatcher `0x496510` (jump table `0x49ae18`, index bytes `0x49af28[order − 0xe]`):
  134 → `0x497289` `FUN_005b8050(order, 0x86, 1, 0)` (looped pose); 136 → `0x49729f` (looped); 135 and
  137 → `0x4972b1`: play once, then idle (`FUN_0046bcf0(1, 0)`) and post mission message `0xf`
  (`FUN_005c8120`).
- **Anims** [data]: 134 one frame (about to dive), 135 5 frames / 17 ticks (dive in), 136 one frame (inside),
  137 5 frames / 8 ticks (come out). Missions start some merry men in 134/136 (ambushes).
- `0x4bcec0` is the **wasp** tick (projectile kind 0xa, vtable `0x678a0c`, 20 spawned
  by the nest kind 0xb at `0x4be0e0`, targets soldiers `type & 0x1f == 0x14` in `FUN_004bcba0`); its element `0x89`
  goes to the stung soldier. Nothing flushes a PC out of a bush [bin].
- **Ambush postures [bin]**: the spawn code (`0x492251`, `0x4a1424`) runs `FUN_004a1450(start action)`:
  134 → posture **0x15**, 136 → posture **0x16** (+ mission message 0xf). `FUN_00489680` returns 0 for postures
  0x15..0x17, so a hero or merry man the mission starts in 134 / 136 is unseen by every observer, at any distance,
  until he leaves the pose (135 / 137 end in posture 1; a move order changes it). No order case sets 0x15 / 0x16.
  Engine: `Scene::ambush_posture` (134 / 136 while not crouched) → visibility 0 in `Ai::visibility`. H01 and other
  missions start Robin in 134, so he is unseen until he moves.

- **Engine** **[eng]** (no player-side trigger exists: no order case sets 134..137 for a PC, see above): a crouched, free hero idling on a `BUSH`
  spot dives in (135, then 136). A new move order keeps the pose (`Mover::follow`) and `Mover::step` first
  plays 137 on the spot (`bush::exit_before_move`), then walks. Poses set by the mission (not crouched)
  walk off directly as before. The state is the anim, so nothing is saved. AI side: `notes/ai.md`
  (guards and bushes).

### Shield transitions and sword daze
- **Shield and leg-up [bin].** `0x475a48..0x475a55` checks inner stances 0xc..0xe. A request
  for bit 1 without 0x200 forces 0x6b → 173 (`0x49580c`). The normal approach to the hands
  (`0x490f70`, `0x490ffc`) uses walk mode 6, whose mask 0x2a3 permits the shield (`0x46af11`).
  Mount 0x5f (`0x491099`) requires mask 1 (`0x4960f0..0x496150`). The rider lowers the shield
  at the base before 128, whether he walked there or started beside it. The self items 0x5d,
  0x61 and 0x63 also request mask 1; a crouched hero stands up first (`stand_up_first`). [eng] No shipped shield bearer has these items. The engine
  defensively clears the shield on such a combination.
- **Crouch while walking [bin].** `0x46ba05` calls the current element's `+0x20`. The move handler
  `0x5890c0` changes modes 6 and 10 to 0x10 and rewrites pending gait orders (`0x58921d`).
  [eng] The viewer switches gait and clears shield state in place. From standing, a fresh 0x4d
  (`0x46ba6c`) requests mask 7 (`0x46b01e`) and queues 173 (`0x475a48`) before crouching.
- **Sword-stance knock-down daze [bin]:** `FUN_00483d90` (sword posture, order 0x13d) queues get-up 0x6e (110) and then **0x67 (103) when the KO meter `+0x1c8` > 40** (`0x483f1e..0x483f77`; `sword::DAZED_KO_METER`), checking `+0x1c8` at the fall (`0x483f2a`). The engine plays 103 when 110 ends (heroes: `rising = 103`, still floored, cannot act; NPCs: `recover_at` held, knock grace after it) and reads the meter at the fall, after the blow's KO points, and only when a get-up is queued (`0x483e8a`) [bin] (`Actions::dazed`, save v54). The crouched branch of `FUN_00483d90` (postures 10/20/22 → `0x483ee0`, order 0x13e) queues **no** get-up (`0x483ee0` jumps to `0x483e27`); the engine's 46 → 49 pairing comes from `FUN_00474d60` only **[bin]**.

### Bow shots and target rules as Game.exe has them (`actions/flight.rs`)
Coordinates are `(x, ground y, z)`; the screen shows `y − z`.

**Direct or arc (`FUN_0047b760` → `FUN_0047b8a0`) [bin]**
- Ground vector between the shooter's point (`FUN_00479430`) and the target's aim point, y × 1.33, in range while
  `|v| < range`; a shooter whose point is Δz **higher** gets `+ tan(0.3) · Δz`. Nothing is taken off uphill.
- Arc when the plain 3D distance exceeds the direct range (`FUN_004504b0`) **or** the line from the launch point of
  anim 93 to the aim point + (0, 0, 1) meets an obstacle that has both the sight and the projection flag
  (`FUN_004eff80(…, 3)`). A blocked line never refuses the shot.
- Arc = order 90 (raise the bow), then 94 (`FUN_00472070` case 0x23, `0x472b88`). 94 is a standing pose [vis]: there is
  no crouched shot, a crouched archer gets up first (18). The old notes called 94 "crouched".

**Aim points [bin]** (height over the feet)

| | standing | rider | crouched | lying / tied / netted | on Little John's hands |
|---|---|---|---|---|---|
| arrows `FUN_00479320` | 25 | 30 | 10 | 5 | 65 |
| apples, stones, wasps `FUN_00478c20` | 45 | 60 | 25 | 5 | 85 |

**Flight [bin]**
- Launch (`FUN_0047bb60`, `FUN_004795f0`): the `.rhs` group point of the shot, z + 40 (93) or + 50 (94).
- Solver `FUN_004b4260`: one step → `v = Δ / 2`; N + 1 steps → `v = Δ · 0.5 / (N + 1)`, `v.z += N · g · 8.01`
  (g 0.1 direct, 0.9 arc). Lead: `v += 2 · target velocity`, the velocity of that moment, for arrows at any character
  and for apples / stones at NPCs.
- Path `FUN_004b44b0`: segments of 4 ticks, `p += 2 v`, `v.z −= 16.02 · g`, at most 50; each is clipped by the
  projection obstacles, the carts and the ground (`FUN_004f0fd0`). So walls stop arrows, and an arrow that misses flies
  on past the aim point. (`+0x135`: a PC's forest shot at a `BOOM` target ignores obstacles.)
- Hit test per tick (`FUN_004b82e0` → `FUN_004b7b30`): any character but the shooter whose aim point lies within 15 of
  the flown line and within one step; never postures 3, 7, 0xc, 0xd, 0x11, 0x12, 0x16 (down, netted, tied, hidden). An NPC's arrow skips
  civilians and its own side.

**Effect of a hit (`0x4a68e0`, then vfunc `+0x10c` = `0x4a18c0`, civilians `0x4859b0`) [bin]**
- Full armour (vfunc `0xf8`: the bosses): the arrow flies through.
- Own side: the arrow stops, no wound (civilians: flies on); a PC's arrow on Hard wounds anybody.
- Otherwise wounded if `swordprofile +0x14 < rand() % 101`, else the arrow is turned aside and drops (`FUN_004a6b80`).
  `+0x14`: foot knights and riders 100 (**arrows never hurt them**), halberdiers, lancers, officers 10, swordsmen and
  archers 0. Damage `0x4502e0(is_arc)`.

**Who an order accepts (`FUN_0047ac90`, PC `0x49c680`, vtable `+0x108`) [bin]**

| order | target |
|---|---|
| 0x23 shoot | enemy soldier, not down / tied / netted, not in full armour |
| 0x56 punch, 0x73 strangle | enemy, no rider, no full armour; strangle no civilian, punch of civilians only the sheriff's (`notes/ai.md`). Nothing asks for an approach from behind |
| 0x32 sword | a boss in full armour only by Robin (`PC +0x5f5`, profiles RobinHood / RobinTown, `0x48f280`) |
| 0x45 finishing blow (rounds 47, 48) | knocked-out soldier, no full armour; loose or tied |
| 0x57 heal | `0 < health < 100`; 0x69 eat: own health < 100 |
| 0x58 apple, 0x59 stone | enemy soldier; stone: no full armour |

Engine: `flight.rs`, `Scene::can_order`, `can_grapple`, `target_in_bow_range`. Choices **[eng]**: with several characters in
reach the one aimed at is taken first, then the nearest (Game.exe: the last of its list); shields: see the shield box. See BOOM below. Arrows in flight save their velocity (mission
save v26).

### Throws, `BOOM` shots, water, empty quivers

**Refusals (`FUN_004dd410` cursor, `FUN_004d9700` click) [bin]**
- Bow and throws are refused while the thrower's area is a building (bit 13) or a ladder / climbing wall (bit 9,
  area `+0xf0` 2 / 3; stairs are fine). These are the only "no shooting" areas of the shipped levels [data].
- Purse (mode 4), net (0x11): the cursor must be on a walk area, not on a door sector (bit 12), ladder or wall, within
  `FUN_004a16c0`. The purse also needs its trajectory to end on a walk area (`+0xde != -1`, set in `FUN_004b44b0`): the
  ground layer, or the layer of the obstacle it falls on if that has one (`+0x00` bit 2). So a wall in the way, a roof or
  water refuses it. Wasps (0x13): range only. Apple (0xb), stone (5): a target and range. No other throw is refused for a
  wall: the missile meets it.
- Cursors green / red: purse 0x64 / 0x65, heal 0x69 / 0x6a, strangle 0xa9 / 0xaa, ale 0xab / 0xac, net 0xad / 0xae, wasps
  0xaf / 0xb0, apple 0xb1 / 0xb2, stone 0xb3 / 0xb4, mode 9 (element 0x6e, `0x4de518`) 0xb6 / 0xb7, knock out 0x5e / 0x5f.

**Flight (`FUN_004b4260`, `FUN_004b44b0`) [bin]**
- Throws leave from the `.rhs` point, 25 over the feet (`FUN_00479430`). Gravity: apple 0.8, stone 0.1, purse 0.2, coin 0.1,
  net 0.6, nest 0.5; the rest as for arrows.
- Stones, apples, purses, coins and arrows stop at the first projection obstacle. Net and nest bounce (`FUN_004f3510`),
  damped 0.1 / 0.1 and 0.3 / 0.33 (horizontal / vertical), and rest on the ground once `v.z + g <= 0`, on a roof below speed 5.
- Material 5 (water): splash effect 0xb, sound 0x1d6 (470), noise type 0, and no landing effect (`FUN_004b8860(.., 1)`).
  Material 8 (void): gone in silence. Water zones: H01 H02 H04 H05 H07 H09 H10 H12 S01 S02 S03 S05 Str01 Str03, Sherwood and
  some forests; voids: H03 S04 Str02 [data]. Obstacles never have material 5 / 8 themselves [data].
- Hit order per tick (`FUN_004b82e0`): shields, characters (`FUN_004b7b30`), `BOOM` targets (`FUN_004b8000`: arrow flag 1,
  stone 0x20, apple 0x40). In H07 the man in the pillory stands on his own apple target, so he is hit, not the target.
- A PC's missile passes a PC behind a raised shield (`+0x144` 0xc..0xe). A spent apple bursts with anim 197 (`FUN_004a6510`).
- Impact sounds are the vfunc `+0x74`: arrow none (0x1fe is never reached), coin none (`0x4b8da0`), purse 506 (`0x4b9200`) plus a burst by ground material (`0x4b9706`), apple 509 (`0x4a6370`), stone 508 (`0x4ba970`). 470,
  used before for hits on people, is the splash.
- Net capture `FUN_004b0e50`: 3D distance < 40 to the end of the trajectory. Coins `FUN_004b9220`: up to 7 tries for a spot
  with a free straight line, else on the spot. Wasps `FUN_004bc660`: 10 headings with a 7-tick probe
  (`FUN_004eff80(.., 1)`), then the wasp dies.

**Arrows at `BOOM` targets (`FUN_0047bb60`) [bin]**
- Aim point `FUN_004bb180`: the record's point plus half the frame height. Point `FUN_004bb820`: `z >= 0` gives
  `(x, y + z, z)`, else it is lifted onto the obstacle `sight_area`. No lead, no scatter.
- Range from the shooter's aim point (feet + 25) to the target's own point, downhill bonus `tan(0.3) * dz`, doubled in
  the forest. Arc when too far for a direct shot, or (town only) when the line is blocked.
- In the forest the arrow ignores obstacles (`+0x135`), in town walls stop it. Town targets: H01 T0-T3, H07 T1 T4 T5,
  H12 T1 T2, S04 T7, Str02 T2. All 122 targets in missions starting with an archer have a walkable firing spot.

**Empty quivers (decision 0x14, `FUN_00433680`) [bin]**: `notes/ai.md`, engine `ai::archery`.

Mission save v27: `Flight` (gravity, free, steps), world points of wasps and nests, `Splash`, quivers.

- **Shot arrows cannot be taken back** (`0x4a6cb0`) **[bin]**: with its flight used up and not moved since the last
  tick, the arrow clears `+0x12` and is gone. Arrow bundles are separate items.
- **Teammates** (`FUN_004b7b30`) **[bin]**: a hero's arrow hits other heroes and allies on its way, except heroes
  with a raised shield. **[eng, user choice]**: one within `DODGE_RADIUS` (150 ground px) of the shooter lets a
  hero's arrow pass, unless he is the target (`Scene::lets_arrow_pass`). Civilians and enemies are hit as before.
- Killing a KO victim creates a new body for guards (see [AI](ai.md)).

- A hero walking up to shoot does not end his walk midway on stairs or a ladder: his height, and so the range,
  still changes there **[eng]**.

### Healed and woken heroes, tie-up, nets and ales on the ground

**0x16 / 0x17 are barks [bin].** PC vfunc `+0x104` is `0x49bfd0`, the remark function (vtable `0x677dfc`): E22 "healed",
E23 "woken". Nothing is played on the body. The tables of §1 use vtable bases 8 lower (`0x677df4`), which hid this.

**Element 0xa1, `FUN_00464630` [bin]** = "play the idle of the posture you are in" (PC accept `0x494983`, human accept
`0x4720f7`, tables `0x474768` / `0x474740`; `+0x5c` = 9 is its priority class):
- 3 lying: KO flag `+0x1ce` set → 48 / 108 / 115; clear → **get-up 49 / 110 / 117** (unarmed / sword / bow, by `+0x40`);
- 7 carried → 119 / 121; 0xc → 47 / 106 / 113; 0xd → 45 / 109 / 116; 0x11 → 324 (netted); 0x12 → **219** (tied); 0x18 → 270.

So a woken hero gets up as after any knock-out, and a healed hero on his feet plays nothing. The engine already did this; now
tested (`healed_or_woken_hero_only_gets_up`).

**Tie-up [bin]**
- Context action `FUN_0048be40` on a body, first match wins: loot (skill 23, `0x48c065`, element 0x55), finishing blow
  (skill **29**, `0x48c1c4`, element 0x45, reach 40; soldier, no full armour), tie-up (skill **27**, `0x48c243`, element
  0x72), then revive / take body (`FUN_00483500`). Tie-up: KO flag and posture 3 only, so civilians and bosses in full armour too.
- Skills [data]: 27 Tuck, Stuteley, MerryManA; 29 Will, MerryManB. Anim 240 exists for exactly the first three.
- Element 0x72 → order **240** (`0x495cfa`) → PC dispatcher case 0x30 (`0x49a607`). Reach = length of the 240 group's `point`
  (`0x48c281..0x48c349`); within 40 at execution (`0x49cf79`: squared distance against 1600), checked again at the key frame.
- Key frame: posture 0x12 on the victim, NPC bark 0x20 when he is a soldier, element 0xa1 → 219 (one frame, looped).
  Tuck 43 ticks / key 33, Stuteley 70 / 55 [data].
- Element 0x45 → order 100 (`0x474016`; case 0x1b `0x477073`): at the key frame element 0x4a, which takes the victim's whole
  health. The old notes took it for the tie-up.
- Engine: `Order::Tie` plays 240 and needs skill 27 (**Robin, Will, Little John and Marian cannot tie**). A plain right
  click ties when there is nothing to loot; Shift still works.

**Nets and ales stay [bin]**
- Net update `0x4b0a90` always returns "alive": empty → 195, torn 224 → 225 (tables `0x4b0e2c` / `0x4b0e14`), with no timer.
- Cursor `0x4b14a0`: a landed net can be picked up by a PC with item 17. Order 169 (human case 0x31, `0x47834d`): at the key
  frame the net plays 223 (torn: 226) and slides to the taker for 8 ticks (`+0x14c`), then it is removed, its victims are
  freed (`0x4b1270`) and a PC gets one net back (`+0xe8(0x11, 1)`, `0x47854c`).
- Ale (update `0x4a6060` = its active flag): until a soldier drinks it, or a hero with the ale slot and room picks it up
  (`0x4b26a0`, `FUN_004b2420`; element 0x54 → order 126, 248 crouched). It is put down at the group `point` (WP-8).
- Wasps' nest (`0x4be1a0`): lies for good, only its sound ends with the last wasp; not clickable. The landed purse is removed
  (`0x4b970f`), as in the engine.
- Engine: empty / torn nets and ales are dynamic bonuses (kinds 6 and 3, `BonusSystem::spawn_item_drop`), so hover, click,
  walk and saves work as for coins; no save change. Extra pool sprites for charges found in the mission [eng].

### Finishing blow, taking nets, bending down

Cursors over a body, `FUN_0048c380` [bin]: scroll held → `0xf8`; money and skill 23 → `0x70`; skill 29, posture 3 → `0x41`;
skill 27 → `0x66`; else `0x4837f0`. Engine: the finishing blow asks for Ctrl and shows `ui/dagger.rs`
[eng, user choice].

**Finishing blow [bin]**
- Trigger: the plain context click, no modifier, with one character selected. The cursor test `0x48af40` case 3 and the click
  `0x48be40` share the order loot (skill 23) → finishing blow (skill 29) → tie-up (skill 27) → revive / take body. Nobody has both
  29 and 27 [data], so for Will and MerryManB a plain click on a loose knocked-out soldier kills him once there is nothing (they
  could take) to loot.
- Target: KO flag, alive, posture 3, `type & 0x1f == 0x14`, not blipped, no full armour (`0x48c190..0x48c1c2`), and not of the
  player's side (vfunc `+0x130 != 0`, cursor only). The check during the order (`0x47ac90` case 0x45) also takes posture 0x12
  (tied) and wants him within 45 (squared 2025); the walk goes to 40 (`0x48c20b`). Marker icon 0xb.
- Order 100: Will 15 ticks / key 10, MerryManB 17 / 13 [data]. At the start he turns to the body (`0x4770b5`); at the key frame
  (`0x47708f` check again, `0x477166`) element 0x4a: damage = the victim's health (`0x4737fe`), by the hero.
- Effects: soldier vfunc `+0xbc` (`0x4a5a00`) scores +50 like every kill; the body counts as dead, not spared, in the end tally
  (`FUN_004e3260`: no +70, fewer recruits). No experience. No noise and no cry (`0x48ec70` is silent while the KO flag is set),
  no death fall: he stays as he lay (posture 0xd).
- Engine: `Order::Finish`, `Effect::Finish`. With Shift the click still asks for the tie-up. The spoken answer to the order is
  shared with tie-up [eng]. The context dispatcher creates distinct elements 0x45 and 0x72 (`0x48c1ed`, `0x48c270`) [bin].

**Bending down (element 0x54, `0x49529a..0x4953b6`) [bin]**
- Every pickup of a PC (bonus, coin, ale): order 126, crouched (posture 10) 248; the item is his at the key frame (`0x49795b`).
  A thrown net (type 9): order 169, standing; heroes have no 169 [data] and play 126 (`0x47839b`).
- Engine: `Scene::start_pick_up`, `Effect::PickUp`, for all bonuses, so they arrive 5..18 ticks later than before. Scrolls are
  unchanged.

**Taking a net (order 169, human case 0x31, `0x47834d`) [bin]**
- Key frame: the net plays 223 (torn 226) and slides toward the taker's hands, 40 px (torn 7) over the length of the anim per
  tick (`0x47847f`, `0x4784c5`), for 8 ticks. Then (`0x478525..0x478554`) the net is removed, the victims are freed (`0x4b1270`:
  posture 3, `FUN_00464630` → get-up 49, event 0x1e) and a PC has one net more.
- With somebody in it: in the plain mode the cursor passes over a man under a net (no KO flag; no loot while `+0x23c != 0`), so
  the click reaches the net (`0x4b14a0`). Engine: `Scene::net_to_take`, `game::net_under`: a plain click of Stuteley on a netted
  soldier or comrade takes the net; others act as before.
- Soldiers (`0x427937..0x427b38`, state (3, 0x70)): at the netted comrade, 4 × element 0x55 without a target (order 122, 17
  ticks each) and element 0x54 on the net; **no timer** (the 30 ticks of the older notes were wrong), event 5 ends it: net
  still there → again, comrade out cold → he is woken. So he is free about 87 ticks after the rescuer's arrival
  (engine: `npc_take_net_off`; the old kneeling 158..160 is gone).
- Mission save v31: `NetItem::taker` / `slide`, `Order::Finish`, effects `Finish` / `PickUp`.

- QuickAction markers: take body 0x27, revive 0x28, loot 0x33 (the icon argument of `FUN_0049ffe0` in `0x48be40` / `0x483500`).

### Path planning
- **Mid-crossing path planning (`Mover::plan_from`)** in `actions/mod.rs`: `walk_left` / `resume_walk` (hit/knockdown resume) and `approach` / `approach_to` (combat/action approaches) plan from `m.plan_from()` (the landing end of an active door/ladder/jump crossing) and `advance_hero` waits for `m.climb.transit` to finish before starting `Step::Play`, preventing mid-crossing orders from warping back across walls or areas.
