# Actor Voice Barks / Exclamations

Clean-room loader and bark selector for `DATA/Sounds/Exclamations/actor*.dat`,
`actors.res`, and `2047/data/Sounds/Exclamations/**/*.wav` (`engine/src/audio/barks.rs`).

Confidence tags: **[bin]** / **[obs]** observed in `Game.exe`, **[data]** verified byte-exact across all
34 `.dat` files and 1,362 `.wav` files, **[eng]** clean-room engine design.

## 1. Binary `NEUF` `.dat` format [obs] [data]

Loader in `Game.exe` around `0x5acd50`–`0x5ace50` checks `"NEUF"` (`0x5acdb8`) and version `1`
(`0x5acdfc`), then looks up `res_id` in `actors.res` (`0x5ace41`) **[obs]**. Every `actor<CODE>.dat`
file is little-endian with **no trailing bytes**:

```
offset  type            field               notes / certainty
0x00    char[4]         magic               "NEUF" [obs][data]
0x04    u32             version             1 [obs][data]
0x08    u32             res_id              WAVE entry ID in actors.res (2_000_000..=2_000_033) [obs][data]
0x0C    u32             situation_count     14 (VP), 28 (CV), 32 (PC), or 78 (SD) [data]
0x10    situation_count × {
            u32         variant_count       >= 1 across all 34 files [data]
            u32[variant_count] indices      0-based indices into WAVE entry's path list [data]
        }
```

Round-trip verification (`NeufTable::parse` → `NeufTable::to_bytes`) matches every byte of all
**34 / 34** shipped `actor*.dat` files **[data]**.

## 2. Bark categories, file sizes, and actor code mapping [data]

`BarkCategory` is determined by the 2-letter prefix of the 4-character actor code (`profile.cpf`
field `code`, `actor<CODE>.dat`):

| Category | Prefix | Files | `.dat` size | Situations | Variants/slot | Total refs in `WAVE` pool | `actors.res` IDs | Global ID range (`Game.exe` `0x420d40`) |
|---|---|---|---|---|---|---|---|---|
| `Pc` | `PC` | 9 | 360 B | 32 (`E00..E31`) | 1–5 | 54 | `2000000..=2000008` | `0..31` (PC-local, `0x49bfd0` → `0x5a8b70`) **[bin]** |
| `Vip` | `VP` | 7 | 204 B | 14 (`E00..E13`) | 1–9 | 33 | `2000009..=2000015` | `106..119` **[obs]** |
| `Soldier` | `SD` | 10 | 680 B | 78 (`E00..E77`) | 1–3 | 88 | `2000016..=2000025` | `0..77` **[obs]** |
| `Civilian` | `CV` | 8 | 240 B | 28 (`E00..E27`) | 1 | 28 | `2000026..=2000033` | `78..105` **[obs]** |

Note: `DATA/Sounds/Exclamations/actors.res` and `DATA/Text/actors.res` are byte-for-byte
identical (`SRES`, 34 `WAVE` entries) **[data]**.

### Actor code → `profile.cpf` mapping [data]

Every non-empty `code` across all 102 entries in `DATA/Configuration/profile.cpf` resolves to one
of the 34 `.dat` tables:

- **PCs (`PC*`, 9 tables)**: `PCRH` (`RobinHood`, `RobinTown`), `PCST` (`Stuteley`), `PCWS` (`WillScarlet`), `PCLJ` (`LittleJohn`), `PCFT` (`Friar Tuck`), `PCLM` (`LadyMarian`), `PCMA` (`MerryManA`), `PCMB` (`MerryManB`), `PCMC` (`MerryManC`).
- **VIPs (`VP*`, 7 tables)**: `VPRA` (`Ranulph`), `VPGD` (`Godwin`), `VPSN` (`Sherif`/`sherif`), `VPPJ` (`PrinceJohn`), `VPGG` (`Guisbourne`), `VPGL` (`Longchamp`), `VPSK` (`Scatlock`). Note that 4 villain bosses (`VPGG`, `VPGL`, `VPSK`, `VPSN`) appear in both the Soldier and Civilian tables of `profile.cpf` **[data]**.
- **Soldiers (`SD*`, 10 tables)**: `SDHL` (`Guard A00..06`), `SDLN` (`Guard B00..06`), `SDSW` (`Soldier A00..06`), `SDKN` (`Soldier B00..06`), `SDRD` (`Knight01..06`), `SDOF` (`Officier B00..`), `SDBW` (`Archer00..06`), `SDCB` (`Crossbowman00..06`), `SDMD` (`MerryManBow`, `MerryManStaff` — allied), `SDTM` (`Trainer` — allied).
- **Civilians (`CV*`, 8 tables)**: `CVTC` (`TaxeCollector`), `CVMT` (`Mendicant`), `CVCH` (`Child`), `CVPM` (`ManCivilianPoor`, `ManCivilianFriend`), `CVPW` (`WomanCivilianPoor`, `WomanCivilianFriend`), `CVRM` (`ManCivilianRich`), `CVRW` (`WomanCivilianRich`), `CVOM` (`ManCivilianOld`). Seven civilian entries (`MarianneWedding`, `Priest`, etc.) have an empty `\0\0\0\0` code **[data]**.

