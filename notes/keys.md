# Key Bindings (`keyset1.cfg` / `keyset2.cfg`, workstream AA)

Clean-room mapping of `DATA/Configuration/keyset1.cfg` and `DATA/Configuration/keyset2.cfg` into `engine/src/input/`.

Confidence tags: **[obs]** observed in `Game.exe` code, **[data]** verified against shipped `.cfg` and `Level.res`, **[inf]** inferred / engine adaptation.

## 1. File Format (`RHKeyConfig`) **[obs+data]**

Serialized by `FUN_0051ec40` / `FUN_0051ece0` (`RHkeyconfig.cpp`):

```text
0x00  u8[16]  MD5("RHKeyConfig") = ee9f90ea5036d5c63d4dbb30e40d7be0
0x10  u16     keyset_id   (2 = keyset1.cfg "Default 1", 3 = keyset2.cfg "Default 2")
0x12  u16[29] keys        (0x3a bytes; DirectInput DIK_* scan codes, little-endian)
```

- `FUN_0051eb20` allocates `0x3a` bytes (29 `u16`s) and serializes all `0x3a` bytes (`FUN_0051ec87`).
- However, `FUN_0051ebb0` (slot count) returns `0x1c` (`28`), `FUN_0051ebc0` (scan-code lookup) loops `0..28`, and the key-config UI loop (`0x5cee0f..0x5cee9e`) iterates `edi = 0..27` and looks up `Level.res TEXT 0xF443B[151 + edi]` (`0x97 + edi`) via `FUN_005e23d0`.
- Therefore slots `0..=27` correspond 1-to-1 to `TEXT 0xF443B[151..=178]`, and slot `28` (`0x3f` in both files) is a trailing unused word (likely a leftover from an older 29-entry layout or `Alternative Quick Save` `[249]` / `Quick Save` `[248]`) **[obs]**.

## 2. Slot-to-Action Mapping (`0..=28`)

| Slot | `TEXT 0xF443B` | Label | `keyset1.cfg` (DIK) | `keyset2.cfg` (DIK) | Certainty | Notes |
|---:|---:|---|---|---|---|---|
| 0 | 151 | Zoom In | `0x4e` (`NUM+`) | `0x4e` (`NUM+`) | **[obs]** | `Keypad +` |
| 1 | 152 | Zoom Out | `0x4a` (`NUM-`) | `0x4a` (`NUM-`) | **[obs]** | `Keypad -` |
| 2 | 153 | Scroll up | `0xc8` (`UP`) | `0xc8` (`UP`) | **[obs]** | Arrow Up |
| 3 | 154 | Scroll down | `0xd0` (`DOWN`) | `0xd0` (`DOWN`) | **[obs]** | Arrow Down |
| 4 | 155 | Scroll left | `0xcb` (`LEFT`) | `0xcb` (`LEFT`) | **[obs]** | Arrow Left |
| 5 | 156 | Scroll right | `0xcd` (`RIGHT`) | `0xcd` (`RIGHT`) | **[obs]** | Arrow Right |
| 6 | 157 | Open / close Minimap | `0x27` (`;` / AZERTY `M`) | `0x37` (`NUM*`) | **[obs]** | French AZERTY `M` sits at `DIK_SEMICOLON` (`0x27`) |
| 7 | 158 | Select first character | `0x02` (`1`) | `0x4f` (`NUM1`) | **[obs]** | |
| 8 | 159 | Select second character | `0x03` (`2`) | `0x50` (`NUM2`) | **[obs]** | |
| 9 | 160 | Select third character | `0x04` (`3`) | `0x51` (`NUM3`) | **[obs]** | |
| 10 | 161 | Select fourth character | `0x05` (`4`) | `0x4b` (`NUM4`) | **[obs]** | |
| 11 | 162 | Select fifth character | `0x06` (`5`) | `0x4c` (`NUM5`) | **[obs]** | |
| 12 | 163 | Select all | `0x10` (`Q` / AZERTY `A`) | `0x4d` (`NUM6`) | **[obs]** | `Q` on QWERTY (`A` on AZERTY) |
| 13 | 164 | Unselect all | `0x20` (`D`) | `0x52` (`NUM0`) | **[obs]** | |
| 14 | 165 | Crouch down | `0x2e` (`C`) | `0xd1` (`PGDN`) | **[obs]** | |
| 15 | 166 | Get up | `0x1f` (`S`) | `0xc9` (`PGUP`) | **[obs]** | |
| 16 | 167 | Go behind house (key + click) | `0x2a` (`LSHIFT`) | `0x36` (`RSHIFT`) | **[obs]** | Modifier |
| 17 | 168 | Display outlines | `0x3a` (`CAPSLOCK`) | `0x3a` (`CAPSLOCK`) | **[obs]** | Reuses `TEXT[168]` label from Options |
| 18 | 169 | Action 1 | `0x22` (`G`) | `0x47` (`NUM7`) | **[obs]** | |
| 19 | 170 | Action 2 | `0x23` (`H`) | `0x48` (`NUM8`) | **[obs]** | |
| 20 | 171 | Action 3 | `0x24` (`J`) | `0x49` (`NUM9`) | **[obs]** | |
| 21 | 172 | Move during action (key + click) | `0x1d` (`LCTRL`) | `0x9d` (`RCTRL`) | **[obs]** | Modifier |
| 22 | 173 | Save QuickAction | `0x1e` (`A` / AZERTY `Q`) | `0x1c` (`ENTER`) | **[obs]** | Engine captures successful orders and saves the sequence |
| 23 | 174 | Start QuickActions | `0x39` (`SPACE`) | `0x39` (`SPACE`) | **[obs]** | Plays the saved sequence, waiting for each command to finish |
| 24 | 175 | Clear QuickActions | `0x0e` (`BACKSPACE`) | `0x0e` (`BACKSPACE`) | **[obs]** | Clears captured / saved / queued commands |
| 25 | 176 | Display field of vision | `0x38` (`LALT`) | `0xb8` (`RALT`) | **[obs]** | Held or toggled to show enemy sight cones |
| 26 | 177 | Quick Savegame | `0x3b` (`F1`) | `0x3b` (`F1`) | **[obs]** | See §3 on `F5`/`F9` in `rhviewer` |
| 27 | 178 | Quick Load | `0x3f` (`F5`) | `0x3f` (`F5`) | **[obs]** | See §3 on `F5`/`F9` in `rhviewer` |
| 28 | — | *(unused trailing word)* | `0x3f` (`F5`) | `0x3f` (`F5`) | **[obs]** | Outside `FUN_0051ebb0` (`0x1c` = 28) loop |

