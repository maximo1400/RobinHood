# Round 53 — user playtest of 2026-12-13

One line per remark. Owners fill in **Result**: cause, what changed (or why not), and how it was checked.
Answer questions in plain words; the user reads them.

## A. Controls and interface (GPT)
| # | Remark | Wanted | Result |
|---|---|---|---|
| A1 | Path lines look jagged | Smooth (anti-aliased) lines for paths, aim lines, circles and cones | |
| A2 | Walk-to-shoot goes closer than needed | Stop just inside bow range with a clear shot (seen: about 3/4 of the range). The preview and the real stop must agree | |
| A3 | Healing cannot target a portrait | With Heal armed, a left click on a teammate's portrait heals him; the cursor / portrait shows it | |
| A4 | It is weird how to stop the shield protection | Obvious way out: pressing the Shield action again lowers it [bin], any other order too; the button shows it is active; tooltip says so | |
| A5 | Cannot click the ground to unselect | Right click moves, so: double left click on empty ground unselects. A single left click must NOT (earlier choice) | |
| A6 | Drag with the left button to put several men in a line | 2+ selected: left drag from empty ground previews and orders a line, one spot per man. Shift+drag stays box selection; with 0-1 selected a drag is still a box | |
| A7 | Finishing a knocked-out enemy has the same icon as tying | Different cursor | |
| A8 | Can actions be queued for one character? | QuickActions (Z) exist but nobody finds them. Add a modifier + right click that appends orders, with the queue drawn | |
| A9 | Team screen order | Named heroes first, then merry men by level, best first. Stable while selecting | |
| A10 | Options screen is "not the best UI" | Clear sections, labelled rows for difficulty / UI size / zoom / keys, no cut-off text ("Original nu.."), no crowded switches | |

## B. Guards and combat (Claude)
| # | Remark | Wanted | Result |
|---|---|---|---|
| B1 | Crouching, then a knock-out order, makes Robin stand up | What does Game.exe do? Keep him crouched on the approach if it does | |
| B2 | Can shot arrows be recovered? | Answer from Game.exe; implement if the original does it | |
| B3 | Leader shot while the others see the heroes: no aggression | Men who see a hero must attack | |
| B4 | An enemy right beside Robin is only a faint shadow but can be attacked | Check the rule for revealing people against Game.exe, above all at close range | |
| B5 | Patrol walks past a dead body in its view; a knocked-out one is noticed | Also for men the player has not identified yet. Find why DEAD is skipped | |
| B6 | A searching guard on the castle wall heads for the end of the bridge outside | Explain, fix if wrong | |
| B7 | Friendly arrows are stopped by merry men | Check Game.exe. User choice in any case: a teammate near the shooter lets the arrow pass (dodges) | |
| B8 | Vision between tower floors feels all-seeing | Explain the rule in plain words, fix differences from Game.exe | |
| B9 | Enemy archers run towards archers | They should shoot from range if Game.exe does | |