## 3. WAV resolution & `X_Empty.wav` [data]

- Every `WAVE` path in `actors.res` has the form `Expressions\X_<TYPE>_<SUB>_E<SIT>_V<VAR>.wav`
  or `Expressions\X_Empty.wav` (used when an actor lacks a line for a given situation).
- `Barks::load` filters out `X_Empty.wav`, leaving `pick()` to return `None` for empty slots
  (e.g. `PCRH` has 32/32 playable situations; `SDMD` has 19/78; `VPPJ` has 9/14).
- All 1,362 shipped WAV files live in `2047/data/Sounds/Exclamations/Expressions/*.wav` as
  RIFF PCM 16-bit mono 22,050 Hz **[data]** (with fallback lookup under `DATA/Sounds/Exclamations/`).
  Every non-empty `WAVE` reference across all 34 `.dat` files resolves to an existing `.wav` file
  on disk **[data]**.

## 4. Selection

`Barks::pick` uses zero-based local slots and lock-free xorshift64. `pick_global` takes one of 120 NPC IDs (SD 0..77, CV 78..105, VP 106..119). French labels: `0x6ab3d8` / `0x420d40` [obs].

## 5. Decoded PC & NPC trigger sites, cooldowns, and frequency tiers (`engine/src/audio/triggers.rs`)

- **Playback entry point (`RHSoundManager` `0x5a8b70`, global `[0x6c1070]`) [obs]**:
  - Called from exactly two functions: NPC remarks `FUN_00418c40` (115 callers, passes global NPC ID `0..119` and `flags`) and PC remarks `0x49bfd0` (`RHelementactorpc` `vtable+0x104` at `0x677f00`, 37 callers, passes PC-local ID `0..31` and `flags`).
  - Both entry points share the same `flags` bitmask (`0x418d51..0x418dc3`, `0x49c012..0x49c102`) **[obs]**:
    - `0x01`: allow speaking while incapacitated
    - `0x02`: interrupt any currently playing bark on this actor (`0x5a8d10`)
    - `0x04`: script-originated (`RecordSpeak` / `RecordSpeakPC`)
    - `0x08`: bypass cooldown check
  - Script natives `RecordSpeak` (`0x572ef0`, checks `id < 0x78`) and `RecordSpeakPC` (`0x5730b0`) route through the same exclamation system (`UiEvent::Speech`).
- **Decoded PC situation IDs (`RHelementactorpc` `vtable+0x104`, all 37 callers verified) [obs]**:
  - `E00` (`0x49ad47`): draw sword / enter combat stance (PC order 52)
  - `E01` (`0x49adfd`, `0x49ad6e`): hit taken reaction (PC orders 40/104/111 and 96)
  - `E02` (`0x47361d`): heavy blow *landed* on enemy (`damage > 50`)
  - `E03` (`0x49ada2`): low/light sword strike swing (PC orders 59/60/63/64, 50% chance)
  - `E04` (`0x49add6`): heavy/power sword strike swing (PC orders 71/72/75, 50% chance)
  - `E05` (`0x47362e`, `0x4737be`): light blow *landed* on enemy (`damage <= 50`)
  - `E06` (`0x49bf03`): special combat order acknowledged (element `0x52`)
  - `E07` (`0x473656`): enemy killed / defeated by hero
  - `E08` (`0x49b9ac`): heavy wound taken (`> 20` HP lost in one hit)
  - `E10` (`0x49b98c`): dying / dropped to 0 HP without clover
  - `E11` (`0x4dc0cb`): hero selected (5 variants on all 9 PCs)
  - `E12` (`0x4df04a`, `0x4d7b1c`, `0x4bb59c`): move / general order acknowledged (5 variants on all 9 PCs)
  - `E13` (`0x49bed0`, element `0x51`): attack / combat order acknowledged (5 variants on all 9 PCs)
  - `E14` (`0x4df199`, `0x467d07`, `0x4cb280`, …): order impossible / no path (3 variants on all 9 PCs)
  - `E15` (`0x4a0b90`, `0x4a0c39`): hidden in bush / stealth posture `0x10`
  - `E16` (`0x49a4f5`): throw / drop carried body (PC order 125)
  - `E19` (`0x4a05c8`, `FUN_004a05a0`, sole call site): four-leaved clover recovery (1 variant on the 6 named heroes only; absent on Merry Men)
  - `E20` (`0x497ad1`): item / special action use
  - `E21` (`0x497d37`): loot body / pickpocket (zeroes victim wealth `+0x4f0`; populated only on `PCRH` & `PCLM`)
  - `E22` (`0x497eac`): healed (`0x484360(0x4b)` +75 HP, spoken by healed hero)
  - `E23` (`0x477a25`, sole site): shaken awake by a teammate, also a clover-saved hero who stays down; not when he comes round by himself or is freed from a net [bin]
  - `E24` (`0x49f5a9` in `use_item` `0x49f520`): item charges / ammo exhausted
  - `E25` (`0x4744e7`): hit / stunned event reaction
  - `E26..E30`: only the Sherwood script (`RecordSpeakPC`: 26 + 0..2 the main PC, 29 + 0..1 another). `E09`, `E17`, `E18`, `E31` are never spoken by code or script **[bin + data]**
