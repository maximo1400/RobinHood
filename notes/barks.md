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

## 5. Open questions

- Semantic label table for the 32 `PC*` situations (`E00..E31`, unlike the 120 NPC labels found
  in `Game.exe`) — would require tracing the PC call sites or listening to `X_PC_RH_E00..E31`.
- Exact trigger mapping between AI events (`notes/ai.md`) / hero actions (`notes/actions.md`) and
  global exclamation IDs (`0..119` NPC, `0..31` PC) + `Comments frequency` slider (`Level.res` `0xf443b[60]`).
