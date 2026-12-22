//! The scramble after a coin is claimed (0x425e26, 0x4461a0, 0x4262c8) [bin].

use super::*;

impl Ai {
    /// 0x4468a0 [bin]. Stop fighting once the share of visible brawl casualties reaches +0x54.
    fn keeps_brawling(&self, scene: &Scene, i: usize) -> bool {
        let greed = scene.soldier_greed(self.npcs[i].sprite);
        if greed == 100 || self.rank(scene, i) > 0 {
            return true;
        }
        let (mut up, mut down) = (1, 0);
        for (j, n) in self.npcs.iter().enumerate() {
            if n.role != Role::Guard || !self.same_side(scene, i, j) || !self.patrol_sees(scene, i, j) {
                continue;
            }
            if self.brawl_victims.contains_key(&n.sprite) {
                down += 1;
            } else if (MONEY_REACTIONTIME..=LOOTING).contains(&n.sub) {
                up += 1;
            }
        }
        100 * down / (up + down) < usize::from(greed)
    }

    /// EVENT 0x11 precedes the pickup key frame. Only 0x29..0x2c switch to fighting immediately
    /// (table 0x4463f0). The others remember the claimant for their next blow.
    pub(super) fn coin_claimed(&mut self, scene: &mut Scene, taker: usize, coin: usize, tick: u64) {
        let thief = self.npcs[taker].sprite;
        for i in 0..self.npcs.len() {
            let n = &self.npcs[i];
            if i == taker || !(MONEY_REACTIONTIME..=LOOTING).contains(&n.sub)
                || !(n.body == Some(coin) || n.known.contains(&coin)) || !scene.soldier_takes_money(n.sprite)
                || !self.same_side(scene, i, taker) || !self.able(scene, i)
                || !self.sees_collector(scene, i, taker) || !self.allow(i, Some(coin), 0x11)
                || !self.keeps_brawling(scene, i)
            {
                continue;
            }
            let rivals = self.brawl_rivals.entry(i).or_default();
            if !rivals.contains(&taker) {
                rivals.push(taker);
            }
            if self.npcs[i].sub <= TAKING_MONEY {
                self.turn_to(scene, i, self.pos(scene, taker));
                self.npcs[i].body = Some(thief);
                self.set(i, WONDERING, BRAWL_REACTIONTIME, tick + 30);
            }
        }
    }

    /// `FUN_0048a350` [bin].
    pub(super) fn sees_collector(&self, scene: &Scene, i: usize, j: usize) -> bool {
        i != j && self.outdoors(scene, j) && self.sees_before_or_near(scene, i, self.npcs[j].sprite)
    }

    /// Nearest rival with a 300 penalty for a different area (0x446400). Rebuild an
    /// empty list from the collectors in all-around sight after a punch (0x446700).
    fn rival(&mut self, scene: &Scene, i: usize) -> Option<usize> {
        let mut rivals = self.brawl_rivals.remove(&i).unwrap_or_default();
        rivals.retain(|&j| self.npcs.get(j).is_some_and(|n| !n.script_locked() && !scene.npc_disabled(n.sprite))
            && self.outdoors(scene, j));
        if rivals.is_empty() {
            rivals.extend((0..self.npcs.len()).filter(|&j| {
                (MONEY_REACTIONTIME..=LOOTING).contains(&self.npcs[j].sub)
                    && self.same_side(scene, i, j) && self.patrol_sees(scene, i, j)
                    && !scene.npc_disabled(self.npcs[j].sprite)
            }));
        }
        let area = |j: usize| scene.sprites[self.npcs[j].sprite].motion.as_deref().and_then(|m| m.area);
        let j = rivals.iter().copied().min_by_key(|&j| {
            dist(self.pos(scene, i), self.pos(scene, j)) as u32 + if area(j) == area(i) { 0 } else { 300 }
        })?;
        self.brawl_rivals.insert(i, rivals);
        Some(self.npcs[j].sprite)
    }

    pub(super) fn watch_for_money(&mut self, scene: &mut Scene, i: usize, tick: u64) {
        self.halt(scene, i);
        self.npcs[i].body = None;
        // vfunc +4(2) → 0x43d988: elements 0x87 then 0x88 [bin].
        let until = self.glance(scene, i, true, false, tick);
        self.set(i, WONDERING, WATCHING_FOR_MORE_MONEY, until);
    }

    /// `0x446a70`: the casualties in sight, nearest first.
    fn list_loot(&mut self, scene: &Scene, i: usize) {
        let me = self.pos(scene, i);
        let seen = |&s: &usize| {
            self.npc_of(s).is_some_and(|j| self.same_side(scene, i, j) && self.patrol_sees(scene, i, j))
        };
        let mut loot: Vec<usize> = self.brawl_victims.keys().copied().filter(seen).collect();
        loot.sort_by_key(|&s| (dist(me, scene.feet_of(s)) as u32, s));
        self.npcs[i].loot = loot;
    }