## C. Missions, texts and data (Gemini)
| # | Remark | Wanted | Result |
|---|---|---|---|
| C1 | The flying arrow rotates too much | Right sprite direction / pitch for the flight, as in Game.exe | Fixed [bin]: `place_arrow` inverted the pitch sign (climbing arrows pointed down and vice versa), used a steeper stretched-Y slope, and let stuck arrows keep animating through all 9 pitch frames. Now follows `Game.exe` (`0x4a66f0`/`0x4a6cb0`: unstretched `atan2`, clamped to ±60°, `4 + trunc(deg/15 + 0.5)`) and freezes stuck arrows at their impact pitch. Checked: `arrow_pitch_matches_flight_slope_and_freezes_when_stuck`. |
| C2 | "This blue paper took a while to appear" | The Scarlet Night: the paper where a soldier walks in front of the door, saying where Scarlet is. Find what makes it appear and whether the delay is the original's | Engine matches the original [bin], no change needed: that parchment (`SKRO[2]`, Sergeant Bradlock's Field Log) starts hidden and is revealed only by giving 50 gold to Wielfried the beggar (first payment) — no timer, guard state or sight reveals it. In `Game.exe` (`0x4703f5`) it appears after Wielfried's thank-you animation; our engine reveals it immediately when the gold is handed over (slightly sooner). Checked: `s02_will_parchment_revealed_by_beggar_wielfried`. |
| C3 | The dialogue after freeing Scarlet seems to skip Robin's part | Every line shown and spoken, in order | Fixed speaker portraits [bin] and verified all 8 lines: every line of the prison dialogue (4 Scarlet, 4 Robin) was already queued and spoken in full (all 8 WAVs decode to 2.3–15.8 s and auto-advance on voice end), but `TextSystem::dialog_line` always showed Will Scarlet's briefing picture instead of switching to Robin's portrait on Robin's lines. Now uses `Game.exe`'s per-speaker portrait table (`0x6b0b6c`, `DEFAULT.RES PICC 0xfc..0x10b`: `0x102` Robin, `0x103` Scarlet). Checked: `s02_scarlet_dialogue_has_all_eight_lines_portraits_and_wavs`. |
| C4 | After freeing Scarlet, the door should take the merry men through; now unintuitive | Find the script's intent and make it work with a plain click | Fixed [eng]: freeing Scarlet unlocks and activates gates 25 (SE city) and 26 (sacristy), the two doors of Leicester building 18's secret corridor, but clicking gate 26 stopped the merry men hidden inside the building interior instead of carrying them through. Clicking an open door of a two-door building passage from outside now routes selected heroes straight through to the opposite exit (single-door houses still let you hide inside). Checked: `s02_sacristy_secret_door_takes_merry_men_through`. |
| C5 | "Mission won" shows nearly the same paragraph twice | Show the right one | Fixed [bin]: `RHLevelSB.red`'s victory text entry holds two nearly identical drafts (`[0]` and `[1]`), and `outcome_text` joined every string in the entry. `Game.exe` (`0x50fde4`/`0x52a130`) picks the single string indexed by `#28 SetMissionEndState` (`0` here). `GameFlow` now keeps `mission_end_state` and shows only that string (filtering `"notused"` placeholders). Checked: `outcome_text_picks_mission_end_state_without_duplicating_sb_victory`. |
| C6 | Came back from a mission, "We have produced: Nothing" | Camp work during a mission must produce, if the rules say so; if nothing is right, say why | Engine is right, no change needed: camp production only runs for stay-behind members who were assigned a workplace when leaving Sherwood (`Game.exe` `0x580520`/`0x580d20`). Your `Profile_000` save departed for The Scarlet Night before Round 44 added automatic camp jobs (confirmed by its pre-Round-44 timestamps/ammo), so zero workers were assigned during that trip and "Nothing" was right. When you then left for Ambush 6 (`EF`), `auto_jobs` assigned all 7 stay-behind members (`auto_assigned` + `[production]` workers in `campaign.toml`); returning from a won `EF` produces arrows, purses, stones, apples, herbs and heals the wounded man. Checked: `sherwood_production_runs_on_return_from_auto_assigned_departure`. |
| C7 | The stream in Sherwood cannot be crossed | Is it blocked in the level data? Is the fallen trunk a crossing? | Level data & script match `Game.exe` [bin], no change needed: the stream water is blocked in `sherwood.rhp` `STAT`, and the fallen tree trunk (`(1396..1556, 392..486)`) is the walkable crossing over it. The east bank beyond the trunk is `Zone_de_deployement`: `sherwood.scb` bounces heroes back across the log (`SendAway`) whenever no mission is chosen on the campaign map; once a mission is chosen, heroes cross the trunk and stay on the east bank to join the team. Checked: `sherwood_stream_blocked_except_fallen_trunk_crossing`. |
