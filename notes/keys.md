# Key bindings (`keyset1.cfg` / `keyset2.cfg`)

Clean-room mapping of `DATA/Configuration/keyset1.cfg` and `DATA/Configuration/keyset2.cfg` into `engine/src/input/`.

Confidence tags: **[bin]** / **[obs]** observed in `Game.exe` code, **[data]** verified against shipped `.cfg` and `Level.res`, **[eng]** engine adaptation.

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

## 3. Original Shortcuts Screen & Rebinding Rules (`RHMenuShortcuts`, `0x53ff00..0x540800`, `0x5ce660..0x5cf000`) **[obs]**

- Each `RHPlayerProfile` stores two `RHKeyConfig` tables: active (`+0x34`) and user-defined (`+0x3c`, `0x55d212..0x55d21f`).
- `RHMenuShortcuts` (`0x53ff00..0x540800`) displays the 28 active actions (`TEXT 0xF443B[151..=178]`) paired with key display names formatted by `FUN_005cd010` from `TEXT 0xF443B[179..=232]` (special keys), `TEXT[233]` (`"Empty!"` when DIK `0`), or printable ASCII, alongside buttons `Default 1` (`TEXT[21]`), `Default 2` (`TEXT[22]`), `User defined` (`TEXT[23]`), `OK` (`TEXT[15]`), and `Cancel` (`TEXT[16]`).
- Switching to `Default 1` (`0x540540`) or `Default 2` (`0x540590`) saves any pending custom edits back into `profile+0x3c` first; clicking `User defined` (`0x540650`) restores `profile+0x3c`; clicking `OK` (`0x5405e0`) commits to `profile+0x34` (and `profile+0x3c` if modified) and saves the profiles archive (`0x55e160`).
- **Reserved keys (`FUN_005ce660`, `0x5ce660..0x5ce6a8`):** 10 DIK codes are rejected with `TEXT[234]` `"Reserved!"`:
  `0x01` (`Escape`), `0x44` (`F10`), `0x46` (`ScrollLock`), `0x57` (`F11`), `0x9c` (`KpEnter`), `0xb7` (`PrintScreen`), `0xc7` (`Home`), `0xdb` (`LWin`), `0xdc` (`RWin`), `0xdd` (`Apps`).
- **`F11` = cheat console** **[bin]**: `F11` opens the cheat console (`FUN_005138b0`). While locked, the pointer must be over an enabled Kneel button (`notes/hud-menus.md` §7). `rhviewer` has no console (cheats are in Options → Cheats); `F11` stays reserved and cannot be bound.
- **Conflict resolution (`0x5cec03..0x5cec34`):** assigning a key already bound to another slot clears the previous slot to `0` (`TEXT[233]` `"Empty!"`).

## 4. `rhviewer` Integration (`engine/src/input/`, `save/settings.rs`, `ui/menu.rs`) **[eng]**

- Decode DIK slots 0..=27 into SDL3 scancodes. The 29th word round-trips unchanged.

- The default **Modern** (`KeySet::Wasd`) preset scrolls the camera with WASD; the overlapping `Get up`, `Unselect all`, and `Save QuickAction` bindings move to E, X, and Z. Options also retains **Original** (`Default 1`), **Original numpad** (`Default 2`), and opens `MenuScreen::Shortcuts` to rebind any of the 28 slots on top of any preset (`KeySet::UserDefined`).
- Rebinding (`InputBindings::rebind_slot`) enforces the exact 10 reserved DIK codes from `FUN_005ce660` (`"Reserved!"`) and clears conflicting slots (`"Empty!"`); `Escape` cancels key capture cleanly without wiping the existing key **[eng]**.
- [bin] See [QuickActions](actions.md) for planning and playback. [eng] Shift+Space starts playback because Space pauses.
- [eng] Custom bindings (since v4): `key_set = "user_defined"`, `[custom_keys]` maps config names to DIK hex or "none" (0). Explicit QuickSave and QuickLoad bindings override preset keys. See [settings](save-format.md).
- [eng] Built-in presets use F5/F9 for save/load (original slots 26/27 use F1/F5). F12 enables the F1 overlay. Both save keys can be rebound.
- **[bin]** Slot 16 (`Go behind house`, `[ebp+0x16c]`, default `LSHIFT` / `RSHIFT`) sets `[mode+0x14]` (`0x517de4..0x517e1c` msg `0x0d` → `0x546b33`, release `0x517ead..0x517ee5` msg `0x10` → `0x546b3c`): in `FUN_004debf0` (`0x4dec92..0x4decc6`), the walk-area lookup calls `FUN_004e9920` instead of `FUN_004e9760`, scanning STAT layers top-down and skipping the highest hitting layer to pick the second-highest (falling back to the first if only one layer covers the point) so clicks pass through roofs/decks to ground behind them; it also acts as the hero multi-select modifier (`0x546561`, `0x4ccc5b`, `0x4cdd09`) and triggers the behind-house/building highlight (`0x4d0d5d` → `FUN_004da7a0`). **[eng]** The engine wires `GoBehindHouse` + right-click (its movement click) to `NavMesh::locate_below_top` / `Scene::order_move_behind` (without the `FUN_004da7a0` highlight), while Shift adds to selection or modifies right-click orders.
- Convenient secondary keys preserved in `main.rs`: `=`/`+` and `-` also zoom, `0` goes to the default zoom (0.6×; pressed there, 1:1), and Numpad 2/4/6/8 scroll alongside the arrow keys. Zoom is smooth and runs 0.3×–2× by default (never further out than the whole level filling 80 % of the window), 0.75×–2× with Options "Zoom: classic" **[eng]** (`notes/rendering.md`, *Far zoom*).