    /// `0x425f31..0x425fbe`, `0x4261ef..`: the next on his list nobody has claimed; he claims him before setting out.
    fn next_loot(&mut self, scene: &mut Scene, i: usize, tick: u64) {
        let mut list = std::mem::take(&mut self.npcs[i].loot);
        let next = list.iter().position(|s| self.brawl_victims.get(s) == Some(&false));
        let Some(s) = next.map(|k| list.remove(k)) else {
            self.resume(scene, i);
            return;
        };
        self.npcs[i].loot = list;
        self.brawl_victims.insert(s, true);
        let at = scene.feet_of(s);
        let n = &mut self.npcs[i];
        (n.body, n.last_seen, n.head) = (Some(s), at, 0.0);
        if !n.known.contains(&s) {
            n.known.push(s);
        }
        self.set(i, WONDERING, APPROACHING_TO_LOOT, tick);
        self.go(scene, i, at, false);
    }

    pub(super) fn behave_money(&mut self, scene: &mut Scene, i: usize, tick: u64) {
        let Npc { sub, sprite: si, body, until, .. } = self.npcs[i];
        match sub {
            WATCHING_FOR_MORE_MONEY if tick >= until => {
                self.npcs[i].head = 0.0;
                self.list_loot(scene, i);
                self.next_loot(scene, i, tick);
            }
            APPROACHING_TO_LOOT => {
                let Some(s) = body.filter(|s| self.brawl_victims.contains_key(s) && !scene.sprites[*s].hidden) else {
                    self.next_loot(scene, i, tick);
                    return;
                };
                let at = scene.feet_of(s);
                let d = dist(self.pos(scene, i), at);
                if d <= 20.0 || !self.moving(scene, i) {
                    self.turn_to(scene, i, at);
                    if d <= 100.0 && scene.npc_loot(si, s) {
                        self.npcs[i].loot_before = scene.actions.npcs[&si].money as u16;
                        self.set(i, WONDERING, LOOTING, tick);
                    } else {
                        self.next_loot(scene, i, tick);
                    }
                }
            }
            LOOTING => {
                // 0x42619b..0x4261d6 compares the purse after the animation.
                let gained = scene.actions.npcs[&si].money > i32::from(self.npcs[i].loot_before);
                self.emit_radio_bark(si, if gained { 0x2b } else { 0x2c }, 0);
                let icon = if gained { super::marker::SUN } else { super::marker::RAIN_CLOUD };
                self.set_marker(si, icon, 20); // 0x4261a2..0x4261c5
                self.next_loot(scene, i, tick);
            }
            BRAWL_GOTHIT => {
                if let Some(j) = body.and_then(|s| self.npc_of(s)) {
                    let rivals = self.brawl_rivals.entry(i).or_default();
                    if !rivals.contains(&j) {
                        rivals.push(j);
                    }
                }
                self.set(i, WONDERING, BRAWL_RECOVERING, tick);
            }
            BRAWL_HITTING => {
                let rival = body.filter(|&s| !scene.npc_disabled(s) && !scene.sprites[s].hidden);
                let next = rival.or_else(|| self.rival(scene, i));
                if let Some(s) = next.filter(|_| self.keeps_brawling(scene, i)) {
                    self.turn_to(scene, i, scene.feet_of(s));
                    self.npcs[i].body = Some(s);
                    self.set(i, WONDERING, BRAWL_REACTIONTIME, tick + if rival.is_some() { 30 } else { 10 });
                } else {
                    self.next_coin(scene, i, tick);
                }
            }
            BRAWL_REACTIONTIME | BRAWL_RECOVERING if tick >= until => {
                let target = if sub == BRAWL_RECOVERING { self.rival(scene, i) } else { body };
                let Some(s) = target else {
                    self.next_coin(scene, i, tick);
                    return;
                };
                if sub == BRAWL_REACTIONTIME {
                    self.emit_radio_bark(si, 0x2a, 0);
                }
                let at = scene.feet_of(s);
                self.npcs[i].body = Some(s);
                self.npcs[i].last_seen = at;
                self.set(i, WONDERING, BRAWL_APPROACHING, tick + 1);
                self.go(scene, i, at, true);
            }
            BRAWL_APPROACHING => {
                let Some(s) = body.filter(|&s| !scene.npc_disabled(s) && !scene.sprites[s].hidden) else {
                    self.set(i, WONDERING, BRAWL_HITTING, tick);
                    return;
                };
                let at = scene.feet_of(s);
                let d = dist(self.pos(scene, i), at);
                if d <= 30.0 || d <= 33.0 && !self.moving(scene, i) {
                    self.turn_to(scene, i, at);
                    if scene.npc_brawl_punch(si, s) {
                        self.set(i, WONDERING, BRAWL_HITTING, tick);
                    } else {
                        self.next_coin(scene, i, tick);
                    }
                } else if dist(self.npcs[i].last_seen, at) > 3.0 || !self.moving(scene, i) {
                    self.npcs[i].last_seen = at;
                    if !self.go(scene, i, at, true) {
                        self.next_coin(scene, i, tick);
                    }
                }
            }
            _ => {}
        }
    }
}
