# Actor Voice Barks / Exclamations (workstream V, round 6)

Clean-room loader and bark selector for `DATA/Sounds/Exclamations/actor*.dat`,
`actors.res`, and `2047/data/Sounds/Exclamations/**/*.wav` (`engine/src/audio/barks.rs`).

Confidence tags: **[obs]** observed in `Game.exe`, **[data]** verified byte-exact across all
34 `.dat` files and 1,362 `.wav` files, **[inf]** inferred or clean-room design.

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
| `Pc` | `PC` | 9 | 360 B | 32 (`E00..E31`) | 1–5 | 54 | `2000000..=2000008` | `0..31` (PC-local) **[inf]** |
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

## 4. Public API (`rhviewer::audio::barks`)

- `Barks::load(&GameData) -> Result<Self>`
- `Barks::pick(&self, actor_code: &str, situation: usize) -> Option<PathBuf>` — category-local
  0-based situation index, random variant via lock-free xorshift64 (`set_seed` available for tests)
- `Barks::pick_global(&self, actor_code: &str, global_situation: usize) -> Option<PathBuf>` —
  accepts `Game.exe`'s 120-entry global NPC table ID (`0..77` SD, `78..105` CV, `106..119` VP)
- `Barks::variants(&self, actor_code: &str, situation: usize) -> &[PathBuf]`
- `Barks::table(&self, actor_code: &str) -> Option<&ActorBarks>`, `Barks::codes(&self) -> Vec<&str>`
- `Barks::npc_situation_label(category: BarkCategory, situation: usize) -> Option<&'static str>` —
  French remark labels from `Game.exe` (`0x6ab3d8` / `0x420d40`) **[obs]**
- `NeufTable::parse(&[u8])` / `NeufTable::to_bytes(&self)`

## 5. Decoded PC & NPC trigger sites and live gameplay wiring (`engine/src/audio/triggers.rs`)

- **Playback entry point (`RHSoundManager` `0x5a8b70`, global `[0x6c1070]`) [obs]**:
  - Called from exactly two functions: NPC remarks `0x418c40` (115 callers, passes global NPC ID `0..119`) and PC remarks `0x49bfd0` (`RHelementactorpc` `vtable+0x104` at `0x677f00`, 37 callers, passes PC-local ID `0..31`).
  - Script natives `RecordSpeak` (`0x572ef0`, checks `id < 0x78`) and `RecordSpeakPC` (`0x5730b0`) route through the same exclamation system (`UiEvent::Speech`).
- **Decoded PC situation IDs (`RHelementactorpc` `vtable+0x104` call sites) [obs]**:
  - `E00` (`0x49ad47`): action start
  - `E01` (`0x49adfd`): action finished
  - `E02` (`0x47361d`) / `E05` (`0x47362e`, `0x4737be`): combat hit taken (heavy / light)
  - `E07` (`0x473656`): knocked down / KO
  - `E11` (`0x4dc0cb`): hero selected (5 variants on all 9 PCs)
  - `E12` (`0x4df04a`, `0x4d7b1c`, `0x4bb59c`): move / order acknowledged (5 variants on all 9 PCs)
  - `E13` (`0x49bed0`, element `0x51`): attack / combat order acknowledged (5 variants on all 9 PCs)
  - `E14` (`0x4df199`, `0x467d07`, `0x4cb280`, …): order impossible / no path (3 variants on all 9 PCs)
  - `E19` (`0x4a05c8`, `FUN_004a05a0`, sole call site): four-leaved clover recovery (1 variant on the 6 named heroes only; absent on Merry Men)
  - `E20` (`0x497ad1`): item / special action use
  - `E21` (`0x497d37`): loot body / pickpocket (zeroes victim wealth `+0x4f0`; populated only on `PCRH` & `PCLM`)
  - `E22` (`0x497eac`): healed (`0x484360(0x4b)` +75 HP, spoken by healed hero)
  - `E24` (`0x49f5a9` in `use_item` `0x49f520`): item charges / ammo exhausted
- **NPC AI transition mapping (`GameplayAudio` in `engine/src/audio/triggers.rs`)**:
  - Guards (`SD*`), civilians (`CV*`), and VIPs (`VP*`) emit positional 2D barks through the mixer's `dialogue_volume` bus on spotting a hero (`SD 4/5/9`, `VP 106/108` **[inf]**), becoming suspicious (`SD 28/33/47` **[inf]**), raising alarm (`SD 51` **[obs]**, `SDOF 67`, `CV 80` **[inf]**), searching / giving up (`SD 21/22/45` **[inf]**), finding a body (`SD 0/1/2`, `CV 78/79` **[inf]**), noticing ale/coins (`SD 34/36/40`, `CV 88/96`, `VP 115/119` **[inf]**), caught under a net (`SD 26`, `CV 83` **[inf]**), and stung by wasps (`SD 25`, `CV 93` **[obs]**, `VP 118` **[inf]**).
  - Rate-limited with per-actor (`100` ticks NPC / `40` ticks hero) and global (`20` ticks NPC / `8` ticks high-priority alert / `12` ticks hero) cooldowns **[inf]**.
  - Beggar paid (`FUN_00471090` → `FUN_00418c40(id, 10)`, paid out: `(0x66, 0)`): global 99 / 100 / 101 / 102 =
    `CV E21..E24` (revealed + more / nothing + more / revealed, last / nothing left) **[obs]**; played via
    `GameplayAudio::on_npc_remark` (priority `10` → `BarkPriority::High`, paid-out `0` → `BarkPriority::Low`)
    from `BeggarEvent::Paid` (main.rs `observe_beggars`).
  - `#264 ForbidNPCRemark` suppression (`GameplayAudio::sync_forbidden_remarks`): blocks non-hero barks whose global situation ID is present in the entity's active `forbidden_remarks` mask **[bin]**.

## 6. Open questions

- Remaining unmapped PC situations (`E03`, `E04`, `E06`, `E08..E10`, `E15..E18`, `E23`, `E25..E31`, where `E27..E31` are `PCRH`-only).
- Exact mapping of `Comments frequency` UI slider (`Level.res` `0xf443b[60]`) to bark cooldowns / probabilities (`0x49c029` switch on `[ecx+0x4c]`).
