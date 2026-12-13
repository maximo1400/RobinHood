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
| B1 | Crouching, then a knock-out order, makes Robin stand up | What does Game.exe do? Keep him crouched on the approach if it does | Fixed. Game.exe keeps him sneaking: he only gets up beside the victim, for the blow (`FUN_004e0550`). The engine made him stand up before walking. Now true for punch, strangle, tie, finish, carry, pick pocket, revive, heal and search. Sword and bow still stand up first. Test `crouched_hero_sneaks_up_to_punch` |
| B2 | Can shot arrows be recovered? | Answer from Game.exe; implement if the original does it | No change: Game.exe cannot do it either. A shot arrow disappears about two ticks after it lands (`0x4a6cb0`). Only the arrow bundles placed on the map can be picked up |
| B3 | Leader shot while the others see the heroes: no aggression | Men who see a hero must attack | The rule was already right: every man who sees a hero attacks. The likely cause is the wrong ground height of B4, which made men on raised ground blind near walls. Not seen failing by itself in a headless run. Test `patrol_attacks_the_shooter_it_sees_when_the_chief_falls`; S02, patrols 27 and 30, chief killed or wounded |
| B4 | An enemy right beside Robin is only a faint shadow but can be attacked | Check the rule for revealing people against Game.exe, above all at close range | Fixed. The castle courtyard lies 50 px high but was taken as height 0, so walls blocked lines that are free: 2070 of 12432 pairs of spots up to 50 px apart there. The spot in your screenshot is at the edge of such a place (9 px beside it). The engine now finds the surface as Game.exe does (`FUN_0057d800`). People are also revealed from 30 % farther on Easy and 30 % nearer on Hard, as in Game.exe. Right round a wall corner a guard still stays a shadow: there is no free line. Test `guard_beside_robin_on_raised_ground_is_revealed` |
| B5 | Patrol walks past a dead body in its view; a knocked-out one is noticed | Also for men the player has not identified yet. Find why DEAD is skipped | Fixed. Game.exe treats dead and knocked-out men alike, and so did the engine. Two things hid bodies: the wrong ground height of B4, and a man already noticed as knocked out was no news when he was killed afterwards (in Game.exe he is). Guards the player has not identified notice bodies too. One original exception: a man shot by his own side is only noticed from far away. Test `patrol_notices_dead_men_like_knocked_out_ones` |
| B6 | A searching guard on the castle wall heads for the end of the bridge outside | Explain, fix if wrong | No change: Game.exe does this. The bridge end (589, 1574) is one of the search spots in the mission file. A searching guard takes the nearest spots in a straight line, walls not counted. When the near ones were searched a short while ago, the bridge end is next, and he runs round the castle to it (about 2300 px). In S02, 15 of 20 second searches from the wall include it; the first search never does |
| B7 | Friendly arrows are stopped by merry men | Check Game.exe. User choice in any case: a teammate near the shooter lets the arrow pass (dodges) | Changed as you asked [eng]: a hero or ally within 150 px of the shooter lets a hero's arrow pass. Farther down the line he is still hit. In Game.exe heroes do stop each other's arrows (`FUN_004b7b30`). Test `teammate_beside_the_shooter_lets_the_arrow_pass` |
| B8 | Vision between tower floors feels all-seeing | Explain the rule in plain words, fix differences from Game.exe | Partly fixed. A guard sees you when you are in his cone, in range, and nothing blocks the straight line between his eyes and you. A floor blocks only where the level has a sight obstacle for it, so a doorway or open stairs let him look between floors, as in Game.exe. The wrong heights of B4 made some lines free or blocked wrongly; that is fixed. No tower from your session was checked one by one |
| B9 | Enemy archers run towards archers | They should shoot from range if Game.exe does | Fixed. In Game.exe an archer shoots from where he stands; when he loses sight he watches the spot for 2 seconds and only then starts a search, and searchers do run. The engine's archer ran to the last place he saw you. A guard hit by an arrow still runs towards where it came from; that is the original. Test `archer_watches_before_he_searches` |

## C. Missions, texts and data (Gemini)
| # | Remark | Wanted | Result |
|---|---|---|---|
| C1 | The flying arrow rotates too much | Right sprite direction / pitch for the flight, as in Game.exe | |
| C2 | "This blue paper took a while to appear" | The Scarlet Night: the paper where a soldier walks in front of the door, saying where Scarlet is. Find what makes it appear and whether the delay is the original's | |
| C3 | The dialogue after freeing Scarlet seems to skip Robin's part | Every line shown and spoken, in order | |
| C4 | After freeing Scarlet, the door should take the merry men through; now unintuitive | Find the script's intent and make it work with a plain click | |
| C5 | "Mission won" shows nearly the same paragraph twice | Show the right one | |
| C6 | Came back from a mission, "We have produced: Nothing" | Camp work during a mission must produce, if the rules say so; if nothing is right, say why | |
| C7 | The stream in Sherwood cannot be crossed | Is it blocked in the level data? Is the fallen trunk a crossing? | |
