# Round 53 — user playtest of 2026-12-13

One line per remark. Owners fill in **Result**: cause, what changed (or why not), and how it was checked.
Answer questions in plain words; the user reads them.

## A. Controls and interface (GPT)
| # | Remark | Wanted | Result |
|---|---|---|---|
| A1 | Path lines look jagged | Smooth (anti-aliased) lines for paths, aim lines, circles and cones | SDL drew whole pixels. Paths, aim lines, rings and cone outlines now blend adjacent pixels [eng]. Checked the H02 bow render and fractional pixel coverage. |
| A2 | Walk-to-shoot goes closer than needed | Stop just inside bow range with a clear shot (seen: about 3/4 of the range). The preview and the real stop must agree | The old walk used the steeper walking distance and aimed well inside the preview. The marker and path now share a reachable firing point with a clear line to the target [eng]. In H02 Robin fired exactly at the marker, 394 units away with range 400. Moving targets can change the stop. |
| A3 | Healing cannot target a portrait | With Heal armed, a left click on a teammate's portrait heals him; the cursor / portrait shows it | Portrait clicks used to select the patient. Arm Heal and left click a portrait. The herb cursor shows whether healing is possible [eng]. The click test checks the healer and patient IDs and keeps the healer selected. |
| A4 | It is weird how to stop the shield protection | Obvious way out: pressing the Shield action again lowers it [bin], any other order too; the button shows it is active; tooltip says so | The button used to arm another shield order. Press the lit Shield button or its action key again to lower it [bin]. Other orders lower it too. Added a tooltip [eng]. Tested both controls on Will and checked the active button. |
| A5 | Cannot click the ground to unselect | Right click moves, so: double left click on empty ground unselects. A single left click must NOT (earlier choice) | Double left click empty ground to deselect [eng]. A single click keeps the selection. A separate click history protects portrait centring, story dismissal and double right click to run. Tested during Space pause. |
| A6 | Drag with the left button to put several men in a line | 2+ selected: left drag from empty ground previews and orders a line, one spot per man. Shift+drag stays box selection; with 0-1 selected a drag is still a box | With a group, left drag empty ground for a line. Shift + drag box-selects. With one or no heroes a drag still selects a box. Unreachable formations show red [eng]. The preview checks individual routes and exchanges places to reduce crossings. Tested paused orders, Shift and armed drags. |
| A7 | Finishing a knocked-out enemy has the same icon as tying | Different cursor | Both used the hand. Finishing now shows the attack sword [eng]. Tying keeps the hand. Tested Will and a rope user over the same body, including Shift + right click. |
| A8 | Can actions be queued for one character? | QuickActions (Z) exist but nobody finds them. Add a modifier + right click that appends orders, with the queue drawn | Hold V and right click to append orders in any preset [eng]. Numbered icons show pending orders for selected heroes. A plain order replaces the queue. Tested waiting, order of execution and replacement. Uses the existing QuickAction save data. |
| A9 | Team screen order | Named heroes first, then merry men by level, best first. Stable while selecting | The grid followed recruitment order. It now shows named heroes first, then merry men by highest trainable level, keeping ties in roster order [eng]. Checked selection stability and team renders at 800×600 and 1920×1080. |
| A10 | Options screen is "not the best UI" | Clear sections, labelled rows for difficulty / UI size / zoom / keys, no cut-off text ("Original nu.."), no crowded switches | The seals overlapped and long labels were clipped. Added labelled rows, separate checkboxes and the shorter Numpad label [eng]. Checked button widths and spacing, then inspected renders at 800×600 and 1920×1080. |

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
| C1 | The flying arrow rotates too much | Right sprite direction / pitch for the flight, as in Game.exe | |
| C2 | "This blue paper took a while to appear" | Which scroll this is (probably The Scarlet Night) and whether the delay is the script's | |
| C3 | The dialogue after freeing Scarlet seems to skip Robin's part | Every line shown and spoken, in order | |
| C4 | After freeing Scarlet, the door should take the merry men through; now unintuitive | Find the script's intent and make it work with a plain click | |
| C5 | "Mission won" shows nearly the same paragraph twice | Show the right one | |
| C6 | Came back from a mission, "We have produced: Nothing" | Camp work during a mission must produce, if the rules say so; if nothing is right, say why | |
| C7 | The stream in Sherwood cannot be crossed | Is it blocked in the level data? Is the fallen trunk a crossing? | |