- **PC cooldowns (`0x49c141..0x49c1ae`, `0x49c4b0`) [obs]**:
  - Global PC bark cooldown `DAT_006c08f2 = 25` ticks (`0x19`, 1.0 s) between any two PC barks.
  - Per-hero per-situation cooldown: `150` ticks (`0x96`, 6.0 s) for `E11` (selected), `75` ticks (`0x4b`, 3.0 s) for all other PC situations.
- **PC `Comments frequency` filter (`RHSoundConfig+0x08`, `0..=9`, cascading switch at `0x49c029`, `0x49c1d8..0x49c269`) [obs]**:
  - Applies exclusively to PC barks (`0x49bfd0`; NPC barks in `FUN_00418c40` do not read `[profile+0x4c]`).
  - Cumulative tiers (minimum `freq` required to allow each PC situation `0..31`):
    - `freq = 0`: none (`0/32` allowed)
    - `freq >= 1`: `E26..=E31` (`6/32`)
    - `freq >= 2`: + `E00, E08, E10, E14` (`10/32`)
    - `freq >= 3`: + `E03, E16, E24, E25` (`14/32`)
    - `freq >= 4`: + `E02, E05, E07, E09, E15` (`19/32`)
    - `freq >= 5` *(default)*: + `E22, E23` (`21/32`)
    - `freq >= 6`: + `E01, E04, E06, E17..=E21` (`29/32`)
    - `freq >= 7`: + `E13` (`30/32`)
    - `freq >= 8`: + `E12` (`31/32`)
    - `freq >= 9`: + `E11` (`32/32`)