## 3. `rhviewer` Integration (`engine/src/input/`) **[inf]**

- `KeyConfig::parse` decodes `keyset1.cfg` / `keyset2.cfg` directly (verifying the `MD5("RHKeyConfig")` header and extracting all 29 DIK codes).
- `InputBindings::from_config` translates the DIK codes of slots `0..=27` to SDL3 `Scancode`s for the two original presets. The default `KeySet::Wasd` preset adapts the keyset1 table.
- The default **WASD** preset scrolls the camera with WASD; the overlapping `Get up`, `Unselect all`, and `Save QuickAction` bindings move to E, X, and Z. Options also retains **Original keys** (`Default 1`) and the numpad preset (`Default 2`).
- QuickActions are decoded **[bin]** (`notes/actions.md`, QuickActions): Save QuickAction = plan mode on the first free of 3 per-hero slots (again = next slot), orders go into the slot instead of being carried out; Start QuickActions = lead hero's first QuickAction, double tap (250 ms) = everyone's first; slots are one-shot. In `rhviewer` Start is Shift+Space because plain Space pauses **[eng]**.
- `Go behind house` uses the bound modifier with a left click near a building door to send the selected heroes through the closest door to its opposite endpoint. This is **[inf]** from the observed “key + click” control; Shift-add selection and Shift-right-click context orders remain supported.
- **Quicksave / Quickload convention (`notes/save-format.md`):** Because the shipped `.cfg` files map slot 26 ("Quick Savegame") to `F1` and slot 27 ("Quick Load") to `F5`, while `rhviewer` uses `F1` for the debug overlay (behind `F12`) and `F5` / `F9` for quicksave / quickload, `InputBindings` binds `F5` to Quicksave and `F9` to Quickload instead of mapping `F5` to Quick Load.
- Convenient secondary keys preserved in `main.rs`: `=`/`+` and `-` also zoom, `0` resets zoom, and Numpad 2/4/6/8 scroll alongside the arrow keys. Camera zoom is clamped to 0.75×–2×.