- **Decoded NPC trigger sites (`FUN_00418c40`, all 115 callers verified) & live wiring (`GameplayAudio`)**:
  - All barks play on the mixer's dedicated `Comments` bus (`comments_volume`), using zoom-scaled bark radii (`240..640` px at `zoom = 1.0`, `FUN_005b2f30`) **[obs]**.
  - **Spotting / engaging**: soldiers `SD 4` (`0x4327ff`, `0x43dd37`), `SD 5` (`0x42ff40`), `SD 9` (`0x42f657`, `0x43e972`, `0x44bc28`), officer `SD 55` (`0x431b42`), VIP `VP 106` (`0x431b20`) **[obs]**; `VP 108` (`VP_CRUSH`, `0x6c` at `0x42ff30..0x42ff40` in `FUN_0042fe00` when an armoured `vfunc +0xf8` speaker enters `(4, 0xa0)` SWORDFIGHT, else `SD 5`) **[bin]**.
  - **Combat hit / death**: victim hit/die (`0x48ed08..0x48ed57`, `flags = 0x02`) → `SD 29/30`, `CV 84/85`, `VP 109/110`; attacker hit/down hero (`0x42dfe2..0x42e070`) → `SD 7/10`, `VP 111/113`; VIP weak-foe press (`0x43e961`) → `VP 112` **[obs]**.
  - **Arrows and purses** [bin] `0x433d2c` tests noise type 2 before SD 28. Shot reactions also use
    it (`0x4271c0`, `0x4272d5`). The shared watching state alone has no line. Seeing money asks
    SD 33 (`0x4347c7`), then approaching it plays SD 40 (`0x425a77`). [obs] Local English transcription
    of the E28, E33 and E40 groups (Whisper base.en) gives “Oh, an arrow!”, “What is it?”
    and “Oh! Money!” for LN V00. SW E28 asks “Who's shooting at me?” and HL E40
    says “Ah! Gold!” Shadow surprise uses SD 33 [eng].
  - **Suspicion / search / alarm**: `SD 33` (`0x4347c7`, `0x43491f`), `SD 47` (`0x4339be`…), `SD 21` (`0x4444fb`), `SD 22` (`0x43ceca`), `SD 45` (`0x43d6e3`), `SD 46` (`0x413538`, `0x432097`), `SD 51` (`0x44a38f`), officer `SD 67` (`0x43bf61`), `CV 80` (`0x40cd8e`), `CV 82` (`0x40d4ee`), `CV 83` (`0x40c28b`…) **[obs]**.
  - **Bodies / items / traps**: `SD 0` (`0x4345b8`), `SD 1` (`0x4276ac`), `SD 2` (`0x4277ae`), `SD 27` (`0x4345b4`), `CV 78` (`0x40d863`), `CV 79` (`0x41950a`), `SD 34` (`0x4255cd`), `SD 35` (`0x425691`), `SD 36` (`0x434cf9`), `SD 40` (`0x425a77`), `SD 41` (`0x425b43`), `VP 115` (`0x425698`), `VP 119` (`0x425b39`), `SD 26` (`0x4781fe`), `CV 91` (`0x478212`, netted — NOT 83!), `SD 25` (`0x4a3ed9`), `CV 93`, `VP 118` (`0x4bcd0e`) **[obs]**; `CV 88` (`0x58`) / `CV 96` (`0x60`) exist only in the `0x420d40` debug-name table and are never passed by any of the 115 callers of `FUN_00418c40` (civilians do not run ale/coin reactions; engine stays silent) **[bin]**.
  - **NPC scoped cooldown table (`0x41955c` / `0x419570`, global list `0x6c07b8`, `FUN_00419970` / `FUN_00419b20`) [obs]**:
    - Scope bitmask: `0x01` same voice code, `0x02` all civilians, `0x04` all soldiers, `0x06` all NPCs, `0x08` same actor.
    - `SD 29` (`SD_OUCH`): `10` ticks, scope `0x01`.
    - `SD 36` (`SD_ALE_DRINK`): `200` ticks scope `0x01` + `1000` ticks scope `0x08`.
    - `CV 78`, `CV 79` (`CV_POOR_BODY`, `CV_DEAD_BODY`): `200` ticks, scope `0x06` (all NPCs).
    - 41 un-throttled situations (`12..=24, 30, 31, 50, 57..=60, 62..=72, 77, 84, 85, 98..=102, 109, 110`): no cooldown.
    - All other 75 situations: `200` ticks, scope `0x01` (same voice code).
  - **Beggar paid (`FUN_00471090` → `FUN_00418c40(id, 0x0a)`, paid out: `(0x66, 0)`) [obs]**: global 99 / 100 / 101 / 102 = `CV E21..E24` (revealed + more / nothing + more / revealed, last / nothing left); played via `GameplayAudio::on_npc_remark` passing `flags` verbatim (`0x0a = BARK_FLAG_INTERRUPT | BARK_FLAG_BYPASS_COOLDOWN`, paid-out `0`) from `BeggarEvent::Paid`.
    - What a payment buys: the beggar's OILE list for that payment (`+0x704`, up to ten) is revealed on the minimap if the scroll is still unseen (`FUN_004ba4c0`) and enabled at the difficulty (SKRO `+0x16c[difficulty]`, `FUN_004ba400`); on Easy a disabled scroll becomes a clover bonus instead (`0x4ba550` / `0x4ba5d0`) [bin]. Game.exe keeps taking the 50 gold after everything is sold; the engine stops offering payment once nothing remaining can be revealed, and captions each reply ("I marked a scroll on your map. I know more.") so the result is visible with voices off [eng]. A list whose scroll the mission script already marked yields nothing (H02 `_1_Show_Mend2`, slot 7) [data].
  - **`#264 ForbidNPCRemark` suppression (`GameplayAudio::sync_forbidden_remarks`) [obs]**: blocks non-hero barks whose global situation ID is present in the entity's active `forbidden_remarks` mask.

## 6. Script-only lines

`RecordSpeakPC` is called with E01, E05, E20 (Emb08), E06, E14 (H10), E02, E07 (SherwoodOutro), E14 and E26..E30 (sherwood) **[data]**.
